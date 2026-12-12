# 国服章节导航

实现入口仍为 `cn_chapter.rs`，纯读数与地图几何、寻路决策、实际设备导航分别位于同名目录的 `readings.rs`、`routing.rs`、`runtime.rs`。首通清理的工单入口保留在 `cn_chapter_clear.rs`，队列推进与设备回调分别位于其 `workflow.rs`、`runtime.rs`。模型、命令、进度核对和取消协议保持不变；测试移至各自 `tests.rs` 并保留原测试标识。

入口为国服关卡资料的「在蓝叠定位关卡」。关卡 ID 从目录解析为章节长标题、地图地点及关卡全名；普通定位在关卡列表结束。成功读取实际 AP（包括 0 AP）后可单独点击「进入该关卡助战」，调用 `enter_cn_chapter_quest` 再核对画面 AP，点选关卡一次并等待助战列表；成功后记录恢复路线。不开始战斗，失败后清除本次报价并允许重新定位。梦火工作流使用同一内部入口返回原关卡。

```mermaid
stateDiagram-v2
    QuestList --> ChapterMap: 关闭当前地点
    ChapterMap --> ChapterSelect: 返回其他章节
    ChapterSelect --> Terminal: 返回终端
    Terminal --> Terminal: 搜索上下方章节条目
    Terminal --> ChapterSelect: 点选目标章节横幅
    ChapterSelect --> TargetMap: 点选目标章节横幅
    Terminal --> TargetMap: 章节直接进入地图
    TargetMap --> TargetMap: 已识别地名和目录坐标引导拖图
    TargetMap --> TargetList: 唯一地名匹配后点入地点
    TargetList --> Located: 关卡全名与实际 AP 回读
    Located --> SupportSelect: 恢复工作流核对原 AP 后点选一次
```

每步持有设备操作独占并响应取消。章节入口使用游戏菜单锚点、当前页标题、完整中文章节尾名与可见区域共同核对。进入目标之前从已识别章节地图退回，终端列表会向两个方向搜索；重复列表或无变化转场采用有界退出。已验证的中间页为奏章的 Ordeal Call 世界地图。

地图坐标仅用于拖动方向，点入地点仍要求画面中唯一地名匹配。地点列表再核对地名与关卡全名。地图标签不足时允许一次短距离延续，随后仍缺识别点则提示移动地图。目录含重名地点、章节未开放或特殊入口时，可手动进入对应地图后重试。

实机 OCR 回放覆盖终端奏章Ⅳ横幅、Ordeal Call 中间页和目标章节标题。测试数据位于 `src-tauri/tests/fixtures/chapter-navigation/ocr.json`。实际跨章节操作由主会话联调后记录，截图回放通过不表示全部章节入口均已实测。

旧章节通过终端的「主线记录 1」或「主线记录 1.5」进入分组列表。分组列表的顶右标题和顶左「关闭」共同区分终端；目标章节按目录标题定位。旧章地图的「管理室」可返回章节菜单。回放覆盖第三特异点的上述路径，OCR 测试数据位于 `old-ocr.json`。

2026-12-03 原生联调已完成终端「主线记录 1」→第三特异点→海盗船→私掠船团的定位，回读 12 AP。接着从该地点列表退回终端，上下滚动找到奏章 IV，经 Ordeal Call 中间页进入目标地图并定位暴食区「禁果之园」，回读 21 AP；均只到地点关卡列表。开发日志中的 `[chapter route]` 记录目标章节、识别到的页标题/横幅及所采取动作，用于复查漏识别和转场。

## 主线物语 0 AP 剧情推进（当前列表模式）

`cn_chapter_clear` 新增 `ChapterClearMode::StoryList`（纯状态机与循环位于 `cn_chapter_clear/story_phase.rs`，CV 识别位于 `sidecar/cv-code/mash_cv/cn_story_quest.py`）。用户手动打开任意主线物语的章节列表、地点列表或迷宫房间后启动，每阶段流程如下：

