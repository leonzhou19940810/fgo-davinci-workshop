import { createHash } from "node:crypto";
import { constants, createReadStream } from "node:fs";
import { copyFile, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: Object.fromEntries(["version", "installers-dir", "assets-zip", "out-dir", "runtime-dir"]
    .map(name => [name, { type: "string" }])),
});
for (const option of ["version", "installers-dir", "assets-zip", "out-dir"]) {
  if (!values[option]?.trim()) throw new Error("缺少参数 --" + option);
}

async function filesIn(dir, pattern) {
  return (await readdir(dir, { withFileTypes: true, recursive: true }))
    .filter(file => file.isFile() && pattern.test(file.name))
    .map(file => join(file.parentPath, file.name))
    .sort();
}

async function sha256(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}

const version = values.version.replace(/^v/, "");
const out = values["out-dir"];
async function manifest(name) {
  return JSON.parse(await readFile(new URL("../../src-tauri/resources/" + name + "-manifest.json", import.meta.url), "utf8"));
}

const instructions = "百度网盘离线安装与素材导入说明.txt";
function installerVersion(path) {
  const stem = basename(path).replace(/(?:[-_ ](?:setup|x64|x86_64|aarch64|arm64|arm|universal))*\.(?:exe|dmg)$/i, "");
  return stem.match(/(?:^|[-_ ]|v)(\d+\.\d+\.\d+(?:-[\da-z-]+(?:\.[\da-z-]+)*)?(?:\+[\da-z-]+(?:\.[\da-z-]+)*)?)$/i)?.[1];
}
const installers = (await filesIn(values["installers-dir"], /\.(exe|dmg)$/i))
  .filter(path => installerVersion(path) === version);
if (!installers.length) throw new Error("未找到目标版本 v" + version + " 的 .exe 或 .dmg 安装包");

const { assetsVersion, manualImport } = await manifest("assets");
const assets = "davinci-assets-v" + assetsVersion + "-slim.zip";
const assetHash = await sha256(values["assets-zip"]);
if (!manualImport.bases.some(base => base.version === assetsVersion && base.sha256.toLowerCase() === assetHash)) {
  throw new Error("素材包 SHA-256 与清单目标版本 v" + assetsVersion + " 不匹配");
}
function brandedRuntimeName(sourceName) {
  return sourceName.replace(/^mash-cv-runtime-/i, "davinci-cv-runtime-");
}

const runtimes = [];
if (values["runtime-dir"]) {
  const { platforms } = await manifest("runtime");
  const allowed = new Map();
  for (const platform of Object.values(platforms)) {
    const upstreamName = basename(new URL(platform.runtimeUrl).pathname);
    const exportName = brandedRuntimeName(upstreamName);
    const spec = { exportName, sha256: platform.runtimeSha256.toLowerCase() };
    allowed.set(upstreamName, spec);
    allowed.set(exportName, spec);
  }
  const seenRuntimes = new Set();
  for (const path of await filesIn(values["runtime-dir"], /\.zip$/)) {
    const name = basename(path);
    const spec = allowed.get(name);
    if (!spec) continue;
    if (await sha256(path) !== spec.sha256) throw new Error("运行时 SHA-256 与清单不匹配：" + name);
    if (seenRuntimes.has(spec.exportName)) continue;
    seenRuntimes.add(spec.exportName);
    runtimes.push([spec.exportName, path]);
  }
}
const files = [...installers.map(path => [basename(path), path]), ...runtimes];
files.push([assets, values["assets-zip"]]);
const names = files.map(([name]) => name.toLowerCase());
if (new Set(names).size !== names.length) throw new Error("存在同名文件，请按平台区分文件名");

const guide = `达·芬奇工房 v${version} ｜ 百度网盘离线安装与素材导入说明

一、下载与校验
只需下载自己系统对应的安装包、${assets}、匹配的 CV 运行时（如尚未安装）以及 SHA256SUMS.txt。两个资源 ZIP 请保留原样，不要解压。
在下载目录打开终端，将下面的文件名换成实际下载的文件，逐个核对。
Windows PowerShell：Get-FileHash -Algorithm SHA256 -LiteralPath ".\\${assets}"
macOS 终端：shasum -a 256 "${assets}"
将 64 位结果与 SHA256SUMS.txt 中同名文件那一行比较，大小写无关。若不一致，请重新下载，核对前不要安装。

二、安装应用
Windows：双击对应的 .exe 安装包，按提示安装后从开始菜单启动。
macOS：选择匹配芯片的 .dmg，双击打开，将达·芬奇工房拖到「应用程序」后启动。
本包安装文件
${installers.map(file => "  " + basename(file)).join("\n")}

三、离线导入
首次启动在准备页找到「素材包」，点击「从本地导入」，选择 ${assets}。已进入应用可从「设置 → 资源管理 → 素材包 → 从本地导入」一键导入。
若提示 CV 运行时未安装，请在同页「CV 运行时 → 从本地导入」选择与当前系统、芯片及应用要求版本一致的运行时 ZIP。
${runtimes.length ? "随包运行时\n" + runtimes.map(([name]) => "  " + name).join("\n") : "本包不含 CV 运行时。如本机尚未安装，请向分享者索取对应 ZIP。"}
等两项均显示已就绪，再按应用提示连接模拟器或安卓设备。不需要访问 GitHub。

四、问题反馈
「设置 → 基础设置 → 应用更新与反馈 → 免登录反馈」
国内反馈表 https://kcnxk6y360mv.feishu.cn/share/base/shrcn0OqfgssQ1hTeWyFskEAE1b
请注明应用版本、系统与芯片、出错步骤，可附状态栏导出的脱敏诊断包。请勿上传原始抓包或账号凭据。
`;

await mkdir(out, { recursive: true });
const sums = [];
for (const [name, source] of files) {
  const dest = join(out, name);
  await copyFile(source, dest, constants.COPYFILE_EXCL);
  sums.push(`${await sha256(dest)}  ${name}`);
}
await writeFile(join(out, instructions), guide, { flag: "wx" });
sums.push(`${await sha256(join(out, instructions))}  ${instructions}`);
await writeFile(join(out, "SHA256SUMS.txt"), sums.join("\n") + "\n", { flag: "wx" });
