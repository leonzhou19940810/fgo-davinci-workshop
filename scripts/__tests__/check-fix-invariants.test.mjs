import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { runInvariantCheck } from "../shared/check-fix-invariants.mjs";

const scriptPath = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../shared/check-fix-invariants.mjs",
);

function runGit(cwd, args) {
  return execFileSync("git", args, {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
}

function makeTempRepo() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mash-invariants-test-"));
  runGit(dir, ["init", "-q"]);
  runGit(dir, ["config", "user.email", "test@example.com"]);
  runGit(dir, ["config", "user.name", "Test"]);
  fs.mkdirSync(path.join(dir, "docs"), { recursive: true });
  fs.mkdirSync(path.join(dir, "src/__tests__"), { recursive: true });
  fs.mkdirSync(path.join(dir, "src-tauri/src"), { recursive: true });

  fs.writeFileSync(path.join(dir, "src/app.ts"), "export const v = 1;\n");
  runGit(dir, ["add", "."]);
  runGit(dir, ["commit", "-q", "-m", "chore: baseline"]);
  const baseline = runGit(dir, ["rev-parse", "HEAD"]);

  fs.writeFileSync(
    path.join(dir, "src-tauri/src/property_invariants.rs"),
    "#[test]\nfn prop_historical_fix() {\n    assert_eq!(1, 1);\n}\n",
  );
  runGit(dir, ["add", "."]);
  runGit(dir, ["commit", "-q", "-m", "fix(core): historical bug"]);
  const histFix = runGit(dir, ["rev-parse", "HEAD"]);

  const ledger = [
    "# Ledger",
    `<!-- LEDGER_BASELINE: ${baseline} -->`,
    `<!-- LEDGER_CUTOFF: ${histFix} -->`,
    "<!-- LEDGER_START -->",
    "| # | Commit | Family | Prior Test | Executable Test File | Executable Test Symbol |",
    "| --- | --- | --- | --- | --- | --- |",
    `| 1 | \`${histFix.slice(0, 8)}\` | P1 | YES | \`src-tauri/src/property_invariants.rs\` | \`prop_historical_fix\` |`,
    "<!-- LEDGER_END -->",
    "",
  ].join("\n");
  fs.writeFileSync(path.join(dir, "docs/bug-invariants.md"), ledger);
  runGit(dir, ["add", "."]);
  runGit(dir, ["commit", "-q", "-m", "chore: add ledger"]);
  const cutoffHead = runGit(dir, ["rev-parse", "HEAD"]);

  return { dir, baseline, histFix, cutoffHead };
}

test("CLI rejects missing --check-range value, three-dot syntax, and empty same-commit range", () => {
  const { dir } = makeTempRepo();
  try {
    for (const args of [
      [scriptPath, "--check-range"],
      [scriptPath, "--check-range", "HEAD...HEAD"],
      [scriptPath, "--check-range", "HEAD..HEAD"],
    ]) {
      assert.throws(() =>
        execFileSync(process.execPath, args, { cwd: dir, stdio: "pipe" }),
      );
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("core.abbrev=12 does not break 8-char historical ledger matching via full SHA comparison", () => {
  const { dir } = makeTempRepo();
  try {
    runGit(dir, ["config", "core.abbrev", "12"]);
    const res = runInvariantCheck({ repoRoot: dir });
    assert.equal(res.ok, true, res.errors.join("; "));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("rejects fix commits with README-only changes, deleted tests, or ledger prose-only edits", () => {
  const { dir, cutoffHead } = makeTempRepo();
  try {
    // 1) tests/README.md edit is NOT executable test evidence.
    fs.writeFileSync(path.join(dir, "src/__tests__/README.md"), "# notes\n");
    runGit(dir, ["add", "."]);
    runGit(dir, ["commit", "-q", "-m", "fix(ui): readme only"]);
    const badReadme = runGit(dir, ["rev-parse", "HEAD"]);
    let res = runInvariantCheck({ repoRoot: dir, checkRange: `${cutoffHead}..${badReadme}` });
    assert.equal(res.ok, false);

    // 2) Ledger prose-only edit without a row for the commit is rejected.
    fs.appendFileSync(path.join(dir, "docs/bug-invariants.md"), "\nExtra note\n");
    runGit(dir, ["add", "."]);
    runGit(dir, ["commit", "-q", "-m", "fix(ui): ledger prose only"]);
    const badProse = runGit(dir, ["rev-parse", "HEAD"]);
    res = runInvariantCheck({ repoRoot: dir, checkRange: `${badReadme}..${badProse}` });
    assert.equal(res.ok, false);

    // 3) Deleting an unrelated test file does NOT count as regression evidence.
    fs.writeFileSync(path.join(dir, "src/__tests__/temp.test.ts"), 'it("x", () => expect(1).toBe(1));\n');
    runGit(dir, ["add", "."]);
    runGit(dir, ["commit", "-q", "-m", "test: seed temp test"]);
    const withTemp = runGit(dir, ["rev-parse", "HEAD"]);
    fs.rmSync(path.join(dir, "src/__tests__/temp.test.ts"));
    runGit(dir, ["add", "-A"]);
    runGit(dir, ["commit", "-q", "-m", "fix(ui): delete test only"]);
    const badDelete = runGit(dir, ["rev-parse", "HEAD"]);
    res = runInvariantCheck({ repoRoot: dir, checkRange: `${withTemp}..${badDelete}` });
    assert.equal(res.ok, false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("accepts new post-cutoff fix commit with real added test without forcing historical ledger churn", () => {
  const { dir, cutoffHead } = makeTempRepo();
  try {
    fs.writeFileSync(
      path.join(dir, "src/__tests__/real.test.ts"),
      'it("guards regression", () => {\n  expect(true).toBe(true);\n});\n',
    );
    runGit(dir, ["add", "."]);
    runGit(dir, ["commit", "-q", "-m", "fix(ui): add real regression test"]);
    const goodHead = runGit(dir, ["rev-parse", "HEAD"]);
    const res = runInvariantCheck({ repoRoot: dir, checkRange: `${cutoffHead}..${goodHead}` });
    assert.equal(res.ok, true, res.errors.join("; "));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("rejects ledger path escape and comment-only symbol matches", () => {
  const { dir, baseline, histFix } = makeTempRepo();
  try {
    // Comment-only mention in production file must be rejected.
    fs.writeFileSync(
      path.join(dir, "src-tauri/src/property_invariants.rs"),
      '// "prop_historical_fix" fn prop_historical_fix()\n',
    );
    let res = runInvariantCheck({ repoRoot: dir });
    assert.equal(res.ok, false);

    // Path traversal escaping repo root must be rejected.
    const escapedLedger = [
      `<!-- LEDGER_BASELINE: ${baseline} -->`,
      `<!-- LEDGER_CUTOFF: ${histFix} -->`,
      "<!-- LEDGER_START -->",
      `| 1 | \`${histFix.slice(0, 8)}\` | P1 | YES | \`../outside.rs\` | \`prop_historical_fix\` |`,
      "<!-- LEDGER_END -->",
    ].join("\n");
    fs.writeFileSync(path.join(dir, "docs/bug-invariants.md"), escapedLedger);
    res = runInvariantCheck({ repoRoot: dir });
    assert.equal(res.ok, false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("rejects Rust helper following #[test], fixture-only edits, deleted-later tests, and bad LEDGER_CUTOFF in full clone", () => {
  const { dir, baseline, histFix, cutoffHead } = makeTempRepo();
  try {
    // 1) Rust helper function right after a #[test] function must NOT match as a test.
    fs.writeFileSync(
      path.join(dir, "src-tauri/src/property_invariants.rs"),
      "#[test]\nfn other_test() {\n    assert_eq!(1, 1);\n}\nfn prop_historical_fix() {}\n",
    );
    let res = runInvariantCheck({ repoRoot: dir });
    assert.equal(res.ok, false);

    // Restore valid Rust test.
    fs.writeFileSync(
      path.join(dir, "src-tauri/src/property_invariants.rs"),
      "#[test]\nfn prop_historical_fix() {\n    assert_eq!(1, 1);\n}\n",
    );

    // 2) Fixture file under tests/test_data/ must NOT satisfy a fix commit.
    fs.mkdirSync(path.join(dir, "sidecar/cv-code/tests/test_data"), { recursive: true });
    fs.writeFileSync(
      path.join(dir, "sidecar/cv-code/tests/test_data/sample.py"),
      "assert True\n",
    );
    runGit(dir, ["add", "."]);
    runGit(dir, ["commit", "-q", "-m", "fix(cv): fixture text only"]);
    const badFixture = runGit(dir, ["rev-parse", "HEAD"]);
    res = runInvariantCheck({ repoRoot: dir, checkRange: `${cutoffHead}..${badFixture}` });
    assert.equal(res.ok, false);

    // 3) Fix adds a test, then a subsequent chore commit deletes it before head -> MUST FAIL.
    fs.writeFileSync(
      path.join(dir, "src/__tests__/ephemeral.test.ts"),
      'it("temp guard", () => {\n  expect(2).toBe(2);\n});\n',
    );
    runGit(dir, ["add", "."]);
    runGit(dir, ["commit", "-q", "-m", "fix(ui): add test that will be deleted"]);
    fs.rmSync(path.join(dir, "src/__tests__/ephemeral.test.ts"));
    runGit(dir, ["add", "-A"]);
    runGit(dir, ["commit", "-q", "-m", "chore: remove temp test"]);
    const deletedLaterHead = runGit(dir, ["rev-parse", "HEAD"]);
    res = runInvariantCheck({ repoRoot: dir, checkRange: `${badFixture}..${deletedLaterHead}` });
    assert.equal(res.ok, false);

    // 4) Bogus LEDGER_CUTOFF SHA in a full (non-shallow) repo MUST fail, not merely warn.
    const bogusLedger = [
      `<!-- LEDGER_BASELINE: ${baseline} -->`,
      "<!-- LEDGER_CUTOFF: deadbeefdeadbeefdeadbeefdeadbeefdeadbeef -->",
      "<!-- LEDGER_START -->",
      `| 1 | \`${histFix.slice(0, 8)}\` | P1 | YES | \`src-tauri/src/property_invariants.rs\` | \`prop_historical_fix\` |`,
      "<!-- LEDGER_END -->",
    ].join("\n");
    fs.writeFileSync(path.join(dir, "docs/bug-invariants.md"), bogusLedger);
    res = runInvariantCheck({ repoRoot: dir });
    assert.equal(res.ok, false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
