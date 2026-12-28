#!/usr/bin/env node
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// Game pages are judged through src-tauri/src/screen/look.rs. A wait of its own in the
// automation code is nearly always the start of another private "look again" loop, so
// the waits that exist are counted per file and may only become fewer.
//   node scripts/check-look-loops.mjs           check against scripts/look-loops.json
//   node scripts/check-look-loops.mjs --lower   take over numbers that went down
const SOURCES = [
  "commands/automation", "commands/automation.rs", "runner", "enhancement_runner",
  "enhancement_runner.rs", "craft_essence_enhancement_runner",
  "craft_essence_enhancement_runner.rs", "friend_point_summon_runner",
  "friend_point_summon_runner.rs",
];
const WAIT = /\b(?:thread::sleep|cancel(?:lation)?(?:\(\))?\.wait|clock\.sleep)\s*\(/g;
const TEST_FILE = /(?:^|\/)(?:tests?|fixtures)(?:\/|\.rs$)|_tests?\.rs$|sim(?:ulation)?\.rs$|\/clock\.rs$/;

export function countWaits(source) {
  const production = source.split(/^#\[cfg\(test\)\]\r?\n(?:#\[path[^\n]*\n)?(?:pub\(\w+\) )?mod tests/m)[0];
  return production.split("\n").filter(line => !line.trim().startsWith("//")).join("\n").match(WAIT)?.length ?? 0;
}

// A look may be repeated, so nothing in it may touch the game. Tapping there repeats
// the tap whenever the reading after it fails.
const LOOK = /\.(?:settled|matching(?:_cleared)?)\(|\bwatch(?:_page)?\(|\blet (?:mut )?\w+ = \|\w+: &mut (?:Menu|Self)\b[^|]*\| \{/g;
const TOUCH = /\.(?:tap\w*|swipe\w*|clear_autofill|press_key|dispatch\w*)\s*\(/;

export function tapsInLooks(source) {
  const production = source.split(/^#\[cfg\(test\)\]\r?\n(?:pub\(\w+\) )?mod tests/m)[0];
  const lines = [];
  for (const found of production.matchAll(LOOK)) {
    // A call ends with its parenthesis, a look kept in a variable with its brace.
    const [open, close] = found[0].endsWith("{") ? ["{", "}"] : ["(", ")"];
    const from = found.index + found[0].length - 1;
    let depth = 0;
    let to = from;
    do {
      if (production[to] === open) depth += 1;
      if (production[to] === close) depth -= 1;
      to += 1;
    } while (depth > 0 && to < production.length);
    if (TOUCH.test(production.slice(from, to))) {
      lines.push(production.slice(0, found.index).split("\n").length);
    }
  }
  return lines;
}

export function collect(root, touched = []) {
  const base = path.join(root, "src-tauri/src");
  const found = {};
  const visit = file => {
    let entries;
    try {
      entries = readdirSync(path.join(base, file), { withFileTypes: true });
    } catch (error) {
      if (error.code === "ENOENT") return;
      if (error.code !== "ENOTDIR") throw error;
      if (!file.endsWith(".rs") || TEST_FILE.test(file)) return;
      const source = readFileSync(path.join(base, file), "utf8");
      touched.push(...tapsInLooks(source).map(line => `${file}:${line}: a look must not touch the game`));
      const waits = countWaits(source);
      if (waits) found[file] = waits;
      return;
    }
    for (const entry of entries) visit(`${file}/${entry.name}`);
  };
  SOURCES.forEach(visit);
  return Object.fromEntries(Object.entries(found).sort(([a], [b]) => (a < b ? -1 : 1)));
}

export function compare(found, allowed) {
  const more = [];
  const fewer = [];
  for (const file of new Set([...Object.keys(found), ...Object.keys(allowed)])) {
    const now = found[file] ?? 0;
    const limit = allowed[file] ?? 0;
    if (now > limit) more.push(`${file}: ${now} waits, ${limit} allowed. Use screen::look::watch.`);
    if (now < limit) fewer.push(file);
  }
  return { more, fewer };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const ledger = path.join(root, "scripts/look-loops.json");
  const allowed = JSON.parse(readFileSync(ledger, "utf8"));
  const touched = [];
  const found = collect(root, touched);
  const { more, fewer } = compare(found, allowed);
  if (more.length || touched.length) {
    console.error([...touched, ...more].join("\n"));
    process.exit(1);
  }
  if (fewer.length && process.argv.includes("--lower")) {
    writeFileSync(ledger, `${JSON.stringify(found, null, 2)}\n`);
  } else if (fewer.length) {
    console.error(`Fewer waits than recorded in ${fewer.join(", ")}. Run with --lower to keep it so.`);
    process.exit(1);
  }
  console.log(`Private waits: ${Object.values(found).reduce((a, b) => a + b, 0)} in ${Object.keys(found).length} files, none added.`);
}
