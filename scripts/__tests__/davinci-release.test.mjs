import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  assembleVerifiedRelease,
  assertReleaseChannelSafety,
  queryRemoteReleaseState,
  readReleaseNotes,
  validateReleaseIdentity,
} from "../shared/davinci-release.mjs";

test("public mirror tests run parallel verify gates, warm caches, and single-pass Vitest before publication", () => {
  const workflow = fs.readFileSync(
    new URL("../../.github/workflows/davinci-release.yml", import.meta.url),
    "utf8",
  );
  const testRust = workflow.split("\n  test-rust:\n")[1]?.split("\n  test-cv:\n")[0];
  const testCv = workflow.split("\n  test-cv:\n")[1]?.split("\n  test-frontend:\n")[0];
  const testFrontend = workflow.split("\n  test-frontend:\n")[1]?.split("\n  build:\n")[0];
  const [build, publish] = workflow.split("\n  build:\n")[1].split("\n  publish:\n");
  assert.ok(testRust, "missing test-rust job");
  assert.ok(testCv, "missing test-cv job");
  assert.ok(testFrontend, "missing test-frontend job");

  for (const job of [testRust, testCv, testFrontend, build, publish]) {
    assert.match(job, /actions\/checkout@\S+\s+with:\s+fetch-depth: 1\s/);
  }
  for (const job of [testRust, testCv, testFrontend]) {
    assert.match(job, /needs: \[preflight\]/);
    assert.match(job, /runs-on: ubuntu-24\.04/);
  }

  // Rust verification job: full lib + cross-process lock integration + shared rust-cache key.
  assert.match(testRust, /libwebkit2gtk-4\.1-dev/);
  assert.match(
    testRust,
    /^      - run: cargo test --locked --lib --manifest-path src-tauri\/Cargo\.toml\s+- run: cargo test --locked --test device_lock_multiprocess --manifest-path src-tauri\/Cargo\.toml\s*$/m,
  );
  assert.match(testRust, /Swatinem\/rust-cache@v2[\s\S]*workspaces: src-tauri -> target[\s\S]*shared-key:/);

  // CV verification job: in-project Poetry venv cached alongside pypoetry cache.
  assert.match(testCv, /POETRY_VIRTUALENVS_IN_PROJECT:\s*'true'/);
  assert.match(testCv, /cache: pip/);
  assert.match(testCv, /sidecar\/cv-runtime\/\.venv/);
  assert.match(testCv, /~\/\.cache\/pypoetry/);
  assert.ok(testCv.includes("poetry run pytest"));

  // Frontend verification job: runs `pnpm build` (which executes Vitest once) without a redundant `pnpm test`.
  assert.match(testFrontend, /^\s*-\s*run:\s*pnpm build\s*$/m);
  assert.doesNotMatch(testFrontend, /^\s*-\s*run:\s*pnpm test\s*$/m);
  assert.ok(testFrontend.includes("brand-copy-guard.test.mjs"));
  assert.ok(testFrontend.includes("check-source-shape-guards.mjs"));

  // Build job: shares per-platform rust-cache key and skips duplicate Vitest via dedicated CI config override.
  assert.match(build, /needs: \[preflight\]/);
  assert.match(build, /Swatinem\/rust-cache@v2[\s\S]*workspaces: src-tauri -> target[\s\S]*shared-key:/);
  assert.ok(build.includes("--config src-tauri/tauri.ci-build.conf.json"));
  const platforms = [...build.matchAll(/'(\[\{.*\}\])'/g)].map(([, json]) =>
    JSON.parse(json).map(({ platform, os, bundles }) => `${platform} ${os} ${bundles}`));
  const windows = "windows-x86_64 windows-2022 nsis";
  // With the Mac bundle built on a Mac, nothing waits for a hosted Mac or publishes twice.
  assert.deepEqual(platforms, [[windows], ["darwin-aarch64 macos-15 app", windows]]);
  assert.match(build, /inputs\.mac_built_locally\s+&& '\[\{"platform": "windows/);
  assert.match(publish, /if: \$\{\{ !inputs\.mac_built_locally \}\}/);
  assert.doesNotMatch(workflow.split("\njobs:")[0], /^  push:/m);
  assert.match(build, /ln -s \/Applications .*[\s\S]*hdiutil create .* -format UDZO .*DaVinci_\x24\{VERSION\}_aarch64\.dmg/);
  assert.doesNotMatch(build, /osascript|bundle_dmg\.sh/);

  // Verify the CI-only Tauri config overrides ONLY build.beforeBuildCommand (never pubkey/updater/bundle).
  const ciConfig = JSON.parse(
    fs.readFileSync(new URL("../../src-tauri/tauri.ci-build.conf.json", import.meta.url), "utf8"),
  );
  assert.deepEqual(Object.keys(ciConfig).filter((k) => k !== "$schema"), ["build"]);
  assert.deepEqual(ciConfig.build, { beforeBuildCommand: "pnpm vite build" });

  // Publish must fail-closed on ALL verification and build jobs.
  assert.match(publish, /needs: \[preflight, test-rust, test-cv, test-frontend, build\]/);
  assert.doesNotMatch(publish, /always\(\)|continue-on-error: true/);
});

const DAVINCI_PUBKEY =
  "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDE4MDNBRDNBQjcxNEUzOTQKUldTVTR4UzNPcTBER1BYZFkrR1lvMTQwdjA5b3czQXBvS3E3amtNakloVVd0NDdkSnZwMlNBcjQK";
const UPSTREAM_PUBKEY =
  "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEVGODc4MTM2NzI2OTM1NDQKUldSRU5XbHlOb0dINzFpNWk5TnBIQUJzKzN5YXBkZU51VEhLUksyTzg3N2hDOUljSTZVRTcwZ0YK";

function createRepoFixture(t, {
  tauriVersion = "0.36.0",
  cargoVersion = "0.36.0",
  versionsTomlVersion = "0.36.0",
  macPubkey = DAVINCI_PUBKEY,
  winPubkey = DAVINCI_PUBKEY,
} = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "davinci-release-test-"));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  fs.mkdirSync(path.join(dir, "src-tauri"), { recursive: true });
  fs.writeFileSync(
    path.join(dir, "src-tauri/tauri.conf.json"),
    JSON.stringify({
      productName: "DaVinci",
      version: tauriVersion,
      plugins: { updater: { pubkey: macPubkey } },
    }),
  );
  fs.writeFileSync(
    path.join(dir, "src-tauri/tauri.windows.conf.json"),
    JSON.stringify({
      plugins: { updater: { pubkey: winPubkey } },
    }),
  );
  fs.writeFileSync(
    path.join(dir, "src-tauri/Cargo.toml"),
    `[package]\nname = "mash"\nversion = "${cargoVersion}"\n`,
  );
  fs.writeFileSync(
    path.join(dir, "versions.toml"),
    `[app]\nversion = "${versionsTomlVersion}"\n`,
  );
  return dir;
}

