# 模块结构

想知道“出了问题看哪里”“这个文件归谁”“改完跑哪些测试”，先看[模块地图](module-map.md)，或运行 `pnpm module 找不到助战`。本文只写各层的组织约定。

## 前端：`src/`

| 目录 / 文件 | 职责 |
| --- | --- |
| `main.tsx` | React 入口、主题和全局样式 |
| `App.tsx`、`features/app/` | App 组合页面路由；应用 hooks 分别管理项目写入、运行事件和工具订阅 |
| `features/` | 按业务组织界面：队伍、战斗、高级策略、调试、设置、强化等 |
| `components/common/` | 多个功能共用的 UI 组件和展示辅助函数 |
| `styles/` | 全局 CSS，按功能拆分；较大模块可用子目录和 `index.css` 聚合 |
| `types/` | 与 Rust serde DTO 对应的 TypeScript 类型 |
| `test/` | Vitest 配置和共享渲染辅助函数 |

功能测试放在相邻的 `__tests__/`，应用级测试放在 `src/__tests__/`。业务状态、校验和持久化由后端负责；前端只处理展示与临时交互状态。

### 前端大模块的修改入口

| 原入口 | 内部模块 |
| --- | --- |
| `App.tsx` | `features/app/` 分开项目写入与队伍派生、资料加载、运行事件、自动化订阅、工具状态和菜单事件；App 保留页面路由和组合 |
| `features/status/StatusBar.tsx` | `useStatusBar` 保留设备检测与状态，`StatusBarView` 组合展示，`OperationLogMessage` 和 `useOperationLogFaces` 负责日志内容及头像 |
| `features/debug/DebugPage.tsx` | `useDebugPage` 组合截图会话、模板探针、战斗／宝具、助战、强化识别 hooks；`DebugPageView` 与各 Controls／Results 组件显示同一份状态 |
| `features/debug/DebugCanvas.tsx` | 坐标、战斗、助战及强化覆盖层分别绘制；画布弹出窗口生命周期由 `useDebugCanvasPopout` 维护 |
| `features/advanced/AdvancedCommandEditor.tsx` | 动作摘要、策略控制、准备动作草稿分开；策略仍使用原高级指令结构 |
| `features/battle/BattlePage.tsx`、`BattleSceneBlock.tsx` | 运行草稿与场景摘要等独立；页面继续组合原普通／冠位编辑器，不改变保存模型 |
| `features/team/ContentGrid.tsx`、`ServantSelectDialog.tsx` | 编队状态／展示与从者筛选模型分开；选择、清空、排序及冠位约束沿用原实现 |
| `features/team/partyServants.ts` | 身份、阵容重放、成员重定位和时间线各自维护，原模块保留兼容导出 |
| `features/projects/ProjectSelector.tsx` | 目录查询和可排序队伍行独立；原入口保留弹层与选择流程 |
| `devMock.ts` | 模拟资料、项目和各命令域拆开；仅供原有开发预览使用，不连接真实设备 |

拆出的 hooks 使用原状态和 ref 实例，不能另建项目缓存或重复订阅。大型组件测试按行为领域拆分，各文件重新建立独立夹具；断言、参数化用例和测试总集合都要核对。`verify-workflows.zsh` 使用 `BattlePage*.test.tsx`，包含拆出的启动与路由测试。

## 后端：`src-tauri/src/`

| 目录 / 文件 | 职责 |
| --- | --- |
| `main.rs` / `lib.rs` | 程序入口、Tauri 插件、共享状态、菜单与命令注册 |
| `commands/` | 设备、资源、自动化、目录、调试、项目、运行时和设置命令 |
| `runner/` | 战斗状态机及技能、选卡、阵容、助战、冠位策略 |
| `enhancement_runner/` | 从者强化 |
| `craft_essence_enhancement_runner/` | 礼装强化策略与材料选择 |
| `friend_point_summon_runner.rs` | 独立的国服友情点 100 连批处理 |
| `commands/automation/cn_daily_friend_summon.rs` | [调度台 P50](state-machines/friend-point-summon-automation.md) 从国服终端进入召唤、逐池核实免费 10 连并返回终端，由 `scheduler/runtime.rs` 调用 |
| `screen/` | Python 子进程、JSON-line 协议、CV 类型和识别操作 |
| `models/` | 项目、队伍、高级战斗规则等共享数据结构 |
| `formation_share/` | 离线分享协议：短字段、版本／能力、身份转换、有界 Gzip 与标准 Base64 |
| `adb.rs` / `touch/` | ADB 通信和底层输入操作 |
| `platform/` | 操作系统适配 |
| `paths.rs` / `server.rs` | 路径与迁移、区服与分辨率校验 |
| `profiles/`、`storage.rs`、`operation_log.rs` | 账号窗口隔离、存档读写和操作日志 |
| `device_operation/` | 同一台设备只让一个任务使用 |
| `scheduler/`、`mcp/`、`webhook.rs` | 排程、对外接口和通知 |
| `packet_capture/`、`chaldea_account/` | 抓包和账号快照 |
| `recognition_diagnostics/` | 识别失败诊断的保存与导出 |
| `resources/` | 仍编入程序的少量目录数据；从者、礼装等资料来自安装的素材包 |

