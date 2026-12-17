#!/usr/bin/env node
/**
 * Bug-fix invariant ledger & git-commit gate.
 *
 * Usage:
 *   node scripts/shared/check-fix-invariants.mjs
 *     - Verifies every ledger row in docs/bug-invariants.md points to a real,
 *       repository-contained, git-tracked executable test file and a real
 *       literal test definition (not a comment or prose mention).
 *     - Verifies every strict `fix` commit in the pinned historical range
 *       `LEDGER_BASELINE..LEDGER_CUTOFF` (full 40-char SHA comparison) is
 *       mapped in docs/bug-invariants.md.
 *     - Also executes legacy source-shape guards from
 *       `scripts/check-source-shape-guards.mjs`.
 *
 *   node scripts/shared/check-fix-invariants.mjs --check-range <base>..<head>
 *     - Additionally enforces that every `fix` commit in `<base>..<head>`
 *       either adds/updates an executable test file (status A/M with added
 *       test registration or assertions, never deletion or README-only) or
 *       adds a new verified ledger row for that exact commit in
 *       docs/bug-invariants.md.
 */

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";

const defaultRepoRoot = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../..",
);

const ALLOWED_TEST_EXTENSIONS = new Set([".rs", ".py", ".ts", ".tsx", ".js", ".mjs"]);

export function parseLedger(markdown) {
  const baselineMatch = markdown.match(/<!--\s*LEDGER_BASELINE:\s*([0-9a-fA-F]{7,40})\s*-->/);
  const cutoffMatch = markdown.match(/<!--\s*LEDGER_CUTOFF:\s*([0-9a-fA-F]{7,40})\s*-->/);
  const start = markdown.indexOf("<!-- LEDGER_START -->");
  const end = markdown.indexOf("<!-- LEDGER_END -->");
  if (start === -1 || end === -1 || end <= start) {
    throw new Error("docs/bug-invariants.md is missing LEDGER_START / LEDGER_END markers");
  }
  const block = markdown.slice(start, end);
  const rows = [];
  for (const line of block.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed.startsWith("|")) continue;
    const cells = trimmed
      .split("|")
      .slice(1, -1)
      .map((c) => c.trim());
    if (cells.length < 6) continue;
    if (cells[0] === "#" || /^-+$/.test(cells[0])) continue;
    const stripCode = (s) => s.replace(/^`(.*)`$/, "$1");
    rows.push({
      index: Number(cells[0]),
      commit: stripCode(cells[1]),
      family: cells[2],
      priorTest: cells[3],
      file: stripCode(cells[4]),
      symbol: stripCode(cells[5]),
    });
  }
  return {
    baseline: baselineMatch ? baselineMatch[1].toLowerCase() : null,
    cutoff: cutoffMatch ? cutoffMatch[1].toLowerCase() : null,
    rows,
  };
}