```mermaid
stateDiagram-v2
    Scanning --> Entering: 读到非自由关 / 画面 0 AP（含大奥 0 AP 行灯房）
    Scanning --> Paused: 非 0 AP / AP 未知 / 自由关 / 战败续关 / AP 恢复 / 无列表
    Entering --> StorySkip: 出现开始确认框、多页教学或剧情画面
    StorySkip --> Battle: 进入助战、特殊编成确认或战斗页
    Battle --> StorySkip: 战后进入剧情、福利从者展示或结算通知
    StorySkip --> Verifying: 回到关卡列表
    Verifying --> Scanning: 进度前进或关卡完成
    Verifying --> Paused: 进度未变化
    Entering --> Paused: 战败续关 / AP 恢复 / 未识别画面超时
    StorySkip --> Paused: 战败续关 / AP 恢复 / 未识别画面超时
```

- **安全闸**：每次点入关卡前重新回读画面 AP，仅允许 `AP == 0`（大奥行灯房须正向确认 `大奥` 章节标记 + 紧框 `失败时无消耗` + `1` 且任意置信度下不含 AP/KP/风暴罐/自由关字样）；单场战斗强制关闭苹果、茶壶与风暴罐，且硬跳过任何令咒指令；导航、扫描、剧情阶段与战斗动画跳过前均优先守卫战败/续关与 `APRecovery`（含果实回复弹窗），命中即零输入暂停。
- **特殊编成与自动降级边界**：仅当 `TeamConfirm` 画面具备正向特殊编成证据（`战斗开始` 按钮、`自动编成` 刚完成、顶部 `仅限先发/出击成员固定/固定编成` 或后排 `限定/只有助战/无法出击`）时，才跳过预设队核验并切换 `story_support_only` 通用宝具优先打法；普通无限制剧情关仍严格执行编队与御主礼装核验，且不绕过正常助战刷新。
- **战中恢复边界**：由于通用战斗画面（`Battle` / `Attack`）无关卡 ID 凭据，为杜绝“停止后手动换进其他自由关/戴冠战，点击继续时误接管并误记进度”，启动或恢复入口若检测到战斗画面（`StoryStartupCheck::InProgressBattle`），**绝不自动接管也不计数**，而是清空 `attempt_id` 并零点击安全暂停，提示先回到关卡列表后再继续；恢复入口复用与首次进入相同的 `classify_cn_story_modal` 分类器，区分安全「攻略提示」与真实战败/AP 恢复弹窗。
- **模糊匹配与同名相邻关边界**：`match_story_row` 显式区分 `Unique` / `Absent` / `Ambiguous`，存在多个同名或近似标题候选时直接暂停，绝不按消失写完成；对同名不同费用的相邻关（如大奥 94071981 与 94071982 同名「冰冷的走廊」），不覆写已完成条目并在新关费用非 0 AP 时立即零点击暂停。
- **自由关隔离**：通过 `infinity.png` 与 `Free` / `自由关卡` 标记自动跳过自由关，避免误点。
- **SE.RA.PH 入口修正**：`readings.rs::archive_for` 按长名排除「深海电脑乐土 SE.RA.PH」，不再将其 `war="亚种特异点"` 误导向「主线记录 1.5」。

## 主线物语 B 层全自动章节推进与统一离线数据包

- **统一离线数据包（`quest_guide/pack.rs`）**：由 `scripts/data-pack/build-cn-pack.mjs` 离线合并 Atlas Academy CN（`nice_war` / `nice_item` / `basic_svt` + CN 阶段接口）+ 同 ID JP 阶段敌方数据（与 Chaldea 同源）+ Chaldea `domusAurea.json` + `cn-aliases.json`，产出 Guide v5 `cn-v1.json.gz` 与 SHA-256 `manifest.json` 并内置于 `src-tauri/resources/data-pack/`（预打包 6 部常驻主线物语、开放中高难/戴冠本及主线高难/Boss 关的完整阶段情报）。客户端冷启动直接离线验签解码，校验失败时自动回退内置包，手动刷新目录时自动保留已内置的 `battleIntel` 与章节别名；其余任意关卡在「国服关卡资料」支持通过 `get_cn_quest_battle_intel` 按需拉取并内存缓存。
- **B 层全自动章节推进（`ChapterClearMode::StoryChapter`）**：仅对无多层/迷宫机关的常驻主线物语开放——`8354`（圣诞节2018，`GateList`）与 `9135`（通古斯卡）、`9189`（迪拜，`SingleMap`）；`9088`（SE.RA.PH）、`9145`（虚数大海战）、`9136`（大奥）保持 `ListOnly` 仅推当前列表模式。