`src-tauri/resources/` 则是随应用打包的 CV 配置、模板、图片、运行时清单和 scrcpy server，详见[资源说明](../src-tauri/resources/README.md)。

## 图像识别：`sidecar/cv-code/`

Python 子进程负责 OpenCV / OCR 识别和 scrcpy 视频流处理，通过标准输入输出与 Rust 通信。业务代码、测试和训练工具位于 `cv-code/`；依赖锁文件、OCR 模型和原生构建器位于 `sidecar/cv-runtime/`。环境、测试和打包见 [mash-cv](../sidecar/cv-code/README.md)。

### 识别入口与领域算法

`mash_cv/cv.py` 保留 JSON-line 协议和视频流；模板、当前配置、区服和唯一的 OCR worker 在 `mash_cv/runtime.py`。识别模块只引用 `runtime`，不引用 `cv`。领域函数调用时获取当前服务，不能复制配置、缓存或创建另一个 OCR worker。旧包入口和命令签名保持兼容。

| 领域 | `mash_cv/` 中的模块 |
| --- | --- |
| 模板、坐标、屏幕 | `template_matching.py`、`recognition_geometry.py`、`screen_detection.py` |
| 战斗数字与卡片 | `battle_digits.py`、`battle_layout.py`、`level_digits.py`、`battle_cards.py`、`servant_faces.py`、`noble_phantasms.py` |
| 助战候选与身份 | `support_text.py`、`support_selection.py`、`support_rows.py`、`support_layout.py`、`support_anchors.py` |
| 助战技能、星图、礼装 | `support_skills.py`、`support_scores.py`、`support_ce.py` |
| 强化与关卡 | `item_grid.py`、`ce_enhancement.py`、`quest_rows.py`、`bond_reading.py` |

对应测试按 `test_cv_*` 领域拆开；请运行整个 pytest 套件。`mash_cv.run_tests.unit()` 只匹配 `test_cv*.py`，会漏掉大部分业务测试。共享测试清理仅应用到原先那组测试，协议入口另有子进程验证。

### 其他执行层大文件

下表路径相对于 `src-tauri/src/`。原文件仍提供稳定入口，子模块只承载实现，调用方无需跟随文件搬迁改协议。

| 原入口 | 子模块职责 |
| --- | --- |
| `commands/automation.rs` | `automation/battle.rs` 保留完整战斗启动事务；各自动化命令仍在原门面 |
| `commands/automation/cn_activity.rs` | `readings` 读取标题／费用，`routing` 决定下一步，`runtime` 执行导航和回执核对 |
| `commands/quest_guide.rs` | `source` 资料来源，`search` 筛选与估算，`chapters` 章节与首通依赖 |
| `packet_capture/response.rs` | `store` 会话状态，`scan` 响应筛选，`body` 缓存读取和解码 |
| `commands/adb.rs` | `selection` 设备选择，`preview` 预览，`reset` 重置及其生命周期 |
| `commands/catalog/metadata.rs` | `localization` 译名，`identity` 身份核对，`variants` 灵基候选 |
| `commands/settings.rs` | `recognition` 识别模型和校验，`persistence` 保存成功后发布内存状态 |
| `runner/interlude.rs` | `state` 流程状态，`navigation` 列表与地图，`settlement` 结算剧情，`device` 采样与输入 |
| `friend_point_summon_runner.rs` | `home` 首页身份，`workflow` 召唤流程，`device` 设备适配 |
| `enhancement_runner.rs` | `recognition` 读数规则；`runtime` 保留循环，邻接模块处理设备及具体页面 |
| `runner/actions.rs` | `actions/execution.rs` 承载整个技能执行顺序，不拆散确认和重试分支 |
| `runner/grand.rs` | `grand/selection.rs` 选卡，原职阶策略及规则模块继续复用 |
| `runner/results.rs` | `bond` 羁绊提示，`loot` 掉落处理；门面组合结算及续刷 |

