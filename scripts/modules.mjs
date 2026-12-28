#!/usr/bin/env node
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// The 16 modules of scripts/modules.json: who owns a file, where to look for a
// complaint, and which tests belong to it.
//   pnpm module 05                 the card of a module
//   pnpm module <path or name>     who owns this file
//   pnpm module 找不到助战          where to look
//   pnpm module test 05 [--print]  run (or print) the tests of a module
//   pnpm module check              every file has one owner, every pointer exists
//   pnpm module doc                write docs/module-map.md
const DOC = "docs/module-map.md";
// Some file names are kept here for several modules.
const PATHS = "src-tauri/src/paths.rs";
const CODE = /\.(?:rs|[cm]?[jt]sx?|py|css|sh|ps1|html|ns[hi])$/;
const TEST_NAME = /#\[(?:tokio::)?test(?:\([^\]]*\))?\]\s*(?:#\[[^\]]*\]\s*|\/\/[^\n]*\n\s*)*(?:async\s+)?fn\s+(\w+)/g;

export const load = root => JSON.parse(readFileSync(path.join(root, "scripts/modules.json"), "utf8"));

// A file that is new and not yet added counts for `check`. A build only looks at what
// is tracked, so that somebody's scratch file does not stop it.
export function codeFiles(root, { untracked = true } = {}) {
  const which = untracked ? ["-co", "--exclude-standard"] : ["-c"];
  const list = execFileSync("git", ["-c", "core.quotepath=off", "ls-files", ...which], {
    cwd: root, encoding: "utf8", maxBuffer: 1 << 26,
  });
  return [...new Set(list.split("\n"))].filter(file => CODE.test(file) && existsSync(path.join(root, file))).sort();
}

// `dir/` takes everything below, `name*` everything that begins so, anything else is
// one file. The longest pattern that fits decides.
const fits = (pattern, file) =>
  /[*/]$/.test(pattern) ? file.startsWith(pattern.replace(/\*$/, "")) : file === pattern;
const weight = pattern => pattern.length + (/[*/]$/.test(pattern) ? 0 : 1000);

export function ownerOf(map, file) {
  let best = { weight: -1, owners: [], pattern: null };
  for (const module of map.modules) {
    for (const pattern of module.files) {
      if (!fits(pattern, file)) continue;
      const w = weight(pattern);
      if (w > best.weight) best = { weight: w, owners: [module.id], pattern };
      else if (w === best.weight) best.owners.push(module.id);
    }
  }
  return best;
}

export function rustTests(source) {
  return [...source.matchAll(TEST_NAME)].map(found => found[1]);
}

const rustOnly = files => files.filter(file => file.endsWith(".rs"));

// A Rust test is named by a part of its full path, as `cargo test` takes it.
function knowsRustTest(root, files, filter) {
  const last = filter.split("::").pop();
  return rustOnly(files).some(file => {
    const names = rustTests(readFileSync(path.join(root, file), "utf8"));
    return names.some(name => name.includes(last))
      || (names.length > 0 && file.replace(/\.rs$/, "").split("/").join("::").includes(filter));
  });
}