## 第 2 部 第 1 章 → 奏章Ⅳ（14 章 / 178 自由关）全量导航与多章连清队列

- **14 章身份互斥与终端回退（`cn_chapter/readings.rs` + `routing.rs`）**：
  - `canonical()` 统一将全角罗马数字 `Ⅰ..Ⅷ` 归一为 `I..VIII`，所有表头与横幅子串校验统一走整词边界 `contains_whole_token`（杜绝 `奏章I` 误命中 `奏章II/III/IV`）。
  - `distinctive_war_key()` 显式排除占位符 `"-"`（平安京 `307` / Traum `310`）与重名 `Lostbelt No.5`（亚特兰蒂斯 `305` / 奥林波斯 `306`），并对 `305/306` 强制副标题互斥，同时恢复 `other_chapter` 准确判定与亮背景地名兜底。
  - 实机核验确认：第 2 部第 1–7 章与奏章Ⅰ–Ⅳ 直接位于国服终端，第 5.5 章平安京与第 6.5 章 Traum 位于「主线物语」；`archive_for` 直接路由平安京/Traum 进「主线物语」（终端可见时仍优先直点）；终端滚动上限放宽至 24 屏。
  - **终端过渡帧容错与横幅正文点选（`cn_chapter/routing.rs` + `readings.rs`）**：从章节地图返回终端时，FGO 会先渲染右下角「菜单」再延迟 0.3–0.6s 滑入左上角「通知」与右上角标题/横幅；`ChapterRoute` 对 `menu=true` 且 `header/buttons` 全空的过渡帧有界等待最多 7 帧（第 8 帧退出为 `NavError::Uncertain`），对已进入有效导航后的短暂非空未识别过渡帧最多等待 3 帧（冷启动在战斗等无关页面仍首帧立即失败），杜绝单帧过渡误报「请从国服终端或章节地图开始定位」；`is_cn_terminal` 统一按 `canonical(&text) == "通知"` 兼容活动期间顶右为「活动报酬 / 交换道具」及带箭头噪点的「通知」按钮；`banner_match` 优先点击横幅正文行（如「永久冻土帝国」）而非卡片上方的外置 ASCII 标头（如 `Lostbelt No.1`）。
  - **终端已清章节整章快跳（`cn_terminal_hud.py::find_cn_terminal_banner_badges` + `cn_chapter/readings.rs::evaluate_banner_clear_status`）**：
    - 仅在 `ChapterClearMode::Free` / `FreeQueue` 的**首次扫描**阶段（`!settle`）开启 `skip_cleared_banner`；正常刷本/梦火导航、战后进度核验（`settle=true`）与主线物语剧情推进一律保持关闭，绝不误跳。
    - `BANNER_AREA` 扩宽至 `[0.50, 0.13, 0.47, 0.82]` 完整覆盖右侧橙色未通角标列（`x ≈ 0.942`）；命中目标章节横幅时，额外调用 OpenCV `find_cn_terminal_banner_badges`（含核心列 `x ∈ [0.926, 0.960]` 异常橙色聚类 `suspect=true` 兜底；Rust 侧严格反序列化 `badges` 字段、缺失即回退进章核验）。
    - 仅当 **同时满足**（1）处于确认终端页、（2）横幅角标检测带完整位于无遮挡区 `[0.130, 0.840]`、（3）**本横幅正下方**（绝不借用上一张横幅的丝带）正向识别到 `-完成-` / `CLEAR`、（4）OpenCV 橙色角标（含 `suspect`）与 OCR 右侧数字均确认无未通角标时，才返回 `NavError::ChapterAlreadyCleared` 整章跳过该章未完成自由关；若仅因横幅紧贴顶栏或右下角「菜单」遮挡而未读全，最多执行 1 次有界重新居中滚动（`recentered_banner` 防死循环），仍无法证实则安全回退正常点入章节核验。
    - **台账边界**：终端整章快跳仅在当前流程标记 `Skipped (AlreadyClaimed)`（若有先前中断的已打场次则标 `Completed`），**绝不写入永久 `first-clear-ledger.json`**；永久台账仅在逐关进入列表正向核验 `reward_claimed == Some(true)` 时写入，保证未来版本新增自由关或极端误判都不会被永久屏蔽。
