# 从者强化

独立的从者强化任务目前仅支持日服。实现位于 [enhancement_runner.rs](../../src-tauri/src/enhancement_runner.rs) 及其同名目录，启动命令位于 [automation/enhancement.rs](../../src-tauri/src/commands/automation/enhancement.rs)。国服满仓强化的选人和种火补刷流程见下文。生命周期和错误处理见[公共约定](README.md)。

同名目录中的 `recognition.rs` 承载读数规则，`runtime.rs` 保留执行循环，`runtime/device.rs` 和 `runtime/screens.rs` 分别负责设备适配及页面处理；只调整代码位置，不改变本节流程。

## 画面流程

```mermaid
stateDiagram-v2
    Main --> Enhancement: 展开菜单，进入强化
    Enhancement --> ServantEnhancement: 选择从者强化
    ServantEnhancement --> ServantSelect: 选择目标
    ServantSelect --> ServantEnhancement: 头像匹配成功
    ServantEnhancement --> MaterialSelect: 未满级，选择素材
    MaterialSelect --> MaterialSelect: 确认 EXP 筛选和显示密度
    MaterialSelect --> ServantEnhancement: 选好素材
    ServantEnhancement --> ConfirmDialog: 强化
    ConfirmDialog --> ServantEnhancement: 强化完成
    ServantEnhancement --> Ascension: 满级且可再临
    Ascension --> AscensionServantSelect: 选择目标
    AscensionServantSelect --> Ascension: 已选择
    Ascension --> AscensionConfirm: 确认再临
    AscensionConfirm --> AscensionResult: 再临完成
    AscensionResult --> Ascension: 关闭结果
    Ascension --> ServantEnhancement: 返回强化
    ProfileUpdateDialog --> ServantEnhancement: 关闭资料更新
```

选择页是所属 screen 的 variant；确认框和结果页部分依赖 OCR。

## 识别与模板

先匹配 screen anchor，再识别 variant，最后通过 element 判断菜单、筛选框和可执行状态。配置见 [JP cv.json](../../src-tauri/resources/servers/jp/cv.json)，默认 screen 阈值为 `0.85`，variant / element 阈值为 `0.80`。

| Screen | Anchor |
| --- | --- |
| `Main` | `button_notification` |
| `Enhancement` | `text_enhancement` |
| `ServantEnhancement` | `text_enhancement_servant` |
| `Ascension` | `screen_enhancement_ascension` |

| 视图 / 状态 | 模板或元素 |
| --- | --- |
| 主菜单展开 / 收起 | `button_enhancement` / `button_menu` |
| 从者强化主视图 | `text_enhancement_result` |
| 从者选择 | `text_enhancement_servant_select` |
| 素材选择 | `text_enhancement_material` |
| 素材筛选框 | `dialog_filter_setting` |
| 再临主视图 / 从者选择 | `text_ascension_main_variant` / `text_enhancement_ascension_servant_select` |
| 再临不可执行 | `enhancement_ascension_not_ready` |
| 最大列表密度 | `button_scale_level_3` |

国服主页的「前往从者强化」从终端菜单或强化菜单起步。每次点击前匹配当前截图中的入口文字或图标，到达从者强化主页或从者选择页即结束。界面未切换时不给同一按钮重复发点击，超时后可回到终端重试。入口实现见 [cn_enhancement_entry.rs](../../src-tauri/src/commands/automation/cn_enhancement_entry.rs)。国服礼装强化使用独立的 `CraftEssenceEnhancement` 配置。

## 执行条件

- 从者列表先确认最大显示密度；未命中时最多切换 3 次，再通过头像匹配目标。
- 素材页用 OCR 确认仅筛选 EXP 素材，确认显示密度后选择 20 个素材。`text_filter_setting_type` 只证明筛选标签存在，不能证明 EXP 选项已启用。
- 等级达到上限后，仅检查再临入口；再临处于 `NotReady` 时停止，报告素材不足或状态不可执行。
- 对话框 OCR 限定在中部文字区；等级和素材计数分别读取对应的小区域。