function createDistFixture(t, { emptySig = false } = {}) {
  const distDir = fs.mkdtempSync(path.join(os.tmpdir(), "davinci-dist-test-"));
  const outDir = fs.mkdtempSync(path.join(os.tmpdir(), "davinci-out-test-"));
  t.after(() => {
    fs.rmSync(distDir, { recursive: true, force: true });
    fs.rmSync(outDir, { recursive: true, force: true });
  });
  const macDir = path.join(distDir, "davinci-build-darwin-aarch64");
  const winDir = path.join(distDir, "davinci-build-windows-x86_64");
  fs.mkdirSync(macDir, { recursive: true });
  fs.mkdirSync(winDir, { recursive: true });

  fs.writeFileSync(path.join(macDir, "DaVinci.app.tar.gz"), "mac-tar-payload");
  fs.writeFileSync(path.join(macDir, "DaVinci.app.tar.gz.sig"), emptySig ? "   \n" : "bWFjLXNpZw==");
  fs.writeFileSync(path.join(macDir, "DaVinci_0.36.0_aarch64.dmg"), "mac-dmg-payload");

  fs.writeFileSync(path.join(winDir, "DaVinci_0.36.0_x64-setup.exe"), "win-exe-payload");
  fs.writeFileSync(path.join(winDir, "DaVinci_0.36.0_x64-setup.exe.sig"), "d2luLXNpZw==");
  return { distDir, outDir };
}