export function check(root, map = load(root), files = codeFiles(root)) {
  const errors = [];
  const used = new Set();
  const owned = Object.fromEntries(map.modules.map(module => [module.id, []]));
  for (const file of files) {
    const { owners, pattern } = ownerOf(map, file);
    if (!owners.length) errors.push(`${file}: 没有归属，请在 scripts/modules.json 里加到对应模块的 files`);
    else if (owners.length > 1) errors.push(`${file}: 同时归了 ${owners.join("、")}`);
    else {
      owned[owners[0]].push(file);
      used.add(`${owners[0]} ${pattern}`);
    }
  }
  const all = files.map(file => [file, () => readFileSync(path.join(root, file), "utf8")]);
  const exists = file => existsSync(path.join(root, file));
  for (const module of map.modules) {
    const where = `模块 ${module.id}`;
    for (const pattern of module.files) {
      if (!used.has(`${module.id} ${pattern}`)) errors.push(`${where}: ${pattern} 没有对应任何文件`);
    }
    for (const saved of module.owns) {
      const name = saved.split("/").pop();
      if (!all.some(([file, read]) => (ownerOf(map, file).owners[0] === module.id || file === PATHS) && /\.(?:rs|mjs)$/.test(file) && read().includes(name))) {
        errors.push(`${where}: 存档 ${saved} 没有出现在这个模块的代码里`);
      }
    }
    for (const entry of module.entries) {
      const found = all.some(([file, read]) => file.endsWith(".rs") && ownerOf(map, file).owners[0] === module.id
        && new RegExp(`fn ${entry}\\b`).test(read()));
      if (!found) errors.push(`${where}: 入口 ${entry} 不在这个模块的文件里`);
    }
    for (const { says, file, test } of module.symptoms) {
      if (!exists(file)) errors.push(`${where}「${says}」: ${file} 不存在`);
      const [kind, name] = [test.slice(0, test.indexOf(":")), test.slice(test.indexOf(":") + 1)];
      const ok = kind === "rust" ? knowsRustTest(root, files, name)
        : exists(kind === "cv" ? `sidecar/cv-code/tests/${name}` : name);
      if (!ok) errors.push(`${where}「${says}」: 找不到测试 ${test}`);
    }
  }
  for (const { what, file, owner, users } of map.shared) {
    if (!exists(file)) errors.push(`共用「${what}」: ${file} 不存在`);
    else if (ownerOf(map, file).owners[0] !== owner) errors.push(`共用「${what}」: ${file} 不归 ${owner}`);
    for (const id of users) if (!owned[id]) errors.push(`共用「${what}」: 没有模块 ${id}`);
  }
  return { errors, owned };
}

