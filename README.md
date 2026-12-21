# 达·芬奇工房（DaVinci）

> **致谢与协议声明**：本项目基于 **[Mash](https://github.com/ZaiZheTingDun/mash-app)**（原作者 **ZaiZheTingDun**，MIT License）二次开发与再分发，完整保留原作者 MIT 版权声明；达·芬奇工房分支新增与整合分发采用 **[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE)**（详见 [LICENSE](LICENSE) 与 [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES)）。由衷感谢原作者构建的 Tauri + Rust + Python CV 架构与持续开源贡献！

基于 Tauri、Rust 和 React 的《Fate/Grand Order》自动化增强工具，通过 ADB 连接 Android 设备或模拟器，纯图像识别与模拟点击执行操作。重点面向国服玩家强化 **0 AP 自由关卡多章连清、主线物语 0 AP 剧情清理、复杂地图自动切层寻路与 Alas 式定时排程**。

[上游原仓库（Mash）](https://github.com/ZaiZheTingDun/mash-app) · [功能许愿池（Discussions）](https://github.com/leonzhou19940810/fgo-davinci-workshop/discussions) · [国内免登录反馈表](https://kcnxk6y360mv.feishu.cn/share/base/shrcn0OqfgssQ1hTeWyFskEAE1b) · [MIT+NO CLAUDE 许可证 (MITNC-1.0)](LICENSE)

## 核心增强功能（达·芬奇工房分支）

### 1. 0 AP 自由关卡 14 章 178 关一键首通连清
- **覆盖范围**：内置「第 2 部第 1 章（永久冻土帝国）～奏章Ⅳ（人类裁决法庭）」全部 **14 章 178 个自由关卡**（含 5.5 平安京、6.5 死想显现界域特劳姆与奏章Ⅰ～Ⅳ），支持一键全选或自由勾选章节，按序跨章自动推进。
- **复杂地图真机实测路由**：
  - **LB7 黄金树海纪行**：自动识别并点击右侧 9 层切层快捷栏，精准切入目标层级再寻路。
  - **5.5 平安京 / 6.5 特劳姆**：自动经由「主线物语」入口定位，解决大地图入口跳转差异。
  - **LB5 奥林波斯等立体地图**：支持多方向探索拖拽与地点名称 OCR 匹配。
- **进本前 0 AP 硬核对 + 双层零消耗防呆**：
  - 每一关进本前强制校验当前画面实际为 `0 AP`；多章队列遇确认非 0 AP 自动跳过并继续，连续 3 关非 0 AP 自动暂停防误跳。
  - 强制关闭苹果、茶壶与风暴罐，战败续关与 AP 恢复弹窗一律硬暂停，**双层禁止消耗圣晶石与令咒**。
- **终端已清章节自动跳过 + 首通台账防重复**：首次扫描终端时自动核对章节横幅「完成」标记与右上角橙色未通角标（OpenCV + OCR 双校验），已全清的章节直接整章跳过不浪费进图时间；同时维护本地首通台账（`first-clear-ledger.json`），结合迦勒底账本同步状态跳过已领取关卡，断点重开不返工。

### 2. 主线物语 0 AP 剧情自动推进
- 支持当前游戏画面任意 0 AP 剧情列表通用推进及白名单章节跨地点寻路（含大奥 0 AP 御铃行灯房与特殊 0 AP 限制编队自动切换通用宝具打法），自动跳剧情、处理福利从者加入流程。

### 3. 全自动排程与日常增强
- **Alas 式自动排程器**：自动监测 AP / 风暴罐余量、休眠回体与 0 AP 清理任务无缝衔接。
- **自动战斗与续刷**：保留 Mash 完整回合指令脚本、戴冠战/柱子战/活动周回续刷、助战精确筛选与换人逻辑。
- **国服资料与种火规划**：集成国服关卡掉落资料、迦勒底账本同步、从者等级/种火库存识别与一键选卡强化。

## 安装与使用

支持 macOS Apple Silicon 与 Windows x64（本地源码构建方式见下）。

1. 启动 Android 设备或模拟器（如 BlueStacks），开启 ADB 连接并启动 FGO。
2. 打开 **达·芬奇工房**，连接 ADB 设备，按提示安装 CV 运行时与素材资源。
3. 编好通用周回队伍，进入 **国服关卡资料 → 0 AP 首通清理**，点击「一键勾选 第2部 第1章 → 奏章Ⅳ」即可开始多章 0 AP 连清。

## 本地开发

需要 Node.js 22、Rust stable、`package.json` 指定的 pnpm，以及当前平台的 Tauri 构建依赖。环境配置与测试方式见 [贡献指南](CONTRIBUTING.md)。

```bash
pnpm install --frozen-lockfile
pnpm tauri dev
```

仅预览前端可运行 `pnpm dev`；设备连接与自动化需要 Tauri 后端及已安装的 CV 运行时。

## 项目结构

```text
src/                  React 界面与 0 AP 章节清理/排程交互
src-tauri/            Rust 后端、状态机自动化引擎、0 AP 防呆与台账
sidecar/cv-code/      随 App 打包的 Python 图像识别与视频流处理
sidecar/cv-runtime/   原生依赖、OCR 模型与独立 runtime 构建
scripts/              构建、发布与不变量守卫脚本
docs/                 开发与设计文档
```

Rust 管理应用状态与自动化决策，React 负责展示和交互；Python 子进程通过 scrcpy / PyAV 获取画面，使用 OpenCV 和 OCR 完成识别。详见 [模块结构](docs/module-structure.md)。

## 意见反馈与交流

- **功能许愿池 / 公开讨论**：前往 [GitHub Discussions](https://github.com/leonzhou19940810/fgo-davinci-workshop/discussions) 提出新想法或给高票需求点 👍。
- **Bug 反馈**：前往 [GitHub Issues](https://github.com/leonzhou19940810/fgo-davinci-workshop/issues/new/choose)（遇到识别异常建议附带软件底部状态栏导出的「脱敏诊断包」）。
- **国内免登录 10 秒反馈表**：[点击填写飞书收集表](https://kcnxk6y360mv.feishu.cn/share/base/shrcn0OqfgssQ1hTeWyFskEAE1b)（无需注册 GitHub / 飞书账号，支持匿名提交建议、Bug 与脱敏诊断包）。
- **重要提醒**：请勿将达·芬奇工房新增功能（如 0 AP 自由关连清）的问题提交给上游原项目 Mash。

## 开源致谢与支持

- **上游项目**：[ZaiZheTingDun/mash-app](https://github.com/ZaiZheTingDun/mash-app)（MIT License）
- **分支维护**：Leon（达·芬奇工房 / DaVinci）
- 应用左下角「支持作者」弹窗内同时提供本分支维护者赞赏入口与原作者 **ZaiZheTingDun** 的开源致谢、上游仓库链接及可展开的原版赞赏码。

## 许可证与免责声明

达·芬奇工房（DaVinci Workshop）的原创改动、新增功能、文档与整体分发采用 **[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE)**（除 Anthropic 及其 Claude 相关主体/爬虫/训练管线外，其余所有个人与组织享有完整 MIT 权限）；上游 Mash 原有部分完整保留 `Copyright (c) 2026 ZaiZheTingDun` 的原 MIT License 声明。第三方软件、模型和游戏资源的授权见 [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES)。

达·芬奇工房与 Mash 均为非官方开源项目，与 FGO 的开发商、发行商及相关权利方无关联。使用前请了解游戏服务条款及自动化可能带来的账号风险。