- **地图平移 `PanPlanner` 与地点列表双向滚动 `ListingScroll`**：
  - 按地图最大边长动态计算平移上限（12～26 步，覆盖奏章Ⅳ `2048×3440` 全纵深），首次平移后按同锚点实测位移自适应校准像素比例，并排除 `999999` 哨兵点与空白风景帧重复误判；首帧无可读唯一锚点（如 LB5 奥林波斯初始仅左下角被遮挡地标）自动执行最多 3 次有界探索拖动。
  - **LB7 9 层纵深地图直跳（实机核验）**：LB7（`纳维·米克特兰`）为右侧固定 9 枚层跳转按钮（`第九层`～`第一层`，`x = 0.94`）的 3D 纵深图；`PanPlanner` 过滤右侧栏 `x >= 0.85` 防止将同名的层按钮（如 `奇琴伊察`/`伊斯塔乌基`）误当成地图地点点击，并按实机层映射经 `PanAction::TapLayer` 一键直跳对应层（等待 2.6 秒镜头落稳）且支持遍历全 9 层兜底；其余非 LB7 不可信坐标图走完整 18 步蛇形扫图。
  - 目录含不同坐标的重名地点（`破神同盟基地`、`外围部`、`格拉纳托`）永不作为唯一锚点，且无论同屏出现 1 个还是多个同名标签、或已打开同名地点列表，均强制经由独立唯一邻近锚点消歧核验具体坐标（无唯一锚点则暂停，绝不误开并误判 `SpotLocked`）；左下角地点（`y > 0.72 && x < 0.40`）先自动向地图中央纠偏拖动最多 2 次。
  - 打开地点列表后通过 `ListingScroll` 向下+回顶双向有界滚动（最多 24 屏），支持奏章Ⅱ「学校」（4 自由关）等长列表；空 OCR 读数或未确认扫至两端仅耗尽预算时一律归为 `NavError::Uncertain` 安全暂停，仅在明确出现「没有相关任务」或可读内容双向扫尽两端仍未见目标时返回 `NavError::SpotLocked`；终端跨章寻路遵循同一原则。
- **多章连续 0 AP 首通队列（`ChapterClearMode::FreeQueue`）与本地已领台账（`first-clear-ledger.json`）**：
  - 全部所选章节按顺序展开至扁平 `quests` 列表，每关记录 `chapterId` / `chapterName` / `skipReason`，`refresh_counts` 派生按章分组进度 `chapters`，完全向后兼容既有单章 `chapter-clear-workflow.json`；每场点入关卡前统一复读核对 `0 AP` + 未领首通圣晶石 + 剩余阶段可读且 >0，关闭苹果、茶壶与风暴罐，且 `chapter_clear` 与 `story_clear` 均在战斗场景净化及令咒执行双层硬禁令咒；「停止清理」取消信号同步透传至在途探测与首通领奖收尾。
  - 按 `profile + 实测解析出的 ADB serial` 持久化确认已领的 `first-clear-ledger.json`（未解析出设备 serial 时不读写共享桶、直接现场核对；台账损坏时读取回退现场核对、写入传播错误并完整保留原文件）；`FreeQueue` 遇**确认**非 0 AP 自动跳过继续，遇到 `SpotLocked` / `ChapterNotFound` / 已领 / 0 AP 均清零连续非 0 AP 计数，**连续 3 关且跨 ≥2 地点确认非 0 AP**（含队列末尾 3 关）一律暂停整队（`paused_by_activity_end = true`）防活动结束误跳；「仅重试跳过关卡」通过 `retry_only_quest_ids` + `retry_resume_snapshot` 仅重跑跳过子集并无损保留其余待办及战后核验现场；调度器通过 `active_workflow_id` + 配置全量匹配 + `resume_cn_chapter_clear_workflow_auto` 仅自动恢复自身绑定的流程且绝不代为确认人工特殊关暂停，活动结束暂停按 `Deferred` 等到次日 04:00 重置不触发熔断。
