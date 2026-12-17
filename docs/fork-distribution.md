# 独立分支公开发布清单（Mode 2）

本清单用于将当前基于 Mash（MIT 协议）二次开发的定制分支整理为可公开分发的独立版本（如面向 B站 / 抖音 / GitHub Releases 分发），同时确保合规、安全且不误用上游基础设施。

## 1. 确定独立名称与标识

定好分支的新产品名后，需要统一更新以下标识，避免与官方 Mash 冲突或互相覆盖：

- `src-tauri/tauri.conf.json`：更新 `productName`、`identifier`（如 `com.yourname.yourapp`）、窗口标题 `title`
- `src-tauri/tauri.windows.conf.json`：同步 Windows 打包配置与安装器显示名
- `src-tauri/Cargo.toml` / `package.json`：更新包名、版本与描述
- `src/config/forkAttribution.ts`：更新 `forkDisplayName`、`maintainerLabel` 与 `maintainerNote`
- **旧数据迁移提示**：更改 `identifier` 后，macOS 数据目录会从 `~/Library/Application Support/com.xiaotongx.mash/` 切换到新目录；公开发布前可在首次启动引导中提示老用户导出/导入队伍配置，避免直接覆盖官方版数据。

## 2. 配置个人赞赏码（保留双署名）

1. 将个人收款码图片放入 `src-tauri/resources/images/sponsorship/`（建议命名 `fork-wechat.png`、`fork-alipay.png`）。
2. 在 `src/config/forkAttribution.ts` 中静态导入这两张图片，并赋值给 `maintainerWechatQr` 与 `maintainerAlipayQr`。
3. `src/features/status/SupportAuthorDialog.tsx` 会自动在顶部展示「支持本分支维护者」卡片，并在下方保留「原作者支持与开源致谢（Mash / ZaiZheTingDun）」分区及上游开源仓库链接，避免误导用户以为上游作者或你的收款码互相冒用。

## 3. 脱离官方域名与更新源

公开发布独立分支前，**不要直接指向官方 `mash.xiaotongx.com` 托管的资源与更新接口**：

- **应用自动更新**：当前已通过 `createUpdaterArtifacts: false` 与 `endpoints: []` 禁用官方更新源（由单测 `fork_build_never_points_updater_at_official_release_feed` 守卫）。如需开启你自己的自动更新，请生成自己的 Tauri updater 公私钥，将 `pubkey` 与 `endpoints` 改为你自己的 GitHub Releases / CDN 地址。
- **CV Runtime 与资源包清单**：使用 `git grep "mash.xiaotongx.com"` 检查全部引用，在独立托管（如 GitHub Releases / Cloudflare R2）发布你自己的 `runtime-manifest.json`、`assets-manifest.json` 与资源压缩包后再切换地址。

## 4. 开源合规与安全检查

- 保留仓库根目录 `LICENSE`（MIT 原作者版权声明）与所有第三方许可声明（Apache-2.0、OFL 字体等）。
- 在 README / 发布说明与视频简介中明确标注「基于开源项目 Mash（ZaiZheTingDun）二次开发」并附上游仓库链接，不声称是官方原版。
- 发布包与源码仓库中**绝不包含**任何个人账号信息、UID、抓包原始响应、本地 `dev-local` 个人脚本或私钥。
- 面向公开发布（抖音 / 群分发）前，macOS 建议完成 Apple Developer 签名与 Notarization（否则下载用户会遇 Gatekeeper 拦截），Windows 建议使用 NSIS 安装包并附 SHA-256 校验值。

## 5. 方案 A：零成本公开分发策略（GitHub Releases / Pages，\$0）

已选定先按 **方案 A（零成本）** 跑通对外分发闭环，待后续体量增长再视需引入付费签名证书与国内加速域名：

- **安装包与运行时托管（\$0）**：通过 GitHub Actions（[davinci-release.yml](../.github/workflows/davinci-release.yml) 与 `cv-runtime-release.yml`）构建 macOS / Windows 签名安装包与更新清单，直接发布至公开仓库的 GitHub Releases，并在发布页附 SHA-256 校验表。
  - **触发方式（吃热缓存）**：先同步并推送 `main`，再执行 `gh workflow run davinci-release.yml --ref main -f tag=vX.Y.Z`，让每次发版在 `refs/heads/main` 上复用并刷新 Rust / pnpm / Poetry 缓存；发版成功后由 `publish` 阶段原子创建对应版本 Tag 与 Release。
  - **发版节奏**：P0 阻断问题（崩溃、无法连接、零误耗风险等）立刻热修发版；常规优化与中小修复按天合并发版，减少 CI 排队与用户频繁弹窗升级疲劳。
- **离线数据包自动更新（\$0）**：`.github/workflows/data-pack.yml` 每日 06:00（UTC+8）自动聚合 Atlas Academy CN + Chaldea `domusAurea.json` + 人工审核别名，校验通过后滚动覆盖发布至 `data-pack-cn-latest` Release（含 `cn-v1.json.gz` 与 `manifest.json`）。客户端默认内置兜底包，联网刷新可通过环境变量 `MASH_DATA_PACK_MANIFEST_URL` 指向你的 `https://github.com/<owner>/<repo>/releases/download/data-pack-cn-latest/manifest.json`。
- **Windows 无签名安装提示（SmartScreen）**：未购买 EV 代码签名证书前，Windows 首次运行 NSIS 安装包会提示「Windows 已保护你的电脑」，请在发布说明与抖音置顶评论附指引：「核对 SHA-256 一致后，点击『更多信息』→『仍要运行』」。
- **macOS 本地自签打开提示（Gatekeeper）**：未购 Apple Developer 账号前，macOS 下载解压后若提示无法验证开发者，可指引用户右键打开或在终端执行 `xattr -dr com.apple.quarantine Mash.app`。
- **抖音简介 / 发布页免责模板**：
  > 本工具基于 MIT 开源项目 Mash（ZaiZheTingDun）二次开发，非官方客户端，完全免费开源；内置零误耗保护（默认不消耗苹果/圣晶石/令咒）。自动化辅助工具可能违反游戏用户协议并存在账号风险，请自行评估承担。