function gitIn(repoRoot, args) {
  return execFileSync("git", args, {
    cwd: repoRoot,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
}

function resolveCommitSha(repoRoot, ref) {
  try {
    const sha = gitIn(repoRoot, ["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]);
    return /^[0-9a-f]{40}$/i.test(sha) ? sha.toLowerCase() : null;
  } catch {
    return null;
  }
}

function isGitTracked(repoRoot, relPath) {
  try {
    gitIn(repoRoot, ["ls-files", "--error-unmatch", "--", relPath]);
    return true;
  } catch {
    return false;
  }
}

function listFixCommits(repoRoot, baseSha, headSha) {
  const raw = gitIn(repoRoot, ["log", "--format=%H\t%s", `${baseSha}..${headSha}`]);
  if (!raw) return [];
  return raw
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => {
      const [sha, ...rest] = line.split("\t");
      return { sha: sha.toLowerCase(), subject: rest.join("\t") };
    })
    .filter(({ subject }) => /^fix(\([^)]*\))?:/.test(subject));
}

export function hasExecutableTestSymbol(content, ext, symbol) {
  if (!symbol || /[\r\n]/.test(symbol)) return false;
  const lines = content.split(/\r?\n/);
  if (ext === ".rs") {
    const needle = `fn ${symbol}(`;
    for (let i = 0; i < lines.length; i++) {
      const code = lines[i].split("//")[0];
      if (!code.includes(needle)) continue;
      // Walk strictly upward across directly attached attributes/comments/blank lines,
      // stopping immediately on any code boundary (`}`, `;`, another fn) so a helper
      // function right after a `#[test]` block is never misclassified.
      let insideAttr = false;
      for (let j = i - 1; j >= 0; j--) {
        const raw = lines[j].split("//")[0].trim();
        if (!raw) continue;
        if (raw.includes("#[test]") || raw.includes("#[tokio::test]")) {
          return true;
        }
        if (raw.startsWith("#[")) {
          insideAttr = false;
          continue;
        }
        if (raw.endsWith("]") && !raw.includes("{") && !raw.includes("}")) {
          insideAttr = true;
          continue;
        }
        if (insideAttr) continue;
        break;
      }
    }
    return false;
  }
  if (ext === ".py") {
    const needle = `def ${symbol}(`;
    return lines.some((line) => {
      const trimmed = line.trimStart();
      return !trimmed.startsWith("#") && trimmed.startsWith(needle);
    });
  }
  if ([".ts", ".tsx", ".js", ".mjs"].includes(ext)) {
    const needles = [
      `it("${symbol}"`,
      `it('${symbol}'`,
      `test("${symbol}"`,
      `test('${symbol}'`,
    ];
    return lines.some((line) => {
      const code = line.split("//")[0];
      return needles.some((n) => code.includes(n));
    });
  }
  return false;
}

export function isExecutableTestCodeFile(filePath) {
  const normalized = filePath.replace(/\\/g, "/");
  if (/(^|\/)(test_data|fixtures)\//.test(normalized)) return false;
  const ext = path.extname(normalized);
  if (!ALLOWED_TEST_EXTENSIONS.has(ext)) return false;
  return (
    /(^|\/)(__tests__|tests)\//.test(normalized) ||
    /(^|\/)(tests|normalization_tests|property_invariants)\.rs$/.test(normalized) ||
    /_tests\.rs$/.test(normalized) ||
    /\.(test|spec)\.[cm]?[jt]sx?$/.test(normalized) ||
    /(^|\/)test_[^/]+\.py$/.test(normalized) ||
    /src-tauri\/src\/runner\/quest_items\.rs$/.test(normalized)
  );
}

function verifyLedgerSymbols(repoRoot, rows, { requireTracked = true } = {}) {
  const errors = [];
  const realRoot = fs.realpathSync(repoRoot);
  const fileCache = new Map();

  for (const row of rows) {
    if (!/^[0-9a-f]{7,40}$/i.test(row.commit)) {
      errors.push(`Row #${row.index}: invalid commit hash '${row.commit}'`);
      continue;
    }
    if (!row.file || path.isAbsolute(row.file) || row.file.split("/").includes("..")) {
      errors.push(`Row #${row.index} (${row.commit}): invalid relative path '${row.file}'`);
      continue;
    }
    const ext = path.extname(row.file);
    if (!ALLOWED_TEST_EXTENSIONS.has(ext)) {
      errors.push(
        `Row #${row.index} (${row.commit}): ledger file must be executable test code, got '${row.file}'`,
      );
      continue;
    }
    const absPath = path.resolve(realRoot, row.file);
    if (!fs.existsSync(absPath)) {
      errors.push(`Row #${row.index} (${row.commit}): test file not found: ${row.file}`);
      continue;
    }
    const realTarget = fs.realpathSync(absPath);
    if (!realTarget.startsWith(realRoot + path.sep)) {
      errors.push(
        `Row #${row.index} (${row.commit}): test file escapes repository root: ${row.file}`,
      );
      continue;
    }
    if (requireTracked && !isGitTracked(repoRoot, row.file)) {
      // Allow untracked ONLY if file exists in working tree during initial creation?
      // Wait: enforce tracked OR staged (`git status --porcelain` shows A/M, not ignored/untracked).
      const status = gitIn(repoRoot, ["status", "--porcelain", "--", row.file]);
      if (!status || status.startsWith("??")) {
        errors.push(
          `Row #${row.index} (${row.commit}): test file is not tracked in git: ${row.file}`,
        );
        continue;
      }
    }
    let content = fileCache.get(realTarget);
    if (content === undefined) {
      content = fs.readFileSync(realTarget, "utf8");
      fileCache.set(realTarget, content);
    }
    if (!hasExecutableTestSymbol(content, ext, row.symbol)) {
      errors.push(
        `Row #${row.index} (${row.commit}): executable test symbol '${row.symbol}' not found in ${row.file}`,
      );
    }
  }
  return errors;
}

function fileHasRegisteredTest(content, ext) {
  if (ext === ".rs") {
    return /#\[(tokio::)?test\]/.test(content);
  }
  if (ext === ".py") {
    return /^\s*def\s+test_[A-Za-z0-9_]*\s*\(/m.test(content);
  }
  if ([".ts", ".tsx", ".js", ".mjs"].includes(ext)) {
    return /\b(it|test)\s*\(\s*["'`]/.test(content);
  }
  return false;
}

function readGitFileAt(repoRoot, sha, filePath) {
  try {
    return gitIn(repoRoot, ["show", `${sha}:${filePath}`]);
  } catch {
    return null;
  }
}

function diffLinesHaveAddedTestEvidence(diffText) {
  const addedLines = diffText
    .split(/\r?\n/)
    .filter((line) => line.startsWith("+") && !line.startsWith("+++"))
    .map((line) => line.slice(1));
  if (addedLines.length === 0) return false;
  return addedLines.some((line) => {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("#")) return false;
    return (
      trimmed.includes("#[test]") ||
      trimmed.includes("#[tokio::test]") ||
      trimmed.includes("proptest!") ||
      /^def\s+test_[A-Za-z0-9_]*\s*\(/.test(trimmed) ||
      trimmed.startsWith("@given(") ||
      /\b(it|test)\s*\(\s*["'`]/.test(trimmed) ||
      /\b(assert!|assert_eq!|assert_ne!|prop_assert!|prop_assert_eq!)\s*\(/.test(trimmed) ||
      /^assert\s+/.test(trimmed) ||
      /\bexpect\s*\(/.test(trimmed)
    );
  });
}

function diffHasAddedTestEvidenceAtHead(repoRoot, baseSha, headSha, commitSha, filePath) {
  const ext = path.extname(filePath);
  const headContent = readGitFileAt(repoRoot, headSha, filePath);
  if (headContent === null || !fileHasRegisteredTest(headContent, ext)) {
    return false;
  }
  const commitDiff = gitIn(repoRoot, [
    "show",
    "--unified=0",
    "--pretty=format:",
    commitSha,
    "--",
    filePath,
  ]);
  if (!diffLinesHaveAddedTestEvidence(commitDiff)) {
    return false;
  }
  // Also confirm the net range diff (baseSha..headSha) still retains test evidence
  // at headSha, blocking a later commit from deleting the test added in commitSha.
  const netDiff = gitIn(repoRoot, ["diff", "--unified=0", `${baseSha}..${headSha}`, "--", filePath]);
  return diffLinesHaveAddedTestEvidence(netDiff);
}

function ledgerRowSurvivesAtHead(repoRoot, headSha, commitSha) {
  const headLedger = readGitFileAt(repoRoot, headSha, "docs/bug-invariants.md");
  if (!headLedger) return false;
  let parsed;
  try {
    parsed = parseLedger(headLedger);
  } catch {
    return false;
  }
  const matching = parsed.rows.filter(
    (r) => /^[0-9a-f]{7,40}$/i.test(r.commit) && commitSha.startsWith(r.commit.toLowerCase()),
  );
  if (matching.length === 0) return false;
  return matching.some((row) => {
    const ext = path.extname(row.file);
    if (!ALLOWED_TEST_EXTENSIONS.has(ext) || !isExecutableTestCodeFile(row.file)) return false;
    const targetContent = readGitFileAt(repoRoot, headSha, row.file);
    return targetContent !== null && hasExecutableTestSymbol(targetContent, ext, row.symbol);
  });
}

function diffAddsLedgerRowForCommit(repoRoot, sha) {
  const diff = gitIn(repoRoot, [
    "show",
    "--unified=0",
    "--pretty=format:",
    sha,
    "--",
    "docs/bug-invariants.md",
  ]);
  const addedLines = diff
    .split(/\r?\n/)
    .filter((line) => line.startsWith("+") && !line.startsWith("+++"))
    .map((line) => line.slice(1).trim());
  for (const line of addedLines) {
    if (!line.startsWith("|")) continue;
    const cells = line
      .split("|")
      .slice(1, -1)
      .map((c) => c.trim());
    if (cells.length < 6) continue;
    const hash = cells[1].replace(/^`(.*)`$/, "$1").toLowerCase();
    if (/^[0-9a-f]{7,40}$/.test(hash) && sha.startsWith(hash)) {
      return true;
    }
  }
  return false;
}

export function parseStrictRange(repoRoot, rangeSpec) {
  if (!rangeSpec || typeof rangeSpec !== "string") {
    throw new Error("--check-range requires a non-empty '<base>..<head>' argument");
  }
  if (rangeSpec.includes("...")) {
    throw new Error(
      `--check-range must use strict two-dot '<base>..<head>' syntax, got '${rangeSpec}'`,
    );
  }
  const parts = rangeSpec.split("..");
  if (parts.length !== 2 || !parts[0].trim() || !parts[1].trim()) {
    throw new Error(
      `--check-range must be '<base>..<head>' with both endpoints set, got '${rangeSpec}'`,
    );
  }
  const baseSha = resolveCommitSha(repoRoot, parts[0].trim());
  const headSha = resolveCommitSha(repoRoot, parts[1].trim());
  if (!baseSha) {
    throw new Error(`--check-range base commit could not be resolved: '${parts[0]}'`);
  }
  if (!headSha) {
    throw new Error(`--check-range head commit could not be resolved: '${parts[1]}'`);
  }
  if (baseSha === headSha) {
    throw new Error(`--check-range base and head resolve to the same commit (${baseSha})`);
  }
  return { baseSha, headSha };
}

export function runInvariantCheck({
  repoRoot = defaultRepoRoot,
  checkRange = null,
  requireTracked = true,
} = {}) {
  const ledgerPath = path.join(repoRoot, "docs/bug-invariants.md");
  const markdown = fs.readFileSync(ledgerPath, "utf8");
  const { baseline, cutoff, rows } = parseLedger(markdown);
  const warnings = [];

  if (rows.length === 0) {
    return { ok: false, errors: ["docs/bug-invariants.md ledger parsed 0 rows"], warnings };
  }

  const errors = verifyLedgerSymbols(repoRoot, rows, { requireTracked });

  // Resolve ledger commit prefixes to full 40-char SHAs where present in git history.
  const mappedFullShas = new Set();
  const mappedPrefixes = [];
  for (const row of rows) {
    const full = resolveCommitSha(repoRoot, row.commit);
    if (full) {
      mappedFullShas.add(full);
    } else {
      mappedPrefixes.push(row.commit.toLowerCase());
    }
  }
  const isCommitMapped = (fullSha) =>
    mappedFullShas.has(fullSha) || mappedPrefixes.some((p) => fullSha.startsWith(p));

  // Historical audit range is pinned to LEDGER_BASELINE..LEDGER_CUTOFF so future
  // fix commits that ship their own regression tests are never mis-flagged here.
  if (baseline && cutoff) {
    const baseSha = resolveCommitSha(repoRoot, baseline);
    const cutoffSha = resolveCommitSha(repoRoot, cutoff);
    if (baseSha && cutoffSha) {
      const historyFixes = listFixCommits(repoRoot, baseSha, cutoffSha);
      for (const fix of historyFixes) {
        if (!isCommitMapped(fix.sha)) {
          errors.push(
            `Historical fix commit ${fix.sha.slice(0, 8)} ("${fix.subject}") is missing from docs/bug-invariants.md`,
          );
        }
      }
    } else {
      let isShallow = false;
      try {
        isShallow = gitIn(repoRoot, ["rev-parse", "--is-shallow-repository"]) === "true";
      } catch {
        isShallow = false;
      }
      if (isShallow) {
        warnings.push(
          `Historical baseline/cutoff (${baseline}..${cutoff}) not present in shallow git clone; skipped historical range verification (fetch full history for complete audit).`,
        );
      } else {
        errors.push(
          `Historical LEDGER_BASELINE (${baseline}) or LEDGER_CUTOFF (${cutoff}) could not be resolved in full git repository`,
        );
      }
    }
  } else {
    errors.push(
      "docs/bug-invariants.md must define LEDGER_BASELINE and LEDGER_CUTOFF commit markers",
    );
  }

  if (checkRange !== null) {
    let parsedRange;
    try {
      parsedRange = parseStrictRange(repoRoot, checkRange);
    } catch (err) {
      return { ok: false, errors: [err.message], warnings };
    }
    const rangeFixes = listFixCommits(repoRoot, parsedRange.baseSha, parsedRange.headSha);
    for (const fix of rangeFixes) {
      // Historical commits already audited in the pinned ledger are satisfied if mapped.
      if (isCommitMapped(fix.sha)) {
        continue;
      }
      const statusRaw = gitIn(repoRoot, [
        "diff-tree",
        "--no-commit-id",
        "--name-status",
        "-r",
        fix.sha,
      ]);
      const addedOrModifiedFiles = statusRaw
        .split(/\r?\n/)
        .filter(Boolean)
        .map((line) => line.split("\t"))
        .filter(([status]) => status && (status.startsWith("A") || status.startsWith("M")))
        .map((parts) => parts[parts.length - 1]);

      const hasTestEvidence = addedOrModifiedFiles.some(
        (file) =>
          isExecutableTestCodeFile(file) &&
          diffHasAddedTestEvidenceAtHead(
            repoRoot,
            parsedRange.baseSha,
            parsedRange.headSha,
            fix.sha,
            file,
          ),
      );
      const hasLedgerRowAdded =
        addedOrModifiedFiles.includes("docs/bug-invariants.md") &&
        diffAddsLedgerRowForCommit(repoRoot, fix.sha) &&
        ledgerRowSurvivesAtHead(repoRoot, parsedRange.headSha, fix.sha);

      if (!hasTestEvidence && !hasLedgerRowAdded) {
        errors.push(
          `Range fix commit ${fix.sha.slice(0, 8)} ("${fix.subject}") must add/update an executable test (with test/assertion additions) or add a verified ledger row for ${fix.sha.slice(0, 8)} in docs/bug-invariants.md`,
        );
      }
    }
  }

  return { ok: errors.length === 0, errors, warnings, count: rows.length };
}

function parseCliArgs(argv) {
  let checkRange = null;
  let allowUntracked = false;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--check-range") {
      const value = argv[i + 1];
      if (!value || value.startsWith("-")) {
        throw new Error("--check-range requires a '<base>..<head>' value");
      }
      checkRange = value;
      i++;
    } else if (arg.startsWith("--check-range=")) {
      const value = arg.slice("--check-range=".length);
      if (!value) {
        throw new Error("--check-range= requires a non-empty '<base>..<head>' value");
      }
      checkRange = value;
    } else if (arg === "--allow-untracked") {
      allowUntracked = true;
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  return { checkRange, allowUntracked };
}

const isMain =
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

export function runCli(checkImplementation) {
  try {
    const { checkRange, allowUntracked } = parseCliArgs(process.argv.slice(2));
    const result = runInvariantCheck({
      repoRoot: defaultRepoRoot,
      checkRange,
      requireTracked: !allowUntracked,
    });
    for (const warn of result.warnings) {
      console.warn(`[WARN] ${warn}`);
    }
    result.errors.push(...checkImplementation(defaultRepoRoot));
    if (result.errors.length) {
      console.error(`Bug-invariant check FAILED (${result.errors.length} issue(s)):`);
      for (const err of result.errors) {
        console.error(`  - ${err}`);
      }
      process.exit(1);
    }
    console.log(
      `OK: Verified ${result.count} bug-fix invariant ledger entries (all repository-tracked test symbols exist).`,
    );
  } catch (err) {
    console.error(`Bug-invariant check ERROR: ${err.message}`);
    process.exit(1);
  }
}

if (isMain) {
  const { checkImplementation } = await import("../check-source-shape-guards.mjs");
  runCli(checkImplementation);
}
