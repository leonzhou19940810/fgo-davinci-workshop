import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { verifySignature } from "./app-release/candidate.mjs";
import { compareVersions } from "./updater-manifest.mjs";

const SEMVER_RE = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;
const RESERVED_TAGS = new Set(["app-latest", "data-pack-cn-latest", "latest", "stable", "beta"]);
const REQUIRED_PLATFORMS = [
  {
    platform: "darwin-aarch64",
    dirName: "davinci-build-darwin-aarch64",
    updaterSuffix: ".app.tar.gz",
    extraRequiredSuffix: ".dmg",
  },
  {
    platform: "windows-x86_64",
    dirName: "davinci-build-windows-x86_64",
    updaterSuffix: "-setup.exe",
    extraRequiredSuffix: null,
  },
];

// Upstream Mash Ed25519 public key bodies (42 bytes raw Minisign payload, base64).
const UPSTREAM_MASH_RAW_KEYS = new Set([
  "RWRENWlyNoGH71i5i9NpHABs+3yapdeNuTHKRK2O877hC9IcI6UE70gF",
  "RWR20BRnN6s0iCjxu5pLkfGjPL1eBIDHbkKzatsKR2BXXdd5S7eyWpvM",
]);

function parseTomlVersion(tomlText, sectionHeader) {
  const lines = tomlText.split(/\r?\n/);
  let inSection = false;
  for (const rawLine of lines) {
    const line = rawLine.replace(/#.*$/, "").trim();
    if (!line) continue;
    if (line.startsWith("[") && line.endsWith("]")) {
      inSection = line === sectionHeader;
      continue;
    }
    if (inSection) {
      const match = /^version\s*=\s*"([^"]+)"/.exec(line);
      if (match) return match[1].trim();
    }
  }
  return null;
}

export function decodeMinisignPublicKeyBody(encodedPublicKey) {
  const raw = Buffer.from(String(encodedPublicKey || "").trim(), "base64").toString("utf8");
  const lines = raw.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
  if (lines.length !== 2) {
    throw new Error("Invalid Minisign public key format: expected 2 non-empty lines");
  }
  const keyBytes = Buffer.from(lines[1], "base64");
  if (keyBytes.length !== 42 || keyBytes.subarray(0, 2).toString("ascii") !== "Ed") {
    throw new Error("Invalid Minisign public key payload");
  }
  return lines[1];
}

export function validateReleaseIdentity({
  rootDir = process.cwd(),
  inputTag = "",
  refType = "",
  refName = "",
} = {}) {
  const macConf = JSON.parse(
    fs.readFileSync(path.join(rootDir, "src-tauri/tauri.conf.json"), "utf8"),
  );
  const winConf = JSON.parse(
    fs.readFileSync(path.join(rootDir, "src-tauri/tauri.windows.conf.json"), "utf8"),
  );
  const cargoToml = fs.readFileSync(path.join(rootDir, "src-tauri/Cargo.toml"), "utf8");
  const versionsToml = fs.readFileSync(path.join(rootDir, "versions.toml"), "utf8");

  const version = String(macConf.version || "").trim();
  if (!SEMVER_RE.test(version)) {
    throw new Error(`Invalid version in src-tauri/tauri.conf.json: ${version}`);
  }
  const cargoVersion = parseTomlVersion(cargoToml, "[package]");
  const versionsAppVersion = parseTomlVersion(versionsToml, "[app]");
  if (cargoVersion !== version) {
    throw new Error(
      `Version mismatch: tauri.conf.json=${version} vs src-tauri/Cargo.toml=${cargoVersion}`,
    );
  }
  if (versionsAppVersion !== version) {
    throw new Error(
      `Version mismatch: tauri.conf.json=${version} vs versions.toml=${versionsAppVersion}`,
    );
  }

  const macPubkey = String(macConf.plugins?.updater?.pubkey || "").trim();
  const winPubkey = String(winConf.plugins?.updater?.pubkey || "").trim();
  if (!macPubkey || macPubkey !== winPubkey) {
    throw new Error("macOS and Windows updater pubkey must both be set and identical");
  }
  const keyBody = decodeMinisignPublicKeyBody(macPubkey);
  if (UPSTREAM_MASH_RAW_KEYS.has(keyBody)) {
    throw new Error("Refusing to release with upstream Mash updater public key");
  }

  const expectedTag = `v${version}`;
  const trimmedInput = String(inputTag || "").trim();
  const trimmedRef = String(refName || "").trim();
  if (trimmedInput) {
    if (RESERVED_TAGS.has(trimmedInput)) {
      throw new Error(`Refusing reserved release tag: ${trimmedInput}`);
    }
    if (trimmedInput !== expectedTag) {
      throw new Error(
        `Release tag mismatch: input tag '${trimmedInput}' does not match expected '${expectedTag}' (version ${version})`,
      );
    }
  }
  if (refType === "tag" && trimmedRef !== expectedTag) {
    throw new Error(
      `Git tag mismatch: pushed tag '${trimmedRef}' does not match expected '${expectedTag}' (version ${version})`,
    );
  }

  return {
    version,
    tag: expectedTag,
    productName: String(macConf.productName || "DaVinci").trim(),
    pubkey: macPubkey,
  };
}