// Paths in the maintainers' documents, from the repository root or beside the document.
// Patterns and build output are skipped.
export function deadPaths(root, documents) {
  const dead = [];
  for (const document of documents) {
    const text = readFileSync(path.join(root, document), "utf8");
    for (const [, name] of text.matchAll(/`((?:src|src-tauri|sidecar|scripts|docs)\/[^`\s*{}<>…]+)`/g)) {
      const file = name.replace(/(?::\d+(?:-\d+)?|::.*|#.*)$/, "");
      if (/\/(?:target|dist)\//.test(file)) continue;
      const places = [root, path.dirname(path.join(root, document))];
      if (!places.some(place => existsSync(path.join(place, file)))) dead.push(`${document}: ${name} 不存在`);
    }
  }
  return dead;
}

const documentsOf = root => execFileSync("git", ["-c", "core.quotepath=off", "ls-files", "docs/*.md", "docs/**/*.md", "*AGENTS.md"], {
  cwd: root, encoding: "utf8",
}).split("\n").filter(Boolean);

const WEB_TEST = /^src\/.*\.test\.tsx?$/;
const CV_TEST = /^sidecar\/cv-code\/tests\/test_\w+\.py$/;
const RUNTIME_TEST = /^sidecar\/cv-runtime\/tests\/test_\w+\.py$/;
const NODE_TEST = /^(?:scripts|tools)\/.*\.test\.(?:mjs|ts)$/;
const TRAINING = "tools/cv-training/digit_classifier/";

// Built from the files a module owns, so a new test needs no entry anywhere. The tests
// that its complaints point to run as well, even if another module owns them.
export function testCommands(root, own, symptoms = []) {
  const commands = [];
  const pointed = kind => symptoms.filter(s => s.test.startsWith(`${kind}:`)).map(s => s.test.slice(kind.length + 1));
  const files = [...new Set([...own, ...pointed("web"), ...pointed("node"),
    ...pointed("cv").map(name => `sidecar/cv-code/tests/${name}`)])];
  const pick = kind => files.filter(file => kind.test(file));
  const names = [...new Set(rustOnly(files).filter(file => file.startsWith("src-tauri/src/"))
    .flatMap(file => rustTests(readFileSync(path.join(root, file), "utf8"))))];
  names.push(...pointed("rust").filter(filter => !names.includes(filter)));
  if (names.length) {
    commands.push(["cargo", ["test", "--manifest-path", "src-tauri/Cargo.toml", "--lib", "--", ...names]]);
  }
  for (const file of files.filter(name => /^src-tauri\/tests\/\w+\.rs$/.test(name))) {
    commands.push(["cargo", ["test", "--manifest-path", "src-tauri/Cargo.toml", "--test", path.basename(file, ".rs")]]);
  }
  // Vitest is started without a shell, which on Windows would interpret the file names.
  if (pick(WEB_TEST).length) commands.push([process.execPath, ["node_modules/vitest/vitest.mjs", "run", ...pick(WEB_TEST)]]);
  const python = [...pick(CV_TEST).map(file => `../cv-code/${file.slice("sidecar/cv-code/".length)}`),
    ...pick(RUNTIME_TEST).map(file => file.slice("sidecar/cv-runtime/".length))];
  if (python.length) {
    // MASH_CV_PYTHON: a prepared interpreter, for a second checkout without its own environment.
    const own = process.env.MASH_CV_PYTHON;
    commands.push([own ?? "poetry", [...(own ? ["-m"] : ["run"]), "pytest", "-q", ...python], "sidecar/cv-runtime"]);
  }
  const training = files.filter(file => file.startsWith(`${TRAINING}tests/test_`)).map(file => file.slice(TRAINING.length));
  if (training.length) commands.push(["poetry", ["run", "pytest", "-q", ...training], TRAINING.slice(0, -1)]);
  if (pick(NODE_TEST).length) {
    commands.push([process.execPath, ["--experimental-strip-types", "--test", ...pick(NODE_TEST)]]);
  }
  return commands;
}

export function find(map, files, words) {
  const query = words.replaceAll("\\", "/");
  const byId = map.modules.find(module => module.id === query.padStart(2, "0") || module.name === query);
  if (byId) return { module: byId };
  const paths = files.filter(file => file === query || file.endsWith(`/${query}`));
  const some = paths.length ? paths : /^[\w./-]+$/.test(query) ? files.filter(file => file.includes(query)) : [];
  if (some.length) return { files: some.map(file => [file, ownerOf(map, file).owners[0]]) };
  // Chinese has no spaces, so a complaint is compared by its pairs of characters.
  const pairs = text => new Set([...text.replace(/[，。、「」\s]/g, "")].map((c, i, all) => c + (all[i + 1] ?? "")).filter(p => p.length > 1));
  const wanted = pairs(query);
  const symptoms = map.modules.flatMap(module => module.symptoms.map(symptom => {
    const own = pairs(symptom.says);
    return { module, symptom, score: [...wanted].filter(pair => own.has(pair)).length };
  })).filter(hit => hit.score > 0).sort((a, b) => b.score - a.score);
  return { symptoms: symptoms.filter(hit => hit.score * 2 >= symptoms[0].score).slice(0, 5) };
}

const testOf = test => test.replace(/^rust:/, "cargo test --manifest-path src-tauri/Cargo.toml ").replace(/^web:/, "pnpm exec vitest run ")
  .replace(/^cv:(.*)$/, "(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/$1)").replace(/^node:/, "node --test ");

export function document(map) {
  const name = id => `${id} ${map.modules.find(module => module.id === id).name}`;
  const lines = [
    "# 模块地图", "",
    "> 由 `pnpm module doc` 从 `scripts/modules.json` 生成，不要直接改这份文件。", "",
    "整个仓库分成 16 个方框，每个代码文件正好归一个。方框之间重叠的部分是共用代码，改动时两边都要顾到。", "",
    "```bash", "pnpm module 找不到助战     # 出问题先看哪里",
    "pnpm module runner/ap_recovery.rs   # 这个文件归谁",
    "pnpm module 05             # 一个方框的说明",
    "pnpm module test 05        # 只跑这个方框的测试", "```", "",
    "## 出了问题先看哪里", "",
    "| 现象 | 方框 | 先看 | 线索 | 先跑 |", "| --- | --- | --- | --- | --- |",
    ...map.modules.flatMap(module => module.symptoms.map(s =>
      `| ${s.says} | ${module.id} ${module.name} | \`${s.file}\` | ${s.trace} | \`${testOf(s.test)}\` |`)), "",
    "## 共用的代码", "", "| 共用什么 | 在哪里 | 归谁 | 谁在用 | 注意 |", "| --- | --- | --- | --- | --- |",
    ...map.shared.map(s => `| ${s.what} | \`${s.file}\` | ${name(s.owner)} | ${s.users.join("、")} | ${s.note} |`), "",
    "## 16 个方框", "",
    ...map.modules.flatMap(module => [
      `### ${module.id} ${module.name}`, "", module.duty, "",
      ...(module.entries.length ? [`- 入口：${module.entries.map(entry => `\`${entry}\``).join("、")}`] : []),
      ...(module.owns.length ? [`- 自己的存档：${module.owns.map(file => `\`${file}\``).join("、")}`] : []),
      `- 文件：${module.files.map(file => `\`${file}\``).join("、")}`,
      `- 测试：\`pnpm module test ${module.id}\``, "",
    ]),
  ];
  return `${lines.join("\n").trimEnd()}\n`;
}