大型 Rust 测试由原 `tests.rs` 按领域 `include!` 组成，保留原测试完整名称及私有模块上下文。内联测试外置后，同名模块仍成立。样本引用以新文件位置解析，必须确认仍指向原样本；跨语言读取源码的测试也要随搬迁复测。

### 样式与剩余内聚文件

`command/workspace.css`、`status-and-battle.css`、`advanced-command.css`、`battle-scene.css` 各自转到同名目录的 `index.css`，按原顺序引入连续的职责片段。后置覆盖和响应式规则不能为了归类而提前加载。

`screen/types.rs` 是 CV 协议类型，`runner/config.rs` 是运行配置与事件；`runner/engine.rs` 是统一执行循环，`attack/advanced_runtime.rs` 是同一个复杂选卡流程。这些文件仍集中保存。已经独立的选卡策略、资源生命周期、发布验收测试也不按行数硬切，后续出现新的职责边界再调整。

## 常用功能的修改入口

以下路径以仓库根目录为准。先找功能所属模块，再修改入口接线；避免把新规则继续塞进 `App.tsx`、`lib.rs` 或 `cv.py`。

| 要修改的功能 | 界面入口 | 后端／识别入口 |
| --- | --- | --- |
| 编队、冠位与助战筛选 | `src/features/team/` | `src-tauri/src/commands/projects/`、`models/`、`runner/support/` |
| 快捷战斗指令、回合与宝具 | `src/features/battle/`、`src/features/advanced/` | `src-tauri/src/runner/actions/`、`attack/`、`grand/` |
| 风暴罐使用、自动购买和预算 | `src/features/battle/StormPodPopover.tsx` | `commands/automation/cn_battle_maintenance.rs`、`cn_storm_pod_shop.rs` |
| 续刷进度、暂停后重试与停止 | `src/features/workflows/WorkflowDock.tsx` | `commands/automation/cn_battle_maintenance.rs`、`runner/maintenance.rs` |
| 满绊候补轮换 | `src/features/battle/BattleMaintenanceSettings.tsx` | `commands/automation/cn_bond_rotation.rs`、`cn_bond_rotation_game.rs` |
| 账号快照余量 | `src/features/battle/useAccountResourceCounts.ts`、`AccountResourceSnapshot.tsx` | `chaldea_account/resources.rs`、`commands/packet_capture/chaldea.rs` |
| 章节首通清理、地图和活动选关 | `src/features/quests/` 下 `ChapterClearPanel`、`QuestGuide`、`QuestMapDialog`、`ActivityQuestEntry` | `commands/automation/` 下 `cn_chapter`、`cn_chapter_clear`、`cn_activity`、`cn_activity_start` |
| 种火规划与连续强化 | 规划在 `src/features/quests/EmberPlanDialog.tsx`，审批在 `src/features/workflows/WorkflowDock.tsx` | `commands/automation/` 下 `ember_plan`、`cn_ember_workflow`、`cn_ember_batch`、`cn_ember_target` |
| 梦火与返回原关续刷 | `src/features/workflows/WorkflowDock.tsx` | `commands/automation/cn_bond_workflow.rs`、`cn_bond_game.rs` |
| 茶壶／风暴罐现场开关与持有量 | 以上道具设置只保存用户意图 | Python `mash_cv/teapot.py`、`storm_stock.py`；Rust `screen/operations.rs` |
| 工作流进度条、操作日志布局 | `src/App.tsx` 的 `app-status-dock`、`src/styles/status-and-battle.css` | 不负责修改任务状态；任务命令由对应工作流模块负责 |

表中省略前缀的 Rust 路径均位于 `src-tauri/src/`，Python 路径位于 `sidecar/cv-code/`。上表是功能入口索引，具体目录可继续使用子模块拆分。

## 自动续刷与补购的职责边界

