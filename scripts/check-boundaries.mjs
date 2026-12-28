#!/usr/bin/env node
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";

// The seams between the modules of docs/module-map.md. What is left from before is
// counted per file in scripts/boundaries.json and may only become less.
//   node scripts/check-boundaries.mjs           check against scripts/boundaries.json
//   node scripts/check-boundaries.mjs --lower   take over numbers that went down
const RUST = "src-tauri/src";
const TEST_FILE = /(?:^|\/)(?:tests?|fixtures|__tests__)(?:\/|\.rs$)|_tests?\.rs$|sim(?:ulation)?\.rs$|^src-tauri\/src\/automation_sim\//;

/** A battle asks its workflow through one file. The other two read a page. */
const BATTLE_DOORS = {
  "runner/maintenance.rs": /./,
  "runner/results/handoff.rs": /^commands::automation::cn_activity::/,
};

/** A saved state is read and written by its owner. Everyone else asks the owner. */
const STATE_OWNERS = {
  "projects.json": /^(paths|commands\/projects|profiles|chaldea_account|commands\/data_management)/,
  "chapter-clear-workflow.json": /^commands\/automation\/cn_chapter_clear/,
  "chapter-clear-attempt.json": /^commands\/automation\/cn_chapter_clear/,
  "ember-workflow.json": /^commands\/automation\/cn_ember_workflow/,
  "bond.json": /^commands\/automation\/cn_bond_workflow/,
  "battle-maintenance.json": /^commands\/automation\/cn_battle_maintenance/,
  "scheduler.json": /^scheduler/,
  "chaldea-account.json": /^chaldea_account/,
};

/** The source without comments and without top-level items that only tests see. */
export function production(source) {
  const kept = [];
  let testing = false;
  let inside = false;
  for (const line of source.split(/\r?\n/)) {
    if (inside) {
      if (line.startsWith("}")) inside = false;
    } else if (testing) {
      if (line.startsWith("#[")) continue;
      testing = false;
      inside = !/[;}]\s*$/.test(line);
    } else if (/^#\[(?:cfg\(test\)|test)\]/.test(line)) {
      testing = true;
    } else if (!line.trim().startsWith("//")) {
      kept.push(line);
    }
  }
  return kept.join("\n");
}

function count(source, pattern) {
  return source.match(pattern)?.length ?? 0;
}