## OCR 与兼容路径

等级、已选素材数量、二次确认、资料更新和再临结果仍依赖 OCR 或既有坐标恢复。结果返回时优先使用 `button_enhancement_ascension_to_servant`。

替换这些路径需要可唯一识别确认框、资料更新、再临结果、素材数量和 EXP 三态筛选的模板；不要用单个标签命中代替完整状态校验。现有兼容路径见 [Fallback 注册表](../fallbacks.md)。

生命周期与流程测试位于 [enhancement_runner/tests.rs](../../src-tauri/src/enhancement_runner/tests.rs)，识别回归位于 [sidecar tests](../../sidecar/cv-code/tests/)。

## 国服满仓强化的目标记录

在「自动续刷」开启「从者背包满时自动强化」后，可手动记录，也可「从我的从者里选」。两个入口共用 [目标读数与记录](../../src-tauri/src/commands/automation/cn_ember_target.rs)，产出相同的 `EmberTarget`。选人只改变界面选择，不点击「强化」或「决定」。

1. `list_cn_enhancement_choices` 读取当前账号的国服迦勒底快照。按目录把 `svtId` 映射为图鉴编号，保留背包中未到 120 级的从者，每张卡按 `instanceId` 单独列出。无国服快照时返回空列表和导入提示。
2. `pick_cn_ember_target` 按所选卡重新读取快照。仓库外的同一从者只有一张时，以游戏数值为准。多张时按等级、攻击、生命区分，计数包含 120 级卡。所选卡缺少必要数值或与另一张三项都相同时，提示手动记录。
3. [选人流程](../../src-tauri/src/commands/automation/cn_ember_picker.rs) 沿用「前往从者强化」的导航，全程占用同一设备，刷本中不可用。先在强化主页检查素材栏，已有素材就停止并保留。打开从者选择页，列表淡入时按钮读不清，最多重读 5 次再切到大卡，切不过去就停下提示。沿用梦火的翻页、回弹等待和两帧定位检查，按国服三种卡片尺寸匹配头像，跳过梦火专用的牵绊条件。取样区避开本页下方的两排星星，与梦火页不同。
4. 只有一张的从者在翻页途中看到就选。多张同名时先回到顶端，再向下按行试选，重叠区域的同一张卡只计一次。数值不符就回列表，从标着「卸除」的那张往后接着找；读不到该标记时才从顶端按已试张数重新定位。游戏开着「自动配置」时，选中或强化完从者会自动填入素材。软件自己选人、恢复目标和读回强化结果后先点「清除」，用户手动记录时只提示，不动已有素材。刚选中时立绘和素材栏还在加载，连续两次读数一致才采用。数值符合要求后，通过空素材位进入素材列表读姓名，返回从者列表，在大卡下截取「卸除」标记对应的卡片，手动记录也一样。姓名带职阶后缀时会读成两段，按同一行从左到右拼接。按国服名称和别名核对图鉴编号。未找到相符对象时提示手动记录。
5. 核对成功后沿用原队列的等级上限、同设备、去重和最多 5 名检查。取消核对或核对失败不入队。实际满仓强化仍由原流程恢复目标并独立复核。找回时先按当前卡片大小查找，没找到再换另外两种大小，旧版在小卡下的记录仍可用。大卡每次滑动 0.23 屏，其余大小 0.14 屏，保证相邻的两张相同卡会同时出现在画面里并被拒绝。

## 国服种火补刷后强化

实现入口保持 `cn_ember_workflow.rs`，内部按职责分为 `cn_ember_workflow/engine.rs`（多批强化、补刷和预算）、`runtime.rs`（设备与战斗回调）、`bond.rs`（梦火续接）；原模型、命令、事件、工单路径和以下状态转换均不变。单批操作和目标身份仍分别归 `cn_ember_batch`、`cn_ember_target`。