test("validateReleaseIdentity rejects mismatched tags, reserved tags, version drift, and upstream pubkeys", (t) => {
  const repo = createRepoFixture(t);

  const ok = validateReleaseIdentity({ rootDir: repo, refType: "tag", refName: "v0.36.0" });
  assert.equal(ok.tag, "v0.36.0");
  assert.equal(ok.version, "0.36.0");

  assert.throws(
    () => validateReleaseIdentity({ rootDir: repo, refType: "tag", refName: "v0.37.0" }),
    /Git tag mismatch/,
  );
  assert.throws(
    () => validateReleaseIdentity({ rootDir: repo, inputTag: "v0.34.0" }),
    /Release tag mismatch/,
  );
  assert.throws(
    () => validateReleaseIdentity({ rootDir: repo, inputTag: "app-latest" }),
    /Refusing reserved release tag/,
  );

  const badCargo = createRepoFixture(t, { cargoVersion: "0.35.0" });
  assert.throws(() => validateReleaseIdentity({ rootDir: badCargo }), /Version mismatch/);

  const badUpstream = createRepoFixture(t, {
    macPubkey: UPSTREAM_PUBKEY,
    winPubkey: UPSTREAM_PUBKEY,
  });
  assert.throws(() => validateReleaseIdentity({ rootDir: badUpstream }), /upstream Mash/);
});

test("refuses to query or generate updater links for a different repository", () => {
  const repo = "other-owner/fgo-davinci-workshop";
  let queried = false;
  assert.throws(() => queryRemoteReleaseState({
    repo, tag: "v0.36.0", runGh: () => { queried = true; },
  }), /Unexpected DaVinci Workshop release repository/);
  assert.equal(queried, false);
  assert.throws(() => assembleVerifiedRelease({ repo }), /Unexpected DaVinci Workshop release repository/);
});

test("queryRemoteReleaseState distinguishes 404 from transient API failure and fails closed on network/5xx errors", () => {
  // All 404 -> clean first-time release state.
  const emptyState = queryRemoteReleaseState({
    repo: "leonzhou19940810/fgo-davinci-workshop",
    tag: "v0.36.0",
    runGh: () => ({ status: 1, stdout: "", stderr: "gh: Not Found (HTTP 404)" }),
  });
  assert.equal(emptyState.existingReleaseCommit, "");
  assert.equal(emptyState.existingFeed, null);
  assert.equal(emptyState.existingRelease, null);

  // Persistent 500 error MUST throw fail-closed after bounded retries instead of returning null.
  let attempts = 0;
  assert.throws(
    () =>
      queryRemoteReleaseState({
        repo: "leonzhou19940810/fgo-davinci-workshop",
        tag: "v0.36.0",
        maxAttempts: 3,
        runGh: () => {
          attempts += 1;
          return { status: 1, stdout: "", stderr: "gh: Internal Server Error (HTTP 500)" };
        },
      }),
    /fail-closed/,
  );
  assert.equal(attempts, 3);

  // Transient error that recovers on attempt 2 succeeds and preserves newer app-latest feed.
  let feedAttempts = 0;
  const recovered = queryRemoteReleaseState({
    repo: "leonzhou19940810/fgo-davinci-workshop",
    tag: "v0.36.0",
    maxAttempts: 3,
    runGh: (args) => {
      const endpoint = args[args.length - 1];
      if (endpoint.endsWith("/git/ref/tags/v0.36.0")) {
        return { status: 1, stdout: "", stderr: "HTTP 404 Not Found" };
      }
      if (endpoint.endsWith("/releases/tags/app-latest")) {
        feedAttempts += 1;
        if (feedAttempts === 1) {
          return { status: 1, stdout: "", stderr: "dial tcp: i/o timeout" };
        }
        return {
          status: 0,
          stdout: JSON.stringify({ assets: [{ id: 99, name: "latest.json" }] }),
          stderr: "",
        };
      }
      if (endpoint.endsWith("/releases/assets/99")) {
        return { status: 0, stdout: JSON.stringify({ version: "0.37.0" }), stderr: "" };
      }
      if (endpoint.endsWith("/releases/tags/v0.36.0")) {
        return { status: 1, stdout: "", stderr: "HTTP 404 Not Found" };
      }
      throw new Error(`Unexpected gh call: ${args.join(" ")}`);
    },
  });
  assert.equal(recovered.existingFeed?.version, "0.37.0");
  assert.throws(
    () => assertReleaseChannelSafety({ version: "0.36.0", tag: "v0.36.0", existingFeed: recovered.existingFeed }),
    /Refusing to downgrade/,
  );
});