- **寻路、自动跳过与起始节次**：复用 `cn_chapter` 切图与拖图（`locate_cn_story_chapter_quest`），支持清单指定 `startFromQuestId` 从中途启动；当目标节不在列表但同章**后续节次**可见时自动跳过，否则安全暂停提示；多阶段关卡若阶段后退回大地图则自动重新打开地点回读箭头，避免误判完成；全流程沿用 0 AP 校验与零资源消耗安全闸。
- **特殊/高难关卡真实情报标注与自选队伍**：依据真实阶段情报（Break 多血条、敌方职阶与各管血量、特攻特性、国服原文编队限制、固定助战/禁用令咒与御主技能标志、官方中文攻略提示）校准判定特殊/高难关（无情报时回退不可续关/推荐 Lv.90+/标题关键词），并在主线物语清单与关卡资料直接展示配队情报；全自动章节推进支持为单关预指定已保存普通队伍或设为「到本关暂停选队」（`__pause__`），当前列表模式支持勾选「遇特殊/高难关先暂停选队」，任意暂停状态下「重新核对并继续」均支持临时切换普通队伍（`override_project_id`）后继续推进，仍严格经过 `single_story_battle_config` 零资源消耗净化。
- **弹窗关闭与续关守卫一致性**：章节/剧情导航复用的 `story_info_modal_close_button` 仅放行单「关闭」按钮的信息弹窗，若按钮区同时存在「决定／确定／确认／开始／开启／购买／交换／是／否／取消／任务开始」则拒不自动关闭；`story_optional_feature_prompt_cancel_button` 明确排除「行动力回复」「道具自动使用设定」「自动使用设定」；`contains_explicit_revive_prompt` 将独立出现的「是否续关」「是否继续战斗」优先判为危险续关弹窗并零输入暂停。
- **统一流抓帧、弹窗全序仲裁与 Sidecar 自愈休眠（`cn_nav`）**：全部国服自动化模块统一通过 `cn_nav::CnSidecarGuard` 复用同账号热缓存 `SidecarClient` 并尽力启用可取消的 `scrcpy` 视频流，经 `save_stream_frame_png_checked` 零 base64 落盘无损 PNG（压缩级别 1、强校验解码线程存活并在点击/滑动后要求递增 `frameId`；断流或静止屏未产出新帧时自动退回 ADB 截屏，始终回传本次编码帧真实尺寸且点击统一走带抖动与边界钳位的 `tap_humanized`，单测硬禁绕过调用裸 `screenshot_png`）；章节寻路、战中/重启恢复（`inspect_startup_screen` / `scan_list`）与剧情阶段循环（`observe_story_frame`）统一走同一帧独立正文/标题/按钮区的 `probe_cn_modal` + 全序 `arbitrate_cn_modal`（危险 AP/续关 > 攻略提示/只读信息关闭 > 可选日历取消）；CV 管道异常或连续 2 次超时立即标脏，由账号托管状态 `SidecarRecoveryState` 在共用只读识别边界（`observe_with_recovery`）内按每 10 分钟最多 3 次预算有界自愈重试，绝不重放已发点击或交易回执；空闲归还缓存及调试断流/单次调试结束后的 Sidecar 在无活跃视频流 3 分钟后自动重排并休眠释放内存。