国服主页「种火规划」捕获已选择的强化对象，保留设备、卡面、等级与剩余经验。用户选择种火本、每轮补刷场数及可选的全流程累计素材／QP 预算后，`start_cn_ember_workflow` 进入 `preparing → farming`。普通战斗运行器达到指定场数并释放设备后，状态继续进入 `returning → preparingBatch`，重选原对象并生成游戏预览。取消、错误结束或少于要求场数会停止后续强化。

预览在剩余累计预算内时继续 `applying → readingResult → preparingBatch`。每批最多 20 张；强化结果已确认后将累计张数、QP 和批数写入账号目录的 `ember-workflow.json`，关闭结果页并回读实际等级和距升级经验，更新包含等级、生命与攻击力的对象指纹。回读已达到目标或当前等级上限时进入 `completed`；大成功／极大成功提前达到目标也不再准备下一批。未达目标时继续下一批，预算不会随批次或补刷轮次重置。

缺省预算或下一批超出剩余累计预算时进入 `awaitingApproval`，明确确认只授权当前这一批。只有库存读取明确返回没有四、五星种火，且本轮确实已投喂过、累计预算仍可继续时，按原关卡、每轮场数、自然 AP 设置重新补刷。每次进入种火本后核对关卡 ID，并将本次入口的一次性路线令牌显式交给战斗运行器，不能借用其他入口遗留的路线。回关后继续同一对象；补刷未掉落可用种火或预算已用尽时进入 `awaitingResources`，不给空库存无限补刷。识别失败、QP 不足、AP 不足和用户停止都会结束当前自动执行并提示核对。

消费前先持久化 `applying`，结果已确认但等级未读回时保留 `readingResult`。提交或回读断线不会重放本批；应用重启将未完成阶段置为 `interrupted`。当前流程不执行再临或圣杯解放，达到当前上限即结束。

`stop_cn_ember_workflow` 取消绑定的战斗及后续强化，最终确认前再次读取取消信号。手工批准后的整个多批循环在退出时释放已停止流程的工作占用，包括下一批准备中取消；只处理同一工作流 ID，不会清除替换后的任务。`cn-ember-workflow` 发出状态更新，主页之外的底部进度栏也可停止、确认和查看结果。模拟设备回归覆盖两场 AP 与掉落记账、返回同对象、按预算消费、待确认、重复确认、对象不匹配、取消及提交后断线重启。

补刷遇到满绊时，精确匹配当前 battle run 的梦火票据后进入 `awaitingBond`，保留已完成总场数和原强化对象。梦火流程核对并处理后，仅续刷原计划的剩余场数；最后一场已经完成时直接返回强化。梦火票据同时记录种火工作流 ID，停止或替换任务后不能通过旧票据重启。组合模拟覆盖多批投喂后的第二轮补刷中满绊，再恢复剩余一场并继续原对象，断言场数不叠加、累计预算不重置且每批只提交一次。

资源模拟验收可在模拟器关闭时直接运行 `cargo test --locked --manifest-path src-tauri/Cargo.toml`、`poetry run pytest` 与 `pnpm build`，覆盖种火／章节／梦火／活动返关 Rust 测试、已保存的 CV 图像回放及前端交互测试（不连接设备或消耗实际游戏资源；个人本地辅助脚本位于未跟踪的 `dev-local/`）。

### 国服补刷后的目标恢复

补刷前记录选中从者的卡面、等级、上限、剩余经验、生命、攻击力和所属设备，并从当前所选标记截取完整卡片模板。临时选中条使用透明遮罩。恢复时先保留已有素材栏，再从者列表顶端向下扫描全部候选。可辨别的多个相同卡片候选会提示核对；同一候选在重叠画面内逐渐上移只计一次。扫描用卡面图像和滚动条位置确认进展，重复等级文字不会触发提前停止。确认唯一候选后再返回该卡，核对主卡面与全部数值后交给种火选择流程。

旧的目标记录缺生命或攻击力时需要重新记录当前对象，已有强化预览仍保留在游戏中。当前卡片布局沿用国服五列从者选择页。捕获与回选只改变界面选择，消费由独立的强化确认步骤处理。