test("assembleVerifiedRelease preserves existing release assets without clobbering, reuses pub_date, and enforces signatures", (t) => {
  const { distDir, outDir } = createDistFixture(t);
  const verifiedCalls = [];
  const fakeVerify = (file, sig, key) => {
    verifiedCalls.push({ file: path.basename(file), sig: path.basename(sig), key });
  };

  const first = assembleVerifiedRelease({
    version: "0.36.0",
    tag: "v0.36.0",
    repo: "leonzhou19940810/fgo-davinci-workshop",
    pubkey: DAVINCI_PUBKEY,
    distDir,
    outDir,
    pubDate: "2026-12-12T08:00:00.000Z",
    verifySigFn: fakeVerify,
  });
  assert.equal(verifiedCalls.length, 2);
  assert.equal(first.releaseExists, false);
  assert.equal(first.missingAssets.length, 7);

  // Identical retry against existing release preserves pub_date and only reports truly missing assets.
  const retry = assembleVerifiedRelease({
    version: "0.36.0",
    tag: "v0.36.0",
    repo: "leonzhou19940810/fgo-davinci-workshop",
    pubkey: DAVINCI_PUBKEY,
    distDir,
    outDir,
    pubDate: "2026-12-12T09:00:00.000Z",
    existingRelease: {
      exists: true,
      assets: [
        "DaVinci.app.tar.gz",
        "DaVinci.app.tar.gz.sig",
        "DaVinci_0.36.0_aarch64.dmg",
        "DaVinci_0.36.0_x64-setup.exe",
        "DaVinci_0.36.0_x64-setup.exe.sig",
        "SHA256SUMS.txt",
      ],
      checksumsText: first.checksumsText,
      latestJson: first.latest,
    },
    verifySigFn: fakeVerify,
  });
  assert.equal(retry.releaseExists, true);
  assert.equal(retry.latest.pub_date, "2026-12-12T08:00:00.000Z");
  assert.deepEqual(retry.missingAssets, ["latest.json"]);

  // Mutated existing release checksums are rejected.
  assert.throws(
    () =>
      assembleVerifiedRelease({
        version: "0.36.0",
        tag: "v0.36.0",
        repo: "leonzhou19940810/fgo-davinci-workshop",
        pubkey: DAVINCI_PUBKEY,
        distDir,
        outDir,
        existingRelease: {
          exists: true,
          assets: ["SHA256SUMS.txt"],
          checksumsText: "0000000000000000000000000000000000000000000000000000000000000000  DaVinci.app.tar.gz\n",
          latestJson: null,
        },
        verifySigFn: fakeVerify,
      }),
    /different SHA256SUMS/,
  );

  // Cryptographic verification failure blocks publish.
  assert.throws(
    () =>
      assembleVerifiedRelease({
        version: "0.36.0",
        tag: "v0.36.0",
        repo: "leonzhou19940810/fgo-davinci-workshop",
        pubkey: DAVINCI_PUBKEY,
        distDir,
        outDir,
        verifySigFn: () => {
          throw new Error("Signature verification failed");
        },
      }),
    /Signature verification failed/,
  );

  // Empty signature file is rejected even before invoking minisign.
  const emptyFixture = createDistFixture(t, { emptySig: true });
  assert.throws(
    () =>
      assembleVerifiedRelease({
        version: "0.36.0",
        tag: "v0.36.0",
        repo: "leonzhou19940810/fgo-davinci-workshop",
        pubkey: DAVINCI_PUBKEY,
        distDir: emptyFixture.distDir,
        outDir: emptyFixture.outDir,
        verifySigFn: fakeVerify,
      }),
    /Empty updater signature/,
  );
});

test("assemble writes Markdown from --notes-file or RELEASE_NOTES_FILE, with the original summary as fallback", (t) => {
  const { distDir, outDir } = createDistFixture(t);
  const file = path.join(distDir, "更新 日志.md");
  const markdown = "## 新功能\n\n- 支持 **更新提醒**\n  - 自动联网复查\n";
  fs.writeFileSync(file, markdown);
  function assemble(args, env = {}) {
    assembleVerifiedRelease({
      version: "0.36.0",
      tag: "v0.36.0",
      repo: "leonzhou19940810/fgo-davinci-workshop",
      pubkey: DAVINCI_PUBKEY,
      notes: readReleaseNotes(args, env),
      distDir,
      outDir,
      verifySigFn: () => {},
    });
    return JSON.parse(fs.readFileSync(path.join(outDir, "latest.json"), "utf8")).notes;
  }

  assert.equal(assemble(["--notes-file", file], { RELEASE_NOTES_FILE: "unused.md" }), markdown);
  assert.equal(assemble([], { RELEASE_NOTES_FILE: file }), markdown);
  const summary = assemble([]);
  assert.match(summary, /达·芬奇工房（DaVinci） v0\.36\.0/);
  assert.match(summary, /详细变更请见 GitHub Release 页面/);
  fs.writeFileSync(file, "  \n");
  assert.equal(assemble(["--notes-file", file]), summary);
});