function defaultGhRunner(args) {
  const result = spawnSync("gh", args, { encoding: "utf8" });
  if (result.error) {
    return { status: 1, stdout: "", stderr: result.error.message };
  }
  return {
    status: result.status ?? 1,
    stdout: result.stdout ?? "",
    stderr: result.stderr ?? "",
  };
}

function isExplicitNotFound(stderr, stdout) {
  const combined = `${stderr || ""}\n${stdout || ""}`;
  return /\bHTTP 404\b|\b404 Not Found\b|release not found|"status":\s*"404"/i.test(combined);
}

function runGhFailClosed(args, { runGh = defaultGhRunner, allowNotFound = false, maxAttempts = 3 } = {}) {
  let lastError = "";
  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    const res = runGh(args);
    if (res.status === 0) {
      return { found: true, stdout: res.stdout };
    }
    if (allowNotFound && isExplicitNotFound(res.stderr, res.stdout)) {
      return { found: false, stdout: "" };
    }
    lastError = (res.stderr || res.stdout || `exit code ${res.status}`).trim();
  }
  throw new Error(`GitHub remote state query failed (fail-closed) for 'gh ${args.join(" ")}': ${lastError}`);
}

function assertWorkshopRepo(repo) {
  if (repo !== "leonzhou19940810/fgo-davinci-workshop") {
    throw new Error(`Unexpected DaVinci Workshop release repository: ${repo}`);
  }
}

export function queryRemoteReleaseState({
  repo,
  tag,
  runGh = defaultGhRunner,
  maxAttempts = 3,
} = {}) {
  assertWorkshopRepo(repo);
  const opts = { runGh, maxAttempts };

  // 1. Resolve existing git tag commit SHA (explicit 404 means tag does not exist yet).
  let existingReleaseCommit = "";
  const tagRefRes = runGhFailClosed(
    ["api", `repos/${repo}/git/ref/tags/${tag}`],
    { ...opts, allowNotFound: true },
  );
  if (tagRefRes.found) {
    const refObj = JSON.parse(tagRefRes.stdout);
    if (refObj.object?.type === "tag") {
      const annotatedRes = runGhFailClosed(
        ["api", `repos/${repo}/git/tags/${refObj.object.sha}`],
        opts,
      );
      existingReleaseCommit = String(JSON.parse(annotatedRes.stdout).object?.sha || "").trim();
    } else {
      existingReleaseCommit = String(refObj.object?.sha || "").trim();
    }
    if (!existingReleaseCommit) {
      throw new Error(`Could not resolve commit SHA for existing tag ${tag}`);
    }
  }

  // 2. Fetch rolling app-latest feed (explicit 404 means no rolling feed published yet).
  let existingFeed = null;
  const feedRelRes = runGhFailClosed(
    ["api", `repos/${repo}/releases/tags/app-latest`],
    { ...opts, allowNotFound: true },
  );
  if (feedRelRes.found) {
    const feedRel = JSON.parse(feedRelRes.stdout);
    const feedAsset = (feedRel.assets || []).find((asset) => asset.name === "latest.json");
    if (!feedAsset) {
      throw new Error("Existing app-latest release is missing latest.json; refusing to proceed");
    }
    const feedBody = runGhFailClosed(
      ["api", "-H", "Accept: application/octet-stream", `repos/${repo}/releases/assets/${feedAsset.id}`],
      opts,
    );
    existingFeed = JSON.parse(feedBody.stdout);
  }

  // 3. Fetch existing versioned release metadata + SHA256SUMS.txt + latest.json (if present).
  let existingRelease = null;
  const verRelRes = runGhFailClosed(
    ["api", `repos/${repo}/releases/tags/${tag}`],
    { ...opts, allowNotFound: true },
  );
  if (verRelRes.found) {
    const verRel = JSON.parse(verRelRes.stdout);
    const assets = (verRel.assets || []).map((asset) => asset.name);
    const sumsAsset = (verRel.assets || []).find((asset) => asset.name === "SHA256SUMS.txt");
    const latestAsset = (verRel.assets || []).find((asset) => asset.name === "latest.json");
    const checksumsText = sumsAsset
      ? runGhFailClosed(
          ["api", "-H", "Accept: application/octet-stream", `repos/${repo}/releases/assets/${sumsAsset.id}`],
          opts,
        ).stdout
      : null;
    const latestJson = latestAsset
      ? JSON.parse(
          runGhFailClosed(
            ["api", "-H", "Accept: application/octet-stream", `repos/${repo}/releases/assets/${latestAsset.id}`],
            opts,
          ).stdout,
        )
      : null;
    existingRelease = {
      exists: true,
      assets,
      checksumsText,
      latestJson,
    };
  }

  return {
    existingReleaseCommit,
    existingFeed,
    existingRelease,
  };
}

