import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

const RUST_USER_COPY_FORBIDDEN = [
  /在\s*Mash\s*连接/,
  /先等\s*Mash\s*显示/,
  /Mash\s*不会重启/,
  /Mash\s*不会自动/,
  /Mash\s*会自动/,
  /请升级\s*Mash/,
  /Mash\s*正在(?:下载|安装|使用)/,
  /(?:检查|确认|打开|读取)\s*Mash\s*窗口/,
  /另一个\s*Mash\s*进程/,
  /从\s*Mash\s*主页/,
  /请在\s*Mash\s*的\s*MCP/,
];

function walkRust(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "target") continue;
      walkRust(full, out);
    } else if (entry.name.endsWith(".rs")) {
      out.push(full);
    }
  }
  return out;
}

test("Rust backend contains no leftover user-facing Mash app prompts", () => {
  const violations = [];
  for (const file of walkRust(path.join(REPO_ROOT, "src-tauri/src"))) {
    const rel = path.relative(REPO_ROOT, file).split(path.sep).join("/");
    const lines = fs.readFileSync(file, "utf8").split("\n");
    lines.forEach((line, index) => {
      if (RUST_USER_COPY_FORBIDDEN.some((pattern) => pattern.test(line))) {
        violations.push(`${rel}:${index + 1}: ${line.trim()}`);
      }
    });
  }
  assert.deepEqual(violations, []);
});