/** Commands whose failure the page could not tell from an empty answer. */
export function plainCommands(source) {
  const found = [];
  for (const match of source.matchAll(/#\[tauri::command(?:\([^)]*\))?\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)/g)) {
    const open = source.indexOf("(", match.index + match[0].length);
    let depth = 0;
    let end = open;
    do {
      if (source[end] === "(") depth += 1;
      if (source[end] === ")") depth -= 1;
      end += 1;
    } while (depth > 0 && end < source.length);
    if (!source.slice(end, source.indexOf("{", end)).includes("Result<")) found.push(match[1]);
  }
  return found;
}

export function rustIssues(file, source) {
  const code = production(source);
  const issues = plainCommands(code).map(name => `${file}: ${name} must return Result<T, String>`);
  if (file.startsWith("runner/")) {
    for (const [, used] of code.matchAll(/crate::(commands::automation::[\w:]*)/g)) {
      if (!BATTLE_DOORS[file]?.test(used)) {
        issues.push(`${file}: ask the workflow through runner/maintenance.rs, not ${used}`);
      }
    }
  }
  for (const [name, owner] of Object.entries(STATE_OWNERS)) {
    if (code.includes(`"${name}"`) || code.includes(`/${name}"`)) {
      if (!owner.test(file)) issues.push(`${file}: ${name} belongs to another module, ask it instead`);
    }
  }
  return issues;
}

export function importCycles(graph) {
  const cycles = [];
  const state = new Map();
  const stack = [];
  const visit = file => {
    state.set(file, "open");
    stack.push(file);
    for (const next of graph[file] ?? []) {
      if (state.get(next) === "open") cycles.push([...stack.slice(stack.indexOf(next)), next].join(" → "));
      else if (!state.has(next)) visit(next);
    }
    stack.pop();
    state.set(file, "done");
  };
  Object.keys(graph).sort().forEach(file => { if (!state.has(file)) visit(file); });
  return cycles;
}

/** Imports that remain at run time. Types may point both ways. */
export function valueImports(source, file = "x.tsx") {
  const found = [];
  for (const node of ts.createSourceFile(file, source, ts.ScriptTarget.Latest).statements) {
    const from = (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) && node.moduleSpecifier;
    if (!from) continue;
    const clause = ts.isImportDeclaration(node) ? node.importClause : node;
    const named = ts.isImportDeclaration(node) ? node.importClause?.namedBindings : node.exportClause;
    const onlyTypes = clause?.isTypeOnly || (!clause?.name && named?.elements?.length > 0
      && named.elements.every(element => element.isTypeOnly));
    if (!onlyTypes) found.push(from.text);
  }
  return found;
}

export function cspIssues(configs) {
  const { csp } = configs["tauri.conf.json"].app.security;
  const issues = [];
  if (!csp || typeof csp !== "object") return ["tauri.conf.json: a release needs a CSP"];
  if (csp["script-src"] !== "'self'" || csp["default-src"] !== "'self'") {
    issues.push("tauri.conf.json: only scripts that ship with the app may run");
  }
  if (Object.values(csp).some(value => /(?:^|\s)(?:\*|https?:|unsafe-eval)(?:\s|$)/.test(value.replaceAll("'", "")))) {
    issues.push("tauri.conf.json: name the hosts the CSP allows");
  }
  for (const [file, config] of Object.entries(configs)) {
    if (file !== "tauri.conf.json" && config.app?.security) issues.push(`${file}: the CSP lives in tauri.conf.json`);
  }
  return issues;
}

function files(root, dir, extension, found = []) {
  for (const entry of readdirSync(path.join(root, dir), { withFileTypes: true })) {
    const file = `${dir}/${entry.name}`;
    if (entry.isDirectory()) files(root, file, extension, found);
    else if (extension.test(entry.name) && !TEST_FILE.test(file)) found.push(file);
  }
  return found;
}

export function collect(root) {
  const read = file => readFileSync(path.join(root, file), "utf8");
  const issues = [];
  const left = { "path attributes": {}, "wildcard re-exports": {} };
  for (const file of files(root, RUST, /\.rs$/)) {
    const name = file.slice(RUST.length + 1);
    const source = read(file);
    issues.push(...rustIssues(name, source));
    const code = production(source);
    const paths = count(code, /^\s*#\[path\s*=/gm);
    const wildcards = count(code, /^\s*pub(?:\([^)]*\))?\s+use\s+[^;]*::\*;/gm);
    if (paths) left["path attributes"][name] = paths;
    if (wildcards) left["wildcard re-exports"][name] = wildcards;
  }
  const sources = files(root, "src", /\.tsx?$/);
  const known = new Set(sources);
  const graph = Object.fromEntries(sources.map(file => [file, valueImports(read(file), file)
    .filter(from => from.startsWith("."))
    .map(from => path.posix.join(path.posix.dirname(file), from))
    .map(from => [from, `${from}.ts`, `${from}.tsx`, `${from}/index.ts`, `${from}/index.tsx`].find(f => known.has(f)))
    .filter(Boolean)]));
  issues.push(...importCycles(graph).map(cycle => `import cycle: ${cycle}`));
  const configs = Object.fromEntries(readdirSync(path.join(root, "src-tauri"))
    .filter(name => /^tauri\..*conf\.json$/.test(name))
    .map(name => [name, JSON.parse(read(`src-tauri/${name}`))]));
  issues.push(...cspIssues(configs));
  const sorted = value => Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1)));
  return { issues, left: Object.fromEntries(Object.entries(left).map(([kind, value]) => [kind, sorted(value)])) };
}

export function compare(found, allowed) {
  const more = [];
  const fewer = [];
  for (const kind of Object.keys(found)) {
    for (const file of new Set([...Object.keys(found[kind]), ...Object.keys(allowed[kind] ?? {})])) {
      const now = found[kind][file] ?? 0;
      const limit = allowed[kind]?.[file] ?? 0;
      if (now > limit) more.push(`${file}: ${now} ${kind}, ${limit} allowed`);
      if (now < limit) fewer.push(file);
    }
  }
  return { more, fewer };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const ledger = path.join(root, "scripts/boundaries.json");
  const { issues, left } = collect(root);
  const { more, fewer } = compare(left, JSON.parse(readFileSync(ledger, "utf8")));
  if (issues.length || more.length) {
    console.error([...issues, ...more].join("\n"));
    process.exit(1);
  }
  if (fewer.length && process.argv.includes("--lower")) {
    writeFileSync(ledger, `${JSON.stringify(left, null, 2)}\n`);
  } else if (fewer.length) {
    console.error(`Fewer than recorded in ${fewer.join(", ")}. Run with --lower to keep it so.`);
    process.exit(1);
  }
  const total = Object.entries(left).map(([kind, value]) => `${Object.values(value).reduce((a, b) => a + b, 0)} ${kind}`);
  console.log(`Module boundaries hold. Left from before: ${total.join(", ")}.`);
}