export function assertReleaseChannelSafety({
  version,
  tag,
  currentSha = "",
  existingReleaseCommit = "",
  existingFeed = null,
} = {}) {
  if (existingFeed?.version) {
    if (compareVersions(existingFeed.version, version) > 0) {
      throw new Error(
        `Refusing to downgrade rolling updater feed app-latest from ${existingFeed.version} to ${version}`,
      );
    }
  }
  const normalizedExistingCommit = String(existingReleaseCommit || "").trim();
  const normalizedCurrentSha = String(currentSha || "").trim();
  if (
    normalizedExistingCommit &&
    normalizedCurrentSha &&
    normalizedExistingCommit !== normalizedCurrentSha
  ) {
    throw new Error(
      `Release ${tag} already exists at commit ${normalizedExistingCommit}; refusing to overwrite with ${normalizedCurrentSha}`,
    );
  }
}

export function assembleVerifiedRelease({
  version,
  tag,
  repo,
  pubkey,
  distDir,
  outDir,
  existingFeed = null,
  existingRelease = null,
  notes,
  verifySigFn = verifySignature,
  pubDate = new Date().toISOString(),
}) {
  assertWorkshopRepo(repo);
  assertReleaseChannelSafety({ version, tag, existingFeed });

  const baseUrl = `https://github.com/${repo}/releases/download/${tag}`;
  fs.mkdirSync(outDir, { recursive: true });

  const platforms = {};
  const checksums = [];
  const producedFiles = [];

  for (const spec of REQUIRED_PLATFORMS) {
    const dir = path.join(distDir, spec.dirName);
    if (!fs.existsSync(dir)) {
      throw new Error(`Missing build artifact directory for ${spec.platform}: ${dir}`);
    }
    const files = fs.readdirSync(dir).sort();
    const updaterFile = files.find(
      (f) => f.endsWith(spec.updaterSuffix) && !f.endsWith(".sig"),
    );
    if (!updaterFile) {
      throw new Error(`Missing updater artifact (*${spec.updaterSuffix}) for ${spec.platform}`);
    }
    const sigFile = `${updaterFile}.sig`;
    if (!files.includes(sigFile)) {
      throw new Error(`Missing updater signature (${sigFile}) for ${spec.platform}`);
    }
    if (
      spec.extraRequiredSuffix &&
      !files.some((f) => f.endsWith(spec.extraRequiredSuffix))
    ) {
      throw new Error(
        `Missing installer artifact (*${spec.extraRequiredSuffix}) for ${spec.platform}`,
      );
    }

    const artifactPath = path.join(dir, updaterFile);
    const sigPath = path.join(dir, sigFile);
    const signatureText = fs.readFileSync(sigPath, "utf8").trim();
    if (!signatureText) {
      throw new Error(`Empty updater signature file for ${spec.platform}: ${sigFile}`);
    }
    // Cryptographically verify that the artifact signature matches the bundled updater pubkey.
    verifySigFn(artifactPath, sigPath, pubkey);

    for (const file of files) {
      const src = path.join(dir, file);
      const dst = path.join(outDir, file);
      fs.copyFileSync(src, dst);
      producedFiles.push(file);
      if (!file.endsWith(".sig")) {
        const hash = crypto.createHash("sha256").update(fs.readFileSync(dst)).digest("hex");
        checksums.push(`${hash}  ${file}`);
      }
    }

    platforms[spec.platform] = {
      signature: signatureText,
      url: `${baseUrl}/${encodeURIComponent(updaterFile)}`,
    };
  }

  const checksumsText = `${checksums.sort().join("\n")}\n`;
  let effectivePubDate = pubDate;
  let releaseExists = false;
  let missingAssets = [...producedFiles, "latest.json", "SHA256SUMS.txt"];

  if (existingRelease?.exists) {
    releaseExists = true;
    if (existingRelease.checksumsText === null) {
      throw new Error(
        `Release ${tag} already exists without SHA256SUMS.txt; refusing to overwrite unknown release artifacts`,
      );
    }
    if (existingRelease.checksumsText.trim() !== checksumsText.trim()) {
      throw new Error(
        `Release ${tag} already published with different SHA256SUMS; refusing to mutate published release artifacts`,
      );
    }
    if (existingRelease.latestJson?.pub_date) {
      effectivePubDate = existingRelease.latestJson.pub_date;
    }
    const present = new Set(existingRelease.assets || []);
    missingAssets = missingAssets.filter((name) => !present.has(name));
  }

  const latest = {
    version,
    notes: notes ?? `达·芬奇工房（DaVinci） ${tag}\n\n基于开源项目 Mash（ZaiZheTingDun，MIT License）二次开发。详细变更请见 GitHub Release 页面。`,
    pub_date: effectivePubDate,
    platforms,
  };
  fs.writeFileSync(path.join(outDir, "latest.json"), `${JSON.stringify(latest, null, 2)}\n`, "utf8");
  fs.writeFileSync(path.join(outDir, "SHA256SUMS.txt"), checksumsText, "utf8");
  return {
    latest,
    checksumsText,
    releaseExists,
    missingAssets,
  };
}