| 模块 | 职责 |
| --- | --- |
| `commands/automation/cn_battle_maintenance.rs` | 稳定的命令与工单入口，保留持久模型、工单读写和对外接口 |
| `cn_battle_maintenance/purchase.rs` | 购买数量、预算、意图落盘及购买后核对的事务规则；通过 `ShopGame` 接口接受真实或模拟输入 |
| `cn_battle_maintenance/runtime.rs` | 原生商店适配、设备占用、取消监听、返回原关及恢复任务的运行协调 |
| `cn_battle_maintenance/tests.rs` | 预算、零库存补购、取消、未知结果、防重复提交与返关的离线测试 |
| `commands/automation/cn_storm_pod_shop.rs` | 商店设备适配：导航、截图、数量选择、确认、返回；稳定共享类型与对外接口 |
| `cn_storm_pod_shop/readings.rs` | OCR 片段、报价、确认框与到账核对的纯读取规则 |
| `cn_storm_pod_shop/tests.rs` | 实际读数样本和模拟商店规则回归 |
| `runner/maintenance.rs` | 战斗状态机与续刷流程的接入点，先核对现场库存再决定是否交给补购流程 |
| `screen/look.rs` | 判断游戏页面的公共做法：看几次、隔多久、最后报哪个原因。编队轮换、梦火、喂种火、圣杯和冠位礼装核对都用它 |
| `screen/operations.rs`、`screen/protocol.rs` | Rust 与 Python 之间的命令封装和结果类型校验 |
| `mash_cv/storm_stock.py` | 仅从当前帧读取风暴罐数量；不决定是否购买，不维护库存账本 |

子模块路径以所属主文件的目录为起点。购买事务仍保持“先保存意图 → 单次确认 → 读取结果核对”的次序，设备占用、取消监听和工单锁的生命周期不随文件拆分改变。Tauri 命令名、JSON 字段、默认值、工单路径和恢复机制保持兼容。行为细节见[战斗状态机](state-machines/battle-automation.md)。

### 两种库存数据不可混用

**界面余量**来自本地账号快照：`AccountStore → chaldea_account/resources.rs → get_account_resource_counts → useAccountResourceCounts → AP 卡片／风暴罐气泡`。这里展示上次同步的数据和时间；刷新只是重新读取快照，不能用它判断现场是否用尽或授权购买。

**任务库存**来自当前画面：`Runner → SidecarClient::read_storm_stock → read_storm_stock 协议 → storm_stock.py → Option<u32> → 库存决策／购买事务`。识别未知保持 `None`，不能以快照余额或零兜底。是否购买、允许数量和持久状态由 Rust 决定。

## 梦火、种火强化与首通清理

这些模块同样使用“原文件保留稳定入口，同名目录按职责拆分”的组织方式。以下 Rust 路径均相对于 `src-tauri/src/commands/automation/`。

