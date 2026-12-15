import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFile, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const original = fileURLToPath(new URL("../shared/build-offline-share-pack.mjs", import.meta.url));
const digest = value => createHash("sha256").update(value).digest("hex");
const runtimeName = "mash-cv-runtime-darwin-aarch64-v0.2.0.zip";
const brandedRuntimeName = "davinci-cv-runtime-darwin-aarch64-v0.2.0.zip";
async function fixture(t) {
  const dir = await mkdtemp(join(tmpdir(), "davinci-offline-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const resources = join(dir, "src-tauri", "resources");
  const script = join(dir, "scripts", "shared", "build-offline-share-pack.mjs");
  await mkdir(join(dir, "scripts", "shared"), { recursive: true });
  await mkdir(resources, { recursive: true });
  await copyFile(original, script);
  await writeFile(join(resources, "assets-manifest.json"), JSON.stringify({
    assetsVersion: 24, manualImport: { bases: [
      { version: 23, sha256: digest("old") }, { version: 24, sha256: digest("other") }, { version: 24, sha256: digest("assets") },
    ] },
  }));
  await writeFile(join(resources, "runtime-manifest.json"), JSON.stringify({
    platforms: { "darwin-aarch64": { runtimeUrl: "https://example.org/" + runtimeName, runtimeSha256: digest("runtime") } },
  }));
  return { dir, script };
}

for (const runtime of [false, true]) {
  test("离线包组装、说明与完整 SHA256 校验 " + (runtime ? "含运行时" : "无运行时"), async t => {
    const { dir, script } = await fixture(t);
    const src = join(dir, "安装包");
    const out = join(dir, "百度网盘");
    const cv = join(dir, "runtime");
    await mkdir(join(src, "mac"), { recursive: true });
    await mkdir(cv);
    const files = new Map([
      ["工房-0.38.0-setup.exe", "windows"], ["工房_0.38.0_arm.dmg", "macOS"], ["davinci-assets-v24-slim.zip", "assets"],
    ]);
    await writeFile(join(src, "工房-0.38.0-setup.exe"), "windows");
    await writeFile(join(src, "mac", "工房_0.38.0_arm.dmg"), "macOS");
    await writeFile(join(src, "工房_0.38.0_arm.dmg.sig"), "signature");
    await writeFile(join(dir, "slim.zip"), "assets");
    await writeFile(join(cv, "mash-cv-runtime-darwin-aarch64-v0.2.0.zip"), "runtime");
    await writeFile(join(cv, "mash-cv-code-v0.38.0.zip"), "internal");
    await writeFile(join(cv, "private-runtime-backup.zip"), "private");
    for (const old of ["工房_0.37.5_x64.exe", "工房-v0.38.01.dmg", "工房-10.38.0-setup.exe", "工房.dmg"]) {
      await writeFile(join(src, old), "old");
    }
    const args = ["--version", "v0.38.0", "--installers-dir", src, "--assets-zip", join(dir, "slim.zip"), "--out-dir", out];
    if (runtime) {
      args.push("--runtime-dir", cv);
      files.set(brandedRuntimeName, "runtime");
    }
    execFileSync(process.execPath, [script, ...args]);
    const guideName = "百度网盘离线安装与素材导入说明.txt";
    const guide = await readFile(join(out, guideName), "utf8");
    for (const part of ["v0.38.0", "Windows", "macOS", "素材包 → 从本地导入", "davinci-assets-v24-slim.zip",
      "Get-FileHash", "shasum", "免登录反馈", runtime ? "随包运行时" : "不含 CV 运行时", ...(runtime ? [brandedRuntimeName] : [])]) {
      assert.ok(guide.includes(part), part);
    }
    if (runtime) {
      assert.ok(!guide.includes(runtimeName), "离线说明不应再保留 mash-cv-runtime 文件名");
    }
    files.set(guideName, guide);
    assert.deepEqual((await readdir(out)).sort(), [...files.keys(), "SHA256SUMS.txt"].sort());
    const sums = (await readFile(join(out, "SHA256SUMS.txt"), "utf8")).trimEnd().split("\n");
    assert.equal(sums.length, files.size);
    for (const [name, value] of files) {
      assert.equal(await readFile(join(out, name), "utf8"), value);
      assert.ok(sums.includes(createHash("sha256").update(value).digest("hex") + "  " + name));
    }
  });
}

const stable = ["DaVinci_0.38.0_x64-setup.exe", "Workshop-v0.38.0-setup.exe", "DaVinci_0.38.0_aarch64.dmg",
  "Workshop-v0.38.0-x64-setup.exe", "Workshop-v0.38.0-arm64.dmg", "Workshop-v0.38.0-universal.dmg"];
const beta = ["DaVinci_0.38.0-beta.7_x64-setup.exe", "Workshop-v0.38.0-beta.7-aarch64.dmg"];
const prereleases = [...beta, "Workshop-v0.38.0-rc.1-setup.exe", "Workshop-v0.38.0-beta.7-hotfix-setup.exe"];
for (const [title, version, inputs, expected] of [
  ["只有预发布包时拒绝组装正式版", "v0.38.0", prereleases, []],
  ["混放目录只收入正式版", "v0.38.0", [...stable, ...prereleases], stable],
  ["混放目录只收入指定 beta 版本", "0.38.0-beta.7", [...stable, ...prereleases], beta],
]) {
  test(title, async t => {
    const { dir, script } = await fixture(t);
    const src = join(dir, "installers");
    const out = join(dir, "out");
    const assets = join(dir, "assets.zip");
    await mkdir(src);
    await writeFile(assets, "assets");
    for (const name of inputs) await writeFile(join(src, name), name);
    const build = () => execFileSync(process.execPath, [script, "--version", version, "--installers-dir", src,
      "--assets-zip", assets, "--out-dir", out], { stdio: "pipe" });
    if (!expected.length) {
      assert.throws(build, /未找到目标版本/);
      await assert.rejects(readdir(out), { code: "ENOENT" });
      return;
    }
    build();
    assert.deepEqual((await readdir(out)).filter(name => /\.(exe|dmg)$/.test(name)).sort(), [...expected].sort());
  });
}

for (const [kind, reason] of [["old", /素材包 SHA-256/], ["damaged", /素材包 SHA-256/], ["runtime", /运行时 SHA-256/], ["installer", /未找到目标版本/]]) {
  test("输入校验失败不创建输出目录 " + kind, async t => {
    const { dir, script } = await fixture(t);
    const out = join(dir, "out");
    const inputs = join(dir, "inputs");
    await mkdir(inputs);
    await writeFile(join(inputs, kind === "installer" ? "工房-v0.37.5.exe" : "工房v0.38.0.exe"), "installer");
    await writeFile(join(inputs, runtimeName), kind === "runtime" ? "bad" : "runtime");
    const assets = join(inputs, "assets.zip");
    await writeFile(assets, ["old", "damaged"].includes(kind) ? kind : "assets");
    assert.throws(() => execFileSync(process.execPath, [script, "--version", "0.38.0", "--installers-dir", inputs,
      "--assets-zip", assets, "--runtime-dir", inputs, "--out-dir", out], { stdio: "pipe" }), reason);
    await assert.rejects(readdir(out), { code: "ENOENT" });
  });
}

test("已改名为 davinci-cv-runtime 的源压缩包也能直接校验并打包", async t => {
  const { dir, script } = await fixture(t);
  const src = join(dir, "installers");
  const cv = join(dir, "runtime");
  const out = join(dir, "out");
  await mkdir(src);
  await mkdir(cv);
  await writeFile(join(src, "DaVinci_0.38.1_aarch64.dmg"), "macOS");
  await writeFile(join(dir, "slim.zip"), "assets");
  await writeFile(join(cv, brandedRuntimeName), "runtime");
  execFileSync(process.execPath, [
    script,
    "--version", "v0.38.1",
    "--installers-dir", src,
    "--assets-zip", join(dir, "slim.zip"),
    "--runtime-dir", cv,
    "--out-dir", out,
  ]);
  const exported = (await readdir(out)).sort();
  assert.ok(exported.includes(brandedRuntimeName));
  assert.ok(!exported.includes(runtimeName));
});