function getArg(args, flag) {
  const idx = args.indexOf(flag);
  return idx >= 0 ? args[idx + 1] : undefined;
}

export function readReleaseNotes(args, env = process.env) {
  const file = getArg(args, "--notes-file") || env.RELEASE_NOTES_FILE;
  if (!file) return undefined;
  const markdown = fs.readFileSync(file, "utf8");
  return markdown.trim() ? markdown : undefined;
}

function main() {
  const [command, ...args] = process.argv.slice(2);
  const identity = validateReleaseIdentity({
    rootDir: process.cwd(),
    inputTag: process.env.INPUT_TAG,
    refType: process.env.GITHUB_REF_TYPE,
    refName: process.env.GITHUB_REF_NAME,
  });

  if (command === "preflight") {
    let remote = { existingReleaseCommit: "", existingFeed: null, existingRelease: null };
    if (process.env.GITHUB_REPOSITORY && process.env.GH_TOKEN) {
      remote = queryRemoteReleaseState({
        repo: process.env.GITHUB_REPOSITORY,
        tag: identity.tag,
      });
    }
    assertReleaseChannelSafety({
      version: identity.version,
      tag: identity.tag,
      currentSha: process.env.GITHUB_SHA,
      existingReleaseCommit: remote.existingReleaseCommit,
      existingFeed: remote.existingFeed,
    });
    if (process.env.GITHUB_OUTPUT) {
      fs.appendFileSync(
        process.env.GITHUB_OUTPUT,
        `tag=${identity.tag}\nversion=${identity.version}\n`,
      );
    }
    console.log(`Preflight OK: ${identity.productName} ${identity.tag} (${identity.version})`);
    return;
  }

  if (command === "assemble") {
    const distDir = getArg(args, "--dist") || "dist-release";
    const outDir = getArg(args, "--out") || "publish-assets";
    const missingListPath = getArg(args, "--missing-out");
    const notes = readReleaseNotes(args);
    const remote = queryRemoteReleaseState({
      repo: process.env.GITHUB_REPOSITORY,
      tag: identity.tag,
    });
    assertReleaseChannelSafety({
      version: identity.version,
      tag: identity.tag,
      currentSha: process.env.GITHUB_SHA,
      existingReleaseCommit: remote.existingReleaseCommit,
      existingFeed: remote.existingFeed,
    });
    const { latest, releaseExists, missingAssets } = assembleVerifiedRelease({
      version: identity.version,
      tag: identity.tag,
      repo: process.env.GITHUB_REPOSITORY,
      pubkey: identity.pubkey,
      notes,
      distDir,
      outDir,
      existingFeed: remote.existingFeed,
      existingRelease: remote.existingRelease,
    });
    if (missingListPath) {
      fs.writeFileSync(
        missingListPath,
        missingAssets.map((name) => path.join(outDir, name)).join("\n") +
          (missingAssets.length ? "\n" : ""),
        "utf8",
      );
    }
    if (process.env.GITHUB_OUTPUT) {
      fs.appendFileSync(
        process.env.GITHUB_OUTPUT,
        `tag=${identity.tag}\nversion=${identity.version}\nrelease_exists=${releaseExists}\nmissing_count=${missingAssets.length}\n`,
      );
    }
    console.log(
      `Verified & assembled ${identity.tag} (release_exists=${releaseExists}, missing_assets=${missingAssets.length}) for platforms: ${Object.keys(latest.platforms).join(", ")}`,
    );
    return;
  }

  throw new Error(`Unknown command: ${command} (expected 'preflight' or 'assemble')`);
}

if (
  process.argv[1] &&
  fs.realpathSync.native(fileURLToPath(import.meta.url)) === fs.realpathSync.native(process.argv[1])
) {
  main();
}
