import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import {
  collect, compare, cspIssues, importCycles, plainCommands, production, rustIssues, valueImports,
} from "../check-boundaries.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

test("the repository holds its boundaries and records what is left", () => {
  const { issues, left } = collect(root);
  assert.deepEqual(issues, []);
  assert.deepEqual(compare(left, JSON.parse(readFileSync(path.join(root, "scripts/boundaries.json"), "utf8"))),
    { more: [], fewer: [] });
});

test("a battle reaches a workflow through one file only", () => {
  const call = "use crate::commands::automation::cn_bond_workflow::capture;";
  assert.equal(rustIssues("runner/results/bond.rs", call).length, 1);
  assert.equal(rustIssues("runner/results/handoff.rs", call).length, 1);
  assert.deepEqual(rustIssues("runner/results/handoff.rs", "use crate::commands::automation::cn_activity::raid_list;"), []);
  assert.deepEqual(rustIssues("runner/maintenance.rs", call), []);
  assert.deepEqual(rustIssues("runner/results/bond.rs", `#[cfg(test)]\nmod tests {\n    ${call}\n}\n`), []);
});

test("only the owner names a saved state", () => {
  const read = 'let file = root.join("workflows/bond.json");';
  assert.equal(rustIssues("scheduler/runtime.rs", read).length, 1);
  assert.deepEqual(rustIssues("commands/automation/cn_bond_workflow.rs", read), []);
});

test("test-only items are left out, whatever follows them is not", () => {
  const source = "#[cfg(test)]\nuse a::b;\nfn kept() {\n}\n#[test]\nfn gone() {\n    x();\n}\n// note\nconst ALSO: u8 = 1;";
  assert.equal(production(source), "fn kept() {\n}\nconst ALSO: u8 = 1;");
});

test("a command says when it failed", () => {
  const command = result => `#[tauri::command]\npub(crate) async fn read(state: State<(u8, u8)>) -> ${result} {\n}`;
  assert.deepEqual(plainCommands(command("Vec<String>")), ["read"]);
  assert.deepEqual(plainCommands(command("Result<Vec<String>, String>")), []);
});

test("only imports that remain at run time make a cycle", () => {
  assert.deepEqual(valueImports('import type { A } from "./a";\nimport { type B } from "./b";\nimport { c, type C } from "./c";\nexport { d } from "./d";\nimport "./e.css";'),
    ["./c", "./d", "./e.css"]);
  assert.deepEqual(importCycles({ a: ["b"], b: ["c"], c: ["a"], d: ["a"] }), ["a → b → c → a"]);
  assert.deepEqual(importCycles({ a: ["b", "c"], b: ["c"], c: [] }), []);
});

test("a release cannot lose or widen its CSP", () => {
  const configs = csp => ({ "tauri.conf.json": { app: { security: { csp } } }, "tauri.windows.conf.json": {} });
  const csp = { "default-src": "'self'", "script-src": "'self'", "img-src": "'self' https://static.example" };
  assert.deepEqual(cspIssues(configs(csp)), []);
  assert.equal(cspIssues(configs(null)).length, 1);
  assert.equal(cspIssues(configs({ ...csp, "script-src": "'self' 'unsafe-inline'" })).length, 1);
  assert.equal(cspIssues(configs({ ...csp, "img-src": "https:" })).length, 1);
  assert.equal(cspIssues(configs({ ...csp, "connect-src": "*" })).length, 1);
  const replaced = { ...configs(csp), "tauri.windows.conf.json": { app: { security: { csp: null } } } };
  assert.equal(cspIssues(replaced).length, 1);
});