function print(map, files, query) {
  const hit = find(map, files, query);
  const label = id => `${id} ${map.modules.find(module => module.id === id)?.name ?? "没有归属"}`;
  if (hit.module) {
    const { id, name, duty, entries, owns, symptoms } = hit.module;
    const own = files.filter(file => ownerOf(map, file).owners[0] === id);
    console.log(`${id} ${name}\n${duty}\n\n文件 ${own.length} 个，测试：pnpm module test ${id}`);
    if (entries.length) console.log(`入口：${entries.join("、")}`);
    if (owns.length) console.log(`存档：${owns.join("、")}`);
    for (const s of symptoms) console.log(`\n「${s.says}」\n  先看 ${s.file}\n  线索 ${s.trace}\n  先跑 ${testOf(s.test)}`);
    for (const s of map.shared) {
      if (s.owner === id || s.users.includes(id)) {
        console.log(`\n共用：${s.what}（${s.file}）\n  ${s.owner === id ? `${s.users.join("、")} 也在用` : `归 ${label(s.owner)}`}。${s.note}`);
      }
    }
  } else if (hit.files) {
    for (const [file, id] of hit.files.slice(0, 40)) console.log(`${label(id)}\t${file}`);
    if (hit.files.length > 40) console.log(`… 共 ${hit.files.length} 个`);
  } else if (hit.symptoms.length) {
    for (const { module, symptom: s } of hit.symptoms) {
      console.log(`「${s.says}」 → ${module.id} ${module.name}\n  先看 ${s.file}\n  线索 ${s.trace}\n  先跑 ${testOf(s.test)}\n`);
    }
  } else {
    console.log(`没有对上「${query}」。16 个方框：${map.modules.map(module => `${module.id} ${module.name}`).join("、")}`);
    process.exitCode = 1;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const map = load(root);
  const [command = "", ...rest] = process.argv.slice(2);
  if (command === "check") {
    const { errors, owned } = check(root, map);
    errors.push(...deadPaths(root, documentsOf(root)));
    const saved = existsSync(path.join(root, DOC)) ? readFileSync(path.join(root, DOC), "utf8").replaceAll("\r\n", "\n") : "";
    if (saved !== document(map)) errors.push(`${DOC} 和清单不一致，请运行 pnpm module doc`);
    if (errors.length) {
      console.error(errors.join("\n"));
      process.exit(1);
    }
    console.log(`模块清单：${Object.values(owned).flat().length} 个文件，${map.modules.length} 个模块，全部对得上。`);
  } else if (command === "doc") {
    writeFileSync(path.join(root, DOC), document(map));
    console.log(`已写入 ${DOC}`);
  } else if (command === "test") {
    const module = find(map, [], rest[0] ?? "").module;
    if (!module) {
      console.error("用法：pnpm module test <编号>");
      process.exit(1);
    }
    let failed = false;
    for (const [program, args, folder] of testCommands(root, check(root, map).owned[module.id], module.symptoms)) {
      const shown = args.length > 14 ? [...args.slice(0, 12), `…（共 ${args.length} 项）`] : args;
      console.log(`${folder ? `(${folder}) ` : ""}${program} ${(rest.includes("--print") ? args : shown).join(" ")}`);
      if (rest.includes("--print")) continue;
      const result = spawnSync(program, args, { cwd: path.join(root, folder ?? "."), stdio: "inherit" });
      failed ||= result.status !== 0;
    }
    process.exitCode = failed ? 1 : 0;
  } else if (command) {
    print(map, codeFiles(root), [command, ...rest].join(" "));
  } else {
    for (const module of map.modules) console.log(`${module.id} ${module.name}\t${module.duty}`);
  }
}