| 功能 | 稳定入口 | 内部职责 |
| --- | --- | --- |
| 梦火工单 | `cn_bond_workflow.rs` | 保留模型、持久化、路线绑定及六个命令；`transaction.rs` 管理报价校验、提交和结果核对，`runtime.rs` 协调工单锁与原生执行 |
| 梦火游戏页面 | `cn_bond_game.rs` | 保留原生状态及设备辅助；`readings.rs` 读取数字、名称与确认／结果提示，`runtime.rs` 承载完整 `BondGame` 实现 |
| 种火连续强化 | `cn_ember_workflow.rs` | 保留模型、工单及四个命令；`engine.rs` 管理补刷、多批强化、预算累计与读回，`runtime.rs` 连接设备和战斗回调，`bond.rs` 衔接满绊暂停及梦火续接 |
| 主线推进和调度交接 | `scheduler.rs`、`scheduler/{model,engine,runtime}.rs` | Rust 维护 P25 默认配置、终端设备身份、派发和延后。P25 与 P40 各自绑定工作流 ID，在章节存档中交换挂起快照。见[主线推进与自然回体](state-machines/chapter-navigation.md#主线推进与自然回体storypush--p25) |
| 首通清理队列 | `cn_chapter_clear.rs` | 保存任务、挂起进度和取消绑定。`story_phase.rs` 负责费用策略和回体，`runtime/story_port.rs` 在提交前复核画面与取消信号。`workflow.rs` 负责逐关核对、单场运行与进度推进，`runtime.rs` 连接设备、奖励页和战斗结束回调 |
| 跨章节导航 | `cn_chapter.rs` | 保留观察结果类型、三个命令及原导航接口；`readings.rs` 负责标题／地点／费用和地图几何，`routing.rs` 决定下一步，`runtime.rs` 执行实际页面读取与导航 |

排程的文件在 `src-tauri/src/scheduler.rs` 和同名目录，不在上述前缀下。各目录的 `tests.rs` 保留原测试；种火另外保留 `simulation.rs`、`combined_simulation.rs` 的资源及跨流程模拟。`cn_bond_game.rs` 继续挂在梦火工作流的 `game` 模块路径下，移动实现不会改变外部调用路径。

种火单批执行、目标从者核对和经验规划分别由已有 `cn_ember_batch.rs`、`cn_ember_target.rs`、`ember_plan.rs` 负责。共用关卡资料仍归 `quest_guide.rs`，羁绊候补轮换仍归 `cn_bond_rotation` 系列，不混入上述流程内部。

### 修改时保持的边界

- 命令和持久化模型由原入口负责；移动函数不改变命令名称、JSON 字段、默认值、工单文件路径或事件名。
- 纯规则通过已有端口／设备接口接受模拟输入，不自行启动 ADB 或读取全局任务；实际页面操作放在 `runtime` 或原生适配模块。
- 梦火与强化仍先保存提交状态，再确认资源消费，再核对结果。首通仍先保存入场意图，战后回读真实进度，不能把动作发送成功当作奖励到账。
- 取消标记、工单锁、设备占用和每次异步返回后的身份核对保持原有作用范围；拆文件不改变执行顺序。
- 战斗向工单提的要求（补购、换人、满仓强化、重新进关、梦火、剧情苹果）只经过 `runner/maintenance.rs`。
- 跨流程桥接仍走原路径：梦火通过种火公开桥接函数恢复同一工作流，首通／补购通过原章节与活动导航接口返回；不直接依赖另一流程的内部子模块。

## 修改后的验证入口

- 界面修改：仓库根目录运行 `pnpm build`，包含检查、前端测试和构建；改变布局时补做浅深主题和桌面窗口验证。
- Rust 模块修改：运行 `cargo test --locked --offline --manifest-path src-tauri/Cargo.toml`。重构时保留已有测试，核对测试集合，避免迁移后测试未被加载。搬迁前检查其他语言测试是否读取这些 Rust 源文件；生产裁剪区域的图片回放必须跟随实际定义位置，不能因为 Python 实现未修改就跳过这类回归。
- Python 修改：在 `sidecar/cv-runtime/` 运行 `poetry run pytest`，同时覆盖 `../cv-code/tests` 与 `tests`；只指定前者会漏掉原生运行时测试。
- 连续强化、首通、梦火、活动和补购流程：直接运行 `cargo test --locked --manifest-path src-tauri/Cargo.toml`、`poetry run pytest` 与 `pnpm build` 覆盖全量离线模拟回归（个人本地辅助目录 `dev-local/` 不纳入 Git 跟踪）。
- 新增命令或 JSON 字段等跨层改动：三层测试都执行，同时核对类型和已保存配置的兼容性。
- 测试从内联模块改成独立文件时，运行 `node --test scripts/__tests__/platform-boundaries.test.mjs`，确保平台边界检查仍扫描 `mod tests;` 后面的生产代码。

## 边界检查

`pnpm check:source-guards` 里的 `scripts/check-boundaries.mjs` 会拦住：战斗绕过 `runner/maintenance.rs` 调用工单、别的模块直接写存档文件名、页面之间循环导入、命令不返回 `Result`、正式包缺少或放宽内容安全策略。`#[path]` 和通配符重新导出按文件记在 `scripts/boundaries.json`，只许减少；减少后加 `--lower` 收下新数字。

## 扩展约定

- React 功能代码放入 `features/<feature>/`；至少两个功能共用或明显可复用的组件再放入 `components/common/`。沿用全局 CSS。
- Tauri 命令放入 `commands/` 对应领域；自动化流程放入对应 runner，状态和页面路由变化同步更新[状态机文档](README.md#自动化与识别)。
- 大模块使用 `foo.rs` 保留入口、共享类型与 re-export，`foo/` 按职责拆分纯逻辑、设备 I/O 和测试。
- Rust 测试放在最近的同级 `tests.rs` 或本地 `#[cfg(test)]` 模块；跨模块测试放在所属领域的汇总测试模块。
- Rust 与 Python 的平台差异分别收敛到 `platform/` 和 `mash_cv/host/`；构建脚本按平台放入 `scripts/{macos,windows}/`，共享工具放入 `scripts/shared/`。
