import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../src-tauri/src/", import.meta.url));
const osDependency = /#\s*\[\s*cfg(?:_attr)?\s*\([^\]]*\b(?:windows|unix|desktop|mobile|target_os|target_family|target_arch|target_vendor|target_env)\b[^\]]*\]|\bcfg!\s*\([^;{}]*\b(?:windows|unix|desktop|mobile|target_os|target_family|target_arch|target_vendor|target_env)\b|std::os::|std::env::consts::(?:OS|ARCH)/;

async function rustSources(directory) {
  const files = [];
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    if (entry.name === "platform" || entry.name === "tests" || entry.name === "tests.rs" || entry.name.endsWith("_tests.rs")) continue;
    const name = path.join(directory, entry.name);
    if (entry.isDirectory()) files.push(...await rustSources(name));
    else if (entry.name.endsWith(".rs")) files.push(name);
  }
  return files;
}

function productionSource(source) {
  // Only trailing inline modules end production code. An external tests;
  // declaration can precede real code, which must still be scanned.
  return source.split(/#\[cfg\(test\)\]\s*mod\s+tests\s*\{/)[0]
    .replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

test("shared Rust modules keep OS dependencies inside platform/", async () => {
  const violations = [];
  for (const name of await rustSources(root)) {
    let source = productionSource(await readFile(name, "utf8"));
    if (path.basename(name) === "main.rs") {
      // This executable-level attribute cannot live in a library module.
      source = source.replace('#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]', "");
    }
    if (osDependency.test(source)) violations.push(path.relative(root, name));
  }
  assert.deepEqual(violations, [], "Move host-specific implementation into src/platform/");
});

test("boundary check catches nested cfg, host APIs and runtime OS checks", () => {
  for (const source of [
    '#[cfg(not(any(target_os = "macos", windows)))] fn f() {}',
    'if cfg!(windows) {}',
    'use std::os::windows::process::CommandExt;',
    'let host = std::env::consts::OS;',
  ]) {
    assert.ok(osDependency.test(source), source);
  }
  assert.ok(!osDependency.test(productionSource(
    'fn shared() {}\n#[cfg(test)] mod tests { #[cfg(unix)] fn host_fixture() {} }',
  )));
});

test("external unit-test declarations preserve following production checks", () => {
  const source = '#[cfg(test)]\nmod tests;\nfn production() { let host = std::env::consts::OS; }';
  assert.match(productionSource(source), /fn production/);
  assert.ok(osDependency.test(productionSource(source)));
});

test("source scan excludes named test fixtures while retaining production modules", async t => {
  const directory = mkdtempSync(path.join(os.tmpdir(), "mash-platform-boundary-"));
  assert.equal(path.dirname(path.resolve(directory)), path.resolve(os.tmpdir()));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  mkdirSync(path.join(directory, "packet_capture"));
  const files = ["tests.rs", "root_tests.rs", "packet_capture/certificate_script_tests.rs", "packet_capture/capture.rs"];
  for (const name of files) {
    writeFileSync(path.join(directory, name), "use std::os::unix::fs::PermissionsExt;\n");
  }
  const sources = await rustSources(directory);
  assert.deepEqual(sources.map(name => path.relative(directory, name)), [path.join("packet_capture", "capture.rs")]);
  assert.ok(osDependency.test(productionSource(await readFile(sources[0], "utf8"))));
});

test("domain test directories stay excluded without hiding adjacent production", async t => {
  const directory = mkdtempSync(path.join(os.tmpdir(), "mash-platform-domain-tests-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  mkdirSync(path.join(directory, "runner", "tests"), { recursive: true });
  writeFileSync(path.join(directory, "runner", "tests", "lifecycle.rs"), "#[cfg(unix)] fn fixture() {}\n");
  writeFileSync(path.join(directory, "runner", "engine.rs"), "fn run() { let host = std::env::consts::OS; }\n");
  const sources = await rustSources(directory);
  assert.deepEqual(sources.map(name => path.relative(directory, name)), [path.join("runner", "engine.rs")]);
  assert.ok(osDependency.test(productionSource(await readFile(sources[0], "utf8"))));
});
