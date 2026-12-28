import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { check, codeFiles, deadPaths, document, find, load, ownerOf, rustTests, testCommands } from "../modules.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const module = (id, files, more = {}) => ({ id, name: `模块${id}`, duty: "", entries: [], owns: [], files, symptoms: [], ...more });

function folder(t) {
  const at = mkdtempSync(path.join(tmpdir(), "modules-"));
  t.after(() => rmSync(at, { recursive: true, force: true }));
  return at;
}

function sample(t) {
  const at = folder(t);
  mkdirSync(path.join(at, "src-tauri/src/runner"), { recursive: true });
  writeFileSync(path.join(at, "src-tauri/src/runner/attack.rs"), "#[test]\nfn picks_a_card() {}\nfn start_attack() {}\n");
  writeFileSync(path.join(at, "src-tauri/src/runner/engine.rs"), "#[cfg(test)]\n#[tokio::test]\nasync fn waits() {}\n");
  return at;
}
const FILES = ["src-tauri/src/runner/attack.rs", "src-tauri/src/runner/engine.rs"];

test("the most exact pattern owns a file", () => {
  const map = { modules: [module("03", ["a/"]), module("04", ["a/attack*"]), module("05", ["a/attack/x.rs"])] };
  const owner = file => ownerOf(map, file).owners;
  assert.deepEqual(owner("a/engine.rs"), ["03"]);
  assert.deepEqual(owner("a/attack.rs"), ["04"]);
  assert.deepEqual(owner("a/attack/y.rs"), ["04"]);
  assert.deepEqual(owner("a/attack/x.rs"), ["05"]);
  assert.deepEqual(owner("b.rs"), []);
});

test("a file without an owner, a dead pattern and dead pointers are reported", t => {
  const at = sample(t);
  const good = module("04", ["src-tauri/src/runner/attack*"], {
    entries: ["start_attack"],
    symptoms: [{ says: "选错卡", file: FILES[0], trace: "", test: "rust:picks_a" }],
  });
  const other = module("03", ["src-tauri/src/runner/"]);
  assert.deepEqual(check(at, { modules: [other, good], shared: [] }, FILES).errors, []);
  const bad = {
    modules: [{ ...good, entries: ["gone"], owns: ["workflows/lost.json"], files: [...good.files, "nowhere/"],
      symptoms: [{ says: "坏", file: "x.rs", trace: "", test: "rust:never_written" }] }],
    shared: [{ what: "旧", file: FILES[1], owner: "04", users: ["09"], note: "" }],
  };
  const { errors } = check(at, bad, FILES);
  for (const part of ["engine.rs: 没有归属", "nowhere/ 没有对应", "入口 gone", "workflows/lost.json 没有出现", "x.rs 不存在", "rust:never_written", "不归 04", "没有模块 09"]) {
    assert.ok(errors.some(error => error.includes(part)), `${part}\n${errors.join("\n")}`);
  }
});

test("Rust tests are found behind other attributes and comments", () => {
  assert.deepEqual(rustTests([
    "#[test]\nfn plain() {}",
    "#[cfg(unix)]\n#[test]\nfn after() {}",
    "#[test]\n#[ignore = \"slow\"]\nfn before() {}",
    "#[tokio::test(start_paused = true)]\nasync fn timed() {}",
    "#[test]\n// why\nfn told() {}",
    "fn helper() {}",
  ].join("\n")), ["plain", "after", "before", "timed", "told"]);
});

test("the tests of a module come from its files", t => {
  const at = sample(t);
  const web = "src/features/x/__tests__/X.test.tsx";
  const commands = testCommands(at, [...FILES, web, "sidecar/cv-code/tests/test_x.py", "sidecar/cv-code/tests/conftest.py"]);
  assert.deepEqual(commands[0][1].slice(-3), ["--", "picks_a_card", "waits"]);
  assert.deepEqual(commands[1], [process.execPath, ["node_modules/vitest/vitest.mjs", "run", web]]);
  assert.equal(commands[2][1].at(-1), "../cv-code/tests/test_x.py");
  assert.equal(commands.length, 3);
  // A complaint may point to a test that another module owns.
  const pointed = testCommands(at, FILES, [{ test: "rust:lives_elsewhere" }, { test: "rust:picks_a" }, { test: `web:${web}` }]);
  assert.deepEqual(pointed[0][1].slice(-4), ["picks_a_card", "waits", "lives_elsewhere", "picks_a"]);
  assert.equal(pointed[1][1].at(-1), web);
});

test("every test file of the repository is run by some module", () => {
  const map = load(root);
  const { owned } = check(root, map, codeFiles(root, { untracked: false }));
  const run = new Set(map.modules.flatMap(({ id }) => testCommands(root, owned[id])
    .flatMap(([, args, at = "."]) => args.map(arg => path.posix.normalize(`${at}/${arg}`)))));
  const missed = Object.values(owned).flat()
    .filter(file => /(?:^|\/)test_\w+\.py$|\.test\.\w+$/.test(file) && !run.has(file));
  assert.deepEqual(missed, []);
});

test("new kinds of code files need an owner too", () => {
  const files = ["a.cjs", "b.mts", "c.jsx", "d.cts"].map(name => `lib/${name}`);
  assert.equal(check(root, { modules: [], shared: [] }, files).errors.length, files.length);
});

test("a complaint leads to its module, whatever the wording", () => {
  const map = load(root);
  const files = codeFiles(root);
  for (const [says, id] of [["一直找不到助战", "05"], ["满绊了没有换候补", "08"], ["点强化没反应", "09"], ["卡在加载里", "03"], ["主线的费用读不清", "07"]]) {
    assert.equal(find(map, files, says).symptoms[0].module.id, id, says);
  }
  assert.equal(find(map, files, "runner/ap_recovery.rs").files[0][1], "03");
  assert.equal(find(map, files, "src-tauri\\src\\runner\\ap_recovery.rs").files[0][1], "03");
  assert.equal(find(map, files, "8").module.id, "08");
  assert.deepEqual(find(map, files, "吃饭").symptoms, []);
});

test("a document that names a missing file is reported", t => {
  const at = folder(t);
  writeFileSync(path.join(at, "a.md"), "`src/gone.ts` `scripts/x.mjs:12` `src/*.ts` `src/{a,b}.ts` `other/y`");
  assert.deepEqual(deadPaths(at, ["a.md"]), ["a.md: src/gone.ts 不存在", "a.md: scripts/x.mjs:12 不存在"]);
});

test("the list matches the repository", () => {
  const map = load(root);
  assert.deepEqual(check(root, map, codeFiles(root, { untracked: false })).errors, []);
  assert.ok(document(map).includes("| 找不到助战 | 05"));
});
