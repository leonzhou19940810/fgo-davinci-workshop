# 模块地图

> 由 `pnpm module doc` 从 `scripts/modules.json` 生成，不要直接改这份文件。

整个仓库分成 16 个方框，每个代码文件正好归一个。方框之间重叠的部分是共用代码，改动时两边都要顾到。

```bash
pnpm module 找不到助战     # 出问题先看哪里
pnpm module runner/ap_recovery.rs   # 这个文件归谁
pnpm module 05             # 一个方框的说明
pnpm module test 05        # 只跑这个方框的测试
```

## 出了问题先看哪里

| 现象 | 方框 | 先看 | 线索 | 先跑 |
| --- | --- | --- | --- | --- |
| 好几个功能一起失效，或两个账号串了 | 01 应用与账号 | `src-tauri/src/profiles/runtime.rs` | profiles.json、窗口标题里的账号名 | `cargo test --manifest-path src-tauri/Cargo.toml two_cn_profiles_and_a_jp_profile` |
| 设置改了不保存 | 01 应用与账号 | `src-tauri/src/commands/settings/persistence.rs` | app_ui_settings.json、recognition_settings.json | `cargo test --manifest-path src-tauri/Cargo.toml generic_setting_update_keeps_memory_unchanged_when_persistence_fails` |
| 应用内检查更新失败 | 01 应用与账号 | `src-tauri/src/commands/settings/github_release.rs` | update_check_settings.json | `pnpm exec vitest run src/features/settings/__tests__/applicationUpdate.test.ts` |
| 编队拖不动，或保存失败 | 02 编队与项目 | `src/features/projects/projectSaveQueue.ts` | projects.json、页面上的保存失败提示 | `pnpm exec vitest run src/features/projects/__tests__/projectSaveQueue.test.ts` |
| 编队打不开，提示项目配置格式错误 | 02 编队与项目 | `src-tauri/src/commands/projects.rs` | projects.json，报错里写着第几行 | `cargo test --manifest-path src-tauri/Cargo.toml teams_copied_from_the_original_mash_are_readable` |
| 换位以后指令乱了 | 02 编队与项目 | `src-tauri/src/commands/projects/formation.rs` | projects.json 和两份战斗指令文件 | `cargo test --manifest-path src-tauri/Cargo.toml commands::projects::formation` |
| 分享码导入后少东西 | 02 编队与项目 | `src-tauri/src/formation_share/wire.rs` | 导入后的提示 | `cargo test --manifest-path src-tauri/Cargo.toml round_trip_preserves_owned_support` |
| 卡在加载，或进战斗慢就停 | 03 战斗流程 | `src-tauri/src/runner/engine/battle.rs` | 操作日志里的「等待进入战斗页面」 | `cargo test --manifest-path src-tauri/Cargo.toml battle_load_` |
| 游戏在下载资源时停了 | 03 战斗流程 | `src-tauri/src/runner/engine/download.rs` | 操作日志里的下载进度 | `cargo test --manifest-path src-tauri/Cargo.toml download` |
| 点开始没反应 | 03 战斗流程 | `src-tauri/src/commands/automation/startup.rs` | 「正在连接 ADB」「正在启动视频流」 | `cargo test --manifest-path src-tauri/Cargo.toml startup_results_dispatch` |
| AP 回复一直卡住 | 03 战斗流程 | `src-tauri/src/runner/ap_recovery.rs` | 来源为 APRecovery 的日志 | `cargo test --manifest-path src-tauri/Cargo.toml pending_ap_recovery_` |
| 御主升级后停下 | 03 战斗流程 | `src-tauri/src/runner/results/defeat_guard.rs` | 「检测到 AP 回复弹窗，已拦截」 | `cargo test --manifest-path src-tauri/Cargo.toml a_real_ap_prompt_over_a_level_up_page` |
| 技能点错人 | 04 技能与出卡 | `src-tauri/src/runner/party/resolution.rs` | 技能目标日志里的成员 | `cargo test --manifest-path src-tauri/Cargo.toml normal_current_party_ids_apply_executed_order_change` |
| 技能放了却说失败 | 04 技能与出卡 | `src-tauri/src/runner/actions/receipt.rs` | 「技能 N 执行失败」 | `cargo test --manifest-path src-tauri/Cargo.toml actions::receipt` |
| 宝具满了不放 | 04 技能与出卡 | `src-tauri/src/runner/attack/recognition.rs` | 日志里的「宝具就绪」 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_cv_noble_phantasms.py)` |
| 出卡顺序不对 | 04 技能与出卡 | `src-tauri/src/runner/attack/runtime.rs` | 日志里的「选择」和「补位」 | `cargo test --manifest-path src-tauri/Cargo.toml normal_priority_skips_missing_chain_card` |
| 找不到助战 | 05 助战与编队核对 | `src-tauri/src/runner/support/runtime.rs` | 日志里的「未找到从者」和候选 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_cv_support_selection.py)` |
| 明明有礼装却跳过 | 05 助战与编队核对 | `src-tauri/src/runner/support/craft_essence.rs` | 助战设置里的礼装和满破条件 | `cargo test --manifest-path src-tauri/Cargo.toml ordinary_support_ce_ids` |
| 助战一直往下滑 | 05 助战与编队核对 | `src-tauri/src/runner/support/navigation_runtime.rs` | 日志里的「滚动条」 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_support_scrollbar.py)` |
| 编队检查过不去 | 05 助战与编队核对 | `src-tauri/src/runner/team_verification.rs` | 来源为 TeamConfirm 的匹配分数 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_team_verification.py)` |
| 活动进错难度 | 06 关卡导航 | `src-tauri/src/commands/automation/cn_activity/readings.rs` | workflows/activity-entry.json、费用预览 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_cn_activity_costs.py)` |
| 找不到章节地图 | 06 关卡导航 | `src-tauri/src/commands/automation/cn_chapter/runtime.rs` | 开头为 [chapter route] 的日志 | `cargo test --manifest-path src-tauri/Cargo.toml recorded_oc3_terminal` |
| 自由关没读清体力，或没点进去 | 06 关卡导航 | `src-tauri/src/commands/automation/cn_chapter/free_card.rs` | 报错里的关卡名和体力 | `cargo test --manifest-path src-tauri/Cargo.toml free_card_title_merges_same_line` |
| 地图上找不到下一个剧情地点 | 06 关卡导航 | `src-tauri/src/commands/automation/cn_chapter/story_map.rs` | 报错里的地点名 | `cargo test --manifest-path src-tauri/Cargo.toml next_spot_search_scrolls` |
| 主线物语列表打不开 | 06 关卡导航 | `src-tauri/src/commands/automation/cn_chapter/interlude_list.rs` | 报错里的页面名 | `cargo test --manifest-path src-tauri/Cargo.toml interlude_page` |
| 打完回到地图后读不清 | 06 关卡导航 | `src-tauri/src/commands/automation/cn_chapter/map_view.rs` | 报错「地图画面或输入映射已变化」等 | `cargo test --manifest-path src-tauri/Cargo.toml map_reload` |
| 弹窗没关掉，或不敢关 | 06 关卡导航 | `src-tauri/src/commands/automation/cn_nav/modal_registry.rs` | 报错里写的弹窗文字 | `cargo test --manifest-path src-tauri/Cargo.toml modal_registry` |
| 推图换人后，编队没跟着变 | 07 主线推图 | `src-tauri/src/commands/automation/cn_chapter_clear/rotation.rs` | chapter-clear-workflow.json 里的 unfollowed | `cargo test --manifest-path src-tauri/Cargo.toml a_swap_written_to_the_saved_team` |
| 奏章被认成虚数海图 | 07 主线推图 | `src-tauri/src/commands/automation/cn_chapter/story_map.rs` | 提示「虚数海图未确认…」 | `cargo test --manifest-path src-tauri/Cargo.toml ordeal_call_one_is_not` |
| 自由关打完两场，最后一场自己停住 | 07 主线推图 | `src-tauri/src/commands/automation/cn_chapter_clear/workflow/queue.rs` | chapter-clear-workflow.json 里的 message 和 observedRemaining | `cargo test --manifest-path src-tauri/Cargo.toml last_battle` |
| 主线暂停后不能继续 | 07 主线推图 | `src-tauri/src/commands/automation/cn_chapter_clear.rs` | chapter-clear-workflow.json 里的 message | `cargo test --manifest-path src-tauri/Cargo.toml unread_ap_confirmation_is_bound` |
| 费用读不清，或读对了还停 | 07 主线推图 | `src-tauri/src/commands/automation/cn_chapter_clear/story_phase.rs` | 提示里「读到 X，上限 Y」 | `cargo test --manifest-path src-tauri/Cargo.toml a_price_in_passing_light_is_read_again` |
| 体力不够时没等或没吃苹果 | 07 主线推图 | `src-tauri/src/commands/automation/cn_chapter_clear/runtime/story_port.rs` | chapter-clear-workflow.json 里的 apPolicy | `cargo test --manifest-path src-tauri/Cargo.toml natural_ap_pauses_on_recovery` |
| 苹果点上了，不点决定 | 07 主线推图 | `sidecar/cv-code/mash_cv/cv.py` | 提示「确认弹窗画面在点击前发生变化」 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_stream.py)` |
| 自由关首通不吃苹果，或 0 AP 活动结束后全被跳过 | 07 主线推图 | `src-tauri/src/commands/automation/cn_chapter_clear/workflow/refill.rs` | chapter-clear-workflow.json 里的 allowNaturalAp 和 allowAppleRecovery | `cargo test --manifest-path src-tauri/Cargo.toml free_apples` |
| 满绊没停 | 08 满绊与续刷 | `src-tauri/src/runner/results/bond.rs` | 来源为 BattleResultBond 的日志 | `cargo test --manifest-path src-tauri/Cargo.toml a_full_bond_without_a_bound_quest` |
| 满绊没换候补 | 08 满绊与续刷 | `src-tauri/src/commands/automation/cn_bond_rotation.rs` | battle-maintenance.json 里的 rotationRecord | `cargo test --manifest-path src-tauri/Cargo.toml only_current_cap_triggers_rotation` |
| 换人太慢，或在列表里找不到人 | 08 满绊与续刷 | `src-tauri/src/commands/automation/cn_bond_rotation_game.rs` | battle-maintenance.json 里的 rotationRecord | `cargo test --manifest-path src-tauri/Cargo.toml a_full_walk_covers_the_list_once` |
| 编队没错却说不一致 | 08 满绊与续刷 | `src-tauri/src/commands/automation/cn_bond_rotation_game.rs` | 提示里写的是第几位 | `cargo test --manifest-path src-tauri/Cargo.toml a_different_party_is_reported_seat_by_seat` |
| 羁绊升级页认不出是谁 | 08 满绊与续刷 | `sidecar/cv-code/mash_cv/bond_reading.py` | 「未能核对满绊从者」 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_bond_servant_identity.py)` |
| 梦火用了却没继续 | 08 满绊与续刷 | `src-tauri/src/commands/automation/cn_bond_workflow/runtime.rs` | workflows/bond.json、last-quest.json | `cargo test --manifest-path src-tauri/Cargo.toml activity_identity_and_remaining_runs` |
| 风暴罐有库存还要买 | 08 满绊与续刷 | `src-tauri/src/commands/automation/cn_storm_pod_shop.rs` | 来源为 BattleMaintenance 的日志 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_storm_stock.py)` |
| 点从者强化没反应 | 09 从者强化 | `src-tauri/src/commands/automation/cn_servant_feed.rs` | workflows/servant-feed.json | `pnpm exec vitest run src/features/home/__tests__/ServantFeedDialog.test.tsx` |
| 种火喂一半停了 | 09 从者强化 | `src-tauri/src/commands/automation/cn_ember_batch.rs` | 停下时的提示 | `cargo test --manifest-path src-tauri/Cargo.toml a_stop_finishes_the_batch` |
| 圣杯没用上 | 09 从者强化 | `src-tauri/src/commands/automation/cn_grail.rs` | 停下时的提示 | `cargo test --manifest-path src-tauri/Cargo.toml grail` |
| 种火补刷完不强化 | 09 从者强化 | `src-tauri/src/commands/automation/cn_ember_workflow/runtime.rs` | ember-workflow.json 里的阶段 | `cargo test --manifest-path src-tauri/Cargo.toml multiple_batches_and_refills` |
| 种火规划算得不对 | 09 从者强化 | `src/features/quests/EmberPlanDialog.tsx` | 规划窗口里读到的库存和倍率 | `pnpm exec vitest run src/features/quests/__tests__/Planning.test.tsx` |
| 背包满了没自动强化 | 09 从者强化 | `src-tauri/src/runner/results/inventory_full.rs` | 「仓库容量不足」 | `cargo test --manifest-path src-tauri/Cargo.toml inventory_full` |
| 做丸子时提示无法识别当前页面 | 10 礼装与抽取 | `src-tauri/src/commands/automation/cn_enhancement_entry.rs` | 「正在前往概念礼装强化页」之后停在哪一页 | `cargo test --manifest-path src-tauri/Cargo.toml pellets_are_reached_from_the_terminal` |
| 礼装选错素材 | 10 礼装与抽取 | `src-tauri/src/craft_essence_enhancement_runner/material_selection.rs` | 礼装强化页的运行状态 | `cargo test --manifest-path src-tauri/Cargo.toml bomb_policy_uses_first_safe_candidate` |
| 每日友情召唤没执行 | 10 礼装与抽取 | `src-tauri/src/commands/automation/cn_daily_friend_summon.rs` | scheduler.json 里的执行结果 | `cargo test --manifest-path src-tauri/Cargo.toml low_resolution_at_entry_or_after_recovery` |
| 奖池点的位置不对 | 10 礼装与抽取 | `src-tauri/src/commands/automation/lottery_draw/position.rs` | lottery-draw-position.json | `cargo test --manifest-path src-tauri/Cargo.toml saved_position_is_reloaded` |
| 排程没跑 | 11 排程与通知 | `src-tauri/src/scheduler/runtime.rs` | scheduler.json 里的 logs | `cargo test --manifest-path src-tauri/Cargo.toml p25_migration_priority` |
| 任务栏显示不对 | 11 排程与通知 | `src-tauri/src/commands/automation/cn_active_workflows.rs` | 各任务自己的 json 文件 | `pnpm exec vitest run src/features/workflows/__tests__/WorkflowDock.test.tsx` |
| 通知没收到 | 11 排程与通知 | `src-tauri/src/webhook.rs` | scheduler.json 里的通知设置 | `cargo test --manifest-path src-tauri/Cargo.toml webhook` |
| 余量不对，或同步没更新 | 12 迦勒底同步 | `src-tauri/src/commands/packet_capture/chaldea.rs` | chaldea-account.json 里的时间 | `cargo test --manifest-path src-tauri/Cargo.toml standard_ids_keep_zero_distinct` |
| 星之年鉴的抽数或五星不对 | 12 迦勒底同步 | `src-tauri/src/chaldea_account/year_review.rs` | chaldea-account.json 里的 userGacha、userGachaPickupCollateral | `cargo test --manifest-path src-tauri/Cargo.toml a_copy_fused_into_an_old_servant_is_still_counted` |
| 手机授权或证书装不上 | 12 迦勒底同步 | `src-tauri/src/packet_capture/certificate.rs` | 抓包页的提示 | `cargo test --manifest-path src-tauri/Cargo.toml packet_capture::certificate` |
| 设备连着却说占用 | 13 设备与点击 | `src-tauri/src/device_operation.rs` | 状态栏里的设备，device-locks 文件夹 | `cargo test --manifest-path src-tauri/Cargo.toml a_hold_also_keeps_other_windows` |
| 点击没反应 | 13 设备与点击 | `src-tauri/src/touch/mod.rs` | 日志里的 [touch] backend selected | `cargo test --manifest-path src-tauri/Cargo.toml persisted_adb_choice_disables_scrcpy` |
| MuMu 连不上，或连错多开 | 13 设备与点击 | `src-tauri/src/platform/mumu.rs` | 状态栏里的设备编号 | `cargo test --manifest-path src-tauri/Cargo.toml platform::mumu` |
| 画面没放完就误停 | 14 看画面 | `src-tauri/src/screen/look.rs` | 停下时的提示，和当时的画面对照 | `cargo test --manifest-path src-tauri/Cargo.toml screen::look` |
| 黑屏，或识别一直超时 | 14 看画面 | `src-tauri/src/screen/client.rs` | sidecar response timeout | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_stream.py)` |
| 字读错 | 14 看画面 | `sidecar/cv-code/mash_cv/ocr_worker.py` | 「识别失败诊断」导出的截图 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_cv_ocr.py)` |
| 找不到某个按钮或页面 | 14 看画面 | `sidecar/cv-code/mash_cv/screen_detection.py` | 「识别失败诊断」里的分数 | `(cd sidecar/cv-runtime && poetry run pytest ../cv-code/tests/test_cv_screen_detection.py)` |
| 从者名字不对，或阶段改名认不出 | 15 资料与资源 | `src-tauri/src/commands/catalog/metadata/identity.rs` | sidecar/cv-code/mash_cv/assets/servant_identity_aliases.json | `cargo test --manifest-path src-tauri/Cargo.toml identity_tests` |
| 缺头像或礼装图 | 15 资料与资源 | `src-tauri/src/commands/catalog/portraits.rs` | 资源文件夹 assets | `cargo test --manifest-path src-tauri/Cargo.toml portraits` |
| 素材包装不上 | 15 资料与资源 | `src-tauri/src/commands/assets/import.rs` | assets-version.json | `cargo test --manifest-path src-tauri/Cargo.toml install_asset_zip_base_replace` |
| 识别组件装不上 | 15 资料与资源 | `src-tauri/src/commands/runtime/install.rs` | runtime/runtime-version.json | `cargo test --manifest-path src-tauri/Cargo.toml runtime_manifest_selects_platform_artifact` |
| 云端发布失败 | 16 打包与发布 | `scripts/shared/davinci-release.mjs` | GitHub 上 davinci-release 的日志 | `node --test scripts/__tests__/davinci-release.test.mjs` |
| 更新包签名或清单不对 | 16 打包与发布 | `scripts/shared/updater-manifest.mjs` | app-latest 里的 latest.json | `node --test scripts/__tests__/updater-manifest.test.mjs` |

## 共用的代码

| 共用什么 | 在哪里 | 归谁 | 谁在用 | 注意 |
| --- | --- | --- | --- | --- |
| 判断画面稳定 | `src-tauri/src/screen/look.rs` | 14 看画面 | 05、08、09 | 2026-12-27 起共用。战斗里的等待还没并进来，数量记在 scripts/look-loops.json，只许减少。 |
| 战斗怎么开始（运行配置） | `src-tauri/src/runner/config.rs` | 03 战斗流程 | 02、07、08、11 | 只有 from_project 把保存的队伍变成运行设置。页面只发队伍编号和本次确认（commands/automation.rs 的 RunRequest），加一个设置只改这里。 |
| 换人后的位置和指令 | `src-tauri/src/runner/party/replay.rs` | 04 技能与出卡 | 02 | 前端 partyLineupSimulation.ts 另有一套推演，两边读同一批样本 runner/tests/lineup_samples.json，改一边会让另一边的测试不过。 |
| 助战礼装规则 | `src-tauri/src/runner/support/craft_essence.rs` | 05 助战与编队核对 | 02、03 | 张数和去重只在 models/project.rs 的 support_ce_list。页面上能选几张在 supportCraftEssenceLimit.ts，守卫检查会比对两边数字。 |
| 打完一场之后做什么 | `src-tauri/src/runner/maintenance.rs` | 08 满绊与续刷 | 03、07、09、11 | 战斗只从这个文件向满绊、强化和主线提要求，别的 runner 文件不直接调用它们。 |
| 喂一批种火 | `src-tauri/src/commands/automation/cn_feed.rs` | 09 从者强化 | 08 | 满仓强化和首页强化共用。 |
| 设备占用 | `src-tauri/src/device_operation.rs` | 13 设备与点击 | 03、09、10、12 | 同一时间只让一个任务用模拟器。 |
| 点击与滑动 | `src-tauri/src/touch/mod.rs` | 13 设备与点击 | 03、09、10 | 随机偏移只在这里加。 |
| 安全弹窗 | `src-tauri/src/commands/automation/cn_nav/modal_registry.rs` | 06 关卡导航 | 07、08、09、14 | 新的可关弹窗在这里登记，不要在各处单独写。 |
| 文字识别进程 | `sidecar/cv-code/mash_cv/ocr_client.py` | 14 看画面 | 04、05、06、07、08、09、10 | 同一时间只用一个识别进程，换新的之前会先预热备用的。不要在别处另开。 |
| 从者名字与同名处理 | `src-tauri/src/commands/catalog/metadata/identity.rs` | 15 资料与资源 | 02、05、08、09、14 | 同名从者按队伍里实际带的人对号。 |
| 账号快照 | `src-tauri/src/chaldea_account/store.rs` | 12 迦勒底同步 | 02、03 | 只是上次同步的数据，不能当成游戏里的实时库存。 |

## 16 个方框

### 01 应用与账号

窗口、账号、设置、日志、公共界面零件，决定运行事件送到哪个窗口。

- 入口：`list_profiles`、`open_profile`、`get_server`、`set_server`
- 自己的存档：`profiles.json`、`app_ui_settings.json`、`server_settings.json`、`recognition_settings.json`、`operation-log.jsonl`
- 文件：`src/*`、`src/features/app/`、`src/features/home/`、`src/features/navigation/`、`src/features/profiles/`、`src/features/settings/`、`src/features/status/`、`src/features/window/`、`src/features/team/ApNoticePopover*`、`src/features/team/__tests__/ApNoticePopover*`、`src/styles/*`、`src/types/*`、`index.html`、`src-tauri/src/lib.rs`、`src-tauri/src/main.rs`、`src-tauri/src/models.rs`、`src-tauri/src/paths.rs`、`src-tauri/src/profiles*`、`src-tauri/src/storage.rs`、`src-tauri/src/sync_util.rs`、`src-tauri/src/telemetry.rs`、`src-tauri/src/operation_log.rs`、`src-tauri/src/automation_error.rs`、`src-tauri/src/property_invariants.rs`、`src-tauri/src/tests.rs`、`src-tauri/src/tests/fixtures.rs`、`src-tauri/src/tests/migration.rs`、`src-tauri/src/commands/mod.rs`、`src-tauri/src/commands/settings*`、`src-tauri/src/commands/window_chrome.rs`、`src-tauri/src/commands/ap_notices.rs`、`src-tauri/src/commands/fixtures/`、`src-tauri/src/platform/window_chrome.rs`、`src-tauri/src/platform/menu.rs`、`src-tauri/src/platform/updater.rs`、`src-tauri/src/platform/publisher.rs`
- 测试：`pnpm module test 01`

### 02 编队与项目

队伍成员、礼装、保存、分享、自动配队和羁绊计算。

- 入口：`list_projects`、`update_project`、`create_project`、`preview_team_autofill`、`create_formation_share`、`import_formation_share`
- 自己的存档：`projects.json`、`project_catalog.json`
- 文件：`src/features/team/`、`src/features/projects/`、`src/features/app/useProjectWorkspace.ts`、`src/features/chaldea/BondCalculatorView.tsx`、`src/features/chaldea/__tests__/BondCalculatorView.test.tsx`、`src/styles/team/`、`src/styles/project.css`、`src/styles/formation-share.css`、`src/types/project.ts`、`src/types/formationShare.ts`、`src/types/bondAutofill.ts`、`src/types/bondCalculator.ts`、`src/devMock/projects.ts`、`src/devMock/bondCalculator.ts`、`src/__tests__/App.projects.test.tsx`、`src-tauri/src/commands/projects*`、`src-tauri/src/models/project.rs`、`src-tauri/src/formation_share/`、`src-tauri/src/bond_team_autofill/`、`src-tauri/src/tests/project*`、`src-tauri/src/tests/config_transfer.rs`、`src-tauri/src/tests/battle_serde.rs`
- 测试：`pnpm module test 02`

### 03 战斗流程

从点开始到结算结束：启动、等加载、AP 回复、结算和停止。

- 入口：`start_automation`、`stop_automation`、`stop_automation_after_current`、`start_rank_up_quest_automation`、`start_interlude_automation`
- 自己的存档：`battle_statistics.sqlite3`
- 文件：`src/features/battle/BattlePage.tsx`、`src/features/battle/battleRunDraft.ts`、`src/features/battle/battleRecoveryOptions.ts`、`src/features/battle/__tests__/BattlePage*`、`src/features/battle/__tests__/helpers/BattlePageFixtures.tsx`、`src/features/rank-up-quest/`、`src/features/status/BattleRunStatusPanel.tsx`、`src/features/status/__tests__/BattleRunStatusPanel.test.tsx`、`src/styles/rank-up-quest.css`、`src/styles/run-settings/`、`src/styles/status-and-battle/run-settings.css`、`src/styles/command/workspace/run-settings*`、`src/types/automation.ts`、`src/types/battleRoute.ts`、`src/types/battleRunStatus.ts`、`src/types/rankUpQuest.ts`、`src/types/__tests__/`、`src-tauri/src/commands/automation.rs`、`src-tauri/src/commands/interlude.rs`、`src-tauri/src/commands/rank_up_quest.rs`、`src-tauri/src/commands/automation/battle.rs`、`src-tauri/src/commands/automation/startup.rs`、`src-tauri/src/commands/automation/tests.rs`、`src-tauri/src/runner/*`、`src-tauri/src/battle_statistics*`、`src-tauri/src/tests/battle_results.rs`、`sidecar/cv-code/mash_cv/interlude.py`、`sidecar/cv-code/tests/test_interlude.py`、`sidecar/cv-code/tests/test_rank_up_quest_jp.py`
- 测试：`pnpm module test 03`

### 04 技能与出卡

解释战斗指令，决定技能对象、宝具和三张攻击卡，维护换人后的位置。

- 入口：`load_command_editor`、`mutate_command_editor`
- 自己的存档：`battle_scenes.json`、`advanced_battle_scenes.json`
- 文件：`src/features/battle/`、`src/features/advanced/`、`src/styles/advanced-command*`、`src/styles/battle-scene*`、`src/styles/command/`、`src/types/command.ts`、`src/commandEditorDevMock.ts`、`src/__tests__/commandEditorDevMock.test.ts`、`src/components/common/AttackCard*`、`src/components/common/Command*`、`src/components/common/EnemyTarget*`、`src/components/common/Skill*`、`src/components/common/useAttackCardIcons.ts`、`src/components/common/__tests__/CommandSpell*`、`src/components/common/__tests__/EnemyTarget*`、`src/components/common/__tests__/SkillOption*`、`src-tauri/src/commands/projects/command_editor.rs`、`src-tauri/src/models/advanced.rs`、`src-tauri/src/runner/actions*`、`src-tauri/src/runner/attack*`、`src-tauri/src/runner/grand*`、`src-tauri/src/runner/party*`、`src-tauri/src/runner/tests/advanced_attack.rs`、`src-tauri/src/runner/tests/attack_observation.rs`、`src-tauri/src/runner/tests/critical_attack.rs`、`src-tauri/src/runner/tests/grand_*`、`src-tauri/src/runner/tests/lineup_replay.rs`、`src-tauri/src/runner/tests/noble_phantasm.rs`、`src-tauri/src/runner/tests/normal_*`、`src-tauri/src/runner/tests/party_identity.rs`、`src-tauri/src/runner/tests/skill_actions.rs`、`sidecar/cv-code/mash_cv/battle_*`、`sidecar/cv-code/mash_cv/noble_phantasms.py`、`sidecar/cv-code/mash_cv/command_codes.py`、`sidecar/cv-code/tests/test_battle_digit_policy.py`、`sidecar/cv-code/tests/test_command_*`、`sidecar/cv-code/tests/test_cv_battle_digits.py`、`sidecar/cv-code/tests/test_cv_command_cards.py`、`sidecar/cv-code/tests/test_cv_noble_phantasms.py`、`sidecar/cv-code/tests/test_masked_card_matching.py`
- 测试：`pnpm module test 04`

### 05 助战与编队核对

找符合条件的助战，出击前核对队伍和礼装。

- 入口：`handle_support_select`
- 文件：`src-tauri/src/runner/support*`、`src-tauri/src/runner/team_verification*`、`src-tauri/src/runner/tests/support_*`、`src/features/battle/TeamVerificationDialog.tsx`、`src/features/battle/__tests__/TeamVerificationDialog.test.tsx`、`src/features/team/SupportSettingsDialog.tsx`、`src/features/team/supportSettingsModel.ts`、`src/features/team/supportCraftEssenceLimit.ts`、`src/features/team/__tests__/SupportSettingsDialog.test.tsx`、`src/features/team/__tests__/supportSettingsModel.test.ts`、`src/styles/team/support-settings.css`、`src/types/teamVerification.ts`、`sidecar/cv-code/mash_cv/support_*`、`sidecar/cv-code/mash_cv/team_verification.py`、`sidecar/cv-code/mash_cv/owned_grand_ce.py`、`sidecar/cv-code/tests/test_cv_support_*`、`sidecar/cv-code/tests/test_grand_support_label.py`、`sidecar/cv-code/tests/test_owned_grand_ce.py`、`sidecar/cv-code/tests/test_support_scrollbar.py`、`sidecar/cv-code/tests/test_team_verification.py`
- 测试：`pnpm module test 05`

### 06 关卡导航

地图、章节、活动列表和费用确认，把人带到要打的关。

- 入口：`search_cn_quests`、`get_cn_chapter_map`、`prepare_cn_activity_quest`、`enter_cn_activity_quest`、`locate_cn_chapter_quest`
- 自己的存档：`workflows/activity-entry.json`
- 文件：`src/features/quests/`、`src/features/battle/ActivityQuest*`、`src/features/battle/__tests__/ActivityQuestSettings.test.tsx`、`src/styles/quest-guide.css`、`src/types/questGuide.ts`、`src/types/activityQuest.ts`、`src-tauri/src/commands/quest_guide*`、`src-tauri/src/commands/quest_map.rs`、`src-tauri/src/commands/automation/cn_activity*`、`src-tauri/src/commands/automation/cn_chapter.rs`、`src-tauri/src/commands/automation/cn_chapter/`、`src-tauri/src/commands/automation/cn_terminal_hud.rs`、`src-tauri/src/commands/automation/cn_nav*`、`src-tauri/src/commands/automation/cn_daily.rs`、`sidecar/cv-code/mash_cv/cn_activity.py`、`sidecar/cv-code/mash_cv/cn_free_quest.py`、`sidecar/cv-code/mash_cv/cn_quest_cost.py`、`sidecar/cv-code/mash_cv/cn_terminal_hud.py`、`sidecar/cv-code/mash_cv/quest_rows.py`、`sidecar/cv-code/tests/test_cn_activity_*`、`sidecar/cv-code/tests/test_cn_free_quest.py`、`sidecar/cv-code/tests/test_cn_nav_frames.py`、`sidecar/cv-code/tests/test_cn_terminal_hud.py`、`sidecar/cv-code/tests/test_cv_quest_rows.py`
- 测试：`pnpm module test 06`

### 07 主线推图

首通、剧情推进、体力等待、暂停确认和重启恢复。

- 入口：`start_cn_chapter_clear_workflow`、`start_cn_chapter_clear_queue_workflow`、`start_cn_main_story_push_workflow`、`resume_cn_chapter_clear_workflow`
- 自己的存档：`chapter-clear-workflow.json`、`chapter-clear-attempt.json`、`first-clear-ledger.json`
- 文件：`src/features/quests/ChapterClearPanel.tsx`、`src/features/quests/FreeQuestApFields.tsx`、`src/features/quests/freeQuestAp.ts`、`src/features/quests/MainStoryFields.tsx`、`src/features/quests/StoryPushStatus.tsx`、`src/features/quests/useMainStory.ts`、`src/features/quests/__tests__/ChapterClearPanel.test.tsx`、`src/types/chapterClear.ts`、`src-tauri/src/commands/automation/cn_chapter_clear*`、`src-tauri/src/automation_sim/`、`sidecar/cv-code/mash_cv/cn_story_quest.py`、`sidecar/cv-code/tests/test_cn_story_quest.py`
- 测试：`pnpm module test 07`

### 08 满绊与续刷

满绊换候补、自动梦火、补风暴罐、返回原关接着刷。

- 入口：`get_cn_battle_maintenance`、`retry_cn_battle_maintenance`、`prepare_cn_bond_workflow`、`apply_cn_bond_workflow`、`resume_cn_bond_workflow`
- 自己的存档：`workflows/battle-maintenance.json`、`workflows/bond.json`、`workflows/last-quest.json`
- 文件：`src/features/battle/BattleMaintenanceSettings.tsx`、`src/features/battle/BondCapStopSetting.tsx`、`src/features/battle/StormPodPopover.tsx`、`src/features/battle/__tests__/BattleMaintenanceSettings.test.tsx`、`src/features/battle/__tests__/StormPodPopover.test.tsx`、`src/types/battleMaintenance.ts`、`src/types/bondWorkflow.ts`、`src-tauri/src/commands/automation/cn_battle_maintenance*`、`src-tauri/src/commands/automation/cn_bond*`、`src-tauri/src/commands/automation/cn_storm_pod_shop*`、`src-tauri/src/commands/projects/battle_maintenance.rs`、`src-tauri/src/commands/settings/storm_pods.rs`、`src-tauri/src/runner/maintenance.rs`、`src-tauri/src/runner/results/bond*`、`src-tauri/src/runner/quest_items.rs`、`sidecar/cv-code/mash_cv/bond_reading.py`、`sidecar/cv-code/mash_cv/cn_bond_faces.py`、`sidecar/cv-code/mash_cv/storm_stock.py`、`sidecar/cv-code/mash_cv/teapot.py`、`sidecar/cv-code/tests/test_bond_servant_identity.py`、`sidecar/cv-code/tests/test_cn_bond_*`、`sidecar/cv-code/tests/test_cn_storm_shop.py`、`sidecar/cv-code/tests/test_cv_bond_screens.py`、`sidecar/cv-code/tests/test_storm_stock.py`、`sidecar/cv-code/tests/test_teapot.py`
- 测试：`pnpm module test 08`

### 09 从者强化

喂种火、用圣杯、种火补刷、满仓自动强化。

- 入口：`start_enhancement_automation`、`start_cn_servant_feed`、`plan_cn_embers`、`start_cn_ember_workflow`、`approve_cn_ember_workflow`
- 自己的存档：`ember-workflow.json`、`workflows/servant-feed.json`
- 文件：`src/features/enhancement/`、`src/features/home/ServantFeedDialog.tsx`、`src/features/home/useServantFeed.ts`、`src/features/home/__tests__/ServantFeedDialog.test.tsx`、`src/features/quests/EmberPlanDialog.tsx`、`src/features/battle/InventoryEnhanceSettings.tsx`、`src/features/battle/inventoryEnhanceTarget.ts`、`src/types/emberPlan.ts`、`src/types/emberWorkflow.ts`、`src/types/servantFeed.ts`、`src/styles/status-and-battle/run-log-enhancement.css`、`src-tauri/src/enhancement_runner*`、`src-tauri/src/commands/automation/enhancement.rs`、`src-tauri/src/commands/automation/ember_plan.rs`、`src-tauri/src/commands/automation/cn_ember*`、`src-tauri/src/commands/automation/cn_feed.rs`、`src-tauri/src/commands/automation/cn_grail.rs`、`src-tauri/src/commands/automation/cn_servant_*`、`src-tauri/src/commands/automation/cn_enhancement_entry.rs`、`src-tauri/src/commands/automation/cn_battle_maintenance/enhance*`、`src-tauri/src/runner/results/inventory_full*`、`sidecar/cv-code/mash_cv/ember_*`、`sidecar/cv-code/mash_cv/item_grid.py`、`sidecar/cv-code/mash_cv/level_digits.py`、`sidecar/cv-code/tests/test_ember_*`、`sidecar/cv-code/tests/test_cn_enhancement_pages.py`、`sidecar/cv-code/tests/test_cv_item_grid.py`
- 测试：`pnpm module test 09`

### 10 礼装与抽取

礼装强化、友情召唤、奖池抽取三个独立工具。

- 入口：`start_craft_essence_enhancement_automation`、`start_friend_point_summon_automation`、`start_lottery_draw`、`run_daily_free_friend_summon`
- 自己的存档：`lottery-draw-position.json`
- 文件：`src/features/craft-essence-enhancement/`、`src/features/friend-point-summon/`、`src/features/lottery-draw/`、`src/styles/craft-essence-enhancement.css`、`src/styles/friend-point-summon.css`、`src/styles/lottery-draw.css`、`src/types/lotteryDraw.ts`、`src-tauri/src/craft_essence_enhancement_runner*`、`src-tauri/src/friend_point_summon_runner*`、`src-tauri/src/commands/automation/craft_essence.rs`、`src-tauri/src/commands/automation/friend_point.rs`、`src-tauri/src/commands/automation/lottery_draw*`、`src-tauri/src/commands/automation/cn_daily_friend_summon*`、`sidecar/cv-code/mash_cv/ce_enhancement.py`、`sidecar/cv-code/tests/test_ce_main_target.py`、`sidecar/cv-code/tests/test_cv_ce_*`、`sidecar/cv-code/tests/test_friend_point_summon.py`
- 测试：`pnpm module test 10`

### 11 排程与通知

什么时候跑哪个任务、任务怎么交接、任务栏、通知和 MCP。

- 入口：`start_cn_scheduler`、`run_cn_scheduler_task_now`、`get_cn_active_workflows`、`start_mcp_server`、`set_mcp_battle_permission`
- 自己的存档：`scheduler.json`、`workflow-dock-dismissals.json`、`mcp-connection.json`
- 文件：`src/features/scheduler/`、`src/features/workflows/`、`src/features/settings/SettingsMcpPage.tsx`、`src/features/settings/__tests__/SettingsMcpPage.test.tsx`、`src/styles/scheduler.css`、`src/styles/workflow-dock.css`、`src/types/scheduler.ts`、`src/types/activeWorkflows.ts`、`src/types/mcp.ts`、`src/devMock/workflows.ts`、`src-tauri/src/scheduler*`、`src-tauri/src/mcp/`、`src-tauri/src/webhook.rs`、`src-tauri/src/commands/automation/cn_active_workflows.rs`
- 测试：`pnpm module test 11`

### 12 迦勒底同步

抓包、导入登录资料、账号快照和余量显示。

- 入口：`start_packet_capture`、`import_manual_capture_file`、`sync_chaldea`、`get_chaldea_workspace`、`get_account_resource_counts`、`get_year_review`
- 自己的存档：`chaldea-account.json`
- 文件：`src/features/packet-capture/`、`src/features/chaldea/`、`src/features/battle/AccountResourceSnapshot.tsx`、`src/features/battle/useAccountResourceCounts.ts`、`src/features/battle/__tests__/useAccountResourceCounts.test.tsx`、`src/styles/chaldea.css`、`src/styles/packet-capture.css`、`src/types/accountResources.ts`、`src/types/chaldeaAccount.ts`、`src/types/yearReview.ts`、`src/types/packetCapture.ts`、`src-tauri/src/commands/packet_capture*`、`src-tauri/src/packet_capture/`、`src-tauri/src/chaldea_account/`
- 测试：`pnpm module test 12`

### 13 设备与点击

连接模拟器、谁在占用设备、点击和滑动。

- 入口：`check_adb`、`select_adb_device`、`reset_device_resolution`
- 自己的存档：`adb_settings.json`、`emulator_settings.json`、`touch_control_settings.json`
- 文件：`src-tauri/src/adb*`、`src-tauri/src/device_operation*`、`src-tauri/src/touch/`、`src-tauri/src/platform/`、`src-tauri/src/commands/adb*`、`src-tauri/src/commands/emulator.rs`、`src-tauri/src/commands/stream.rs`、`src-tauri/src/commands/settings/touch_control.rs`、`src/features/device-resolution/`、`src/features/settings/TouchControlSetting.tsx`、`src/features/settings/__tests__/TouchControlSetting.test.tsx`、`src/features/status/BlackScreenWarning.tsx`、`src/features/status/EmulatorSelector.tsx`、`src/features/status/__tests__/EmulatorSelector.test.tsx`、`src/styles/status-and-battle/device-connection.css`、`src/types/deviceControl.ts`、`src/types/deviceResolution.ts`、`src/types/emulator.ts`、`src/devMock/devices.ts`、`src-tauri/tests/device_lock_multiprocess.rs`
- 测试：`pnpm module test 13`

### 14 看画面

截图、文字识别、视频流、判断画面稳定和识别诊断。

- 入口：`debug_capture`、`debug_find_supports`
- 文件：`src-tauri/src/screen*`、`src-tauri/src/recognition_diagnostics/`、`src-tauri/src/commands/debug*`、`src/features/debug/`、`src/features/settings/SettingsDebugPage.tsx`、`src/features/status/RecognitionDiagnostic*`、`src/features/status/__tests__/RecognitionDiagnosticActions.test.tsx`、`src/styles/debug.css`、`src/styles/status-and-battle/sponsorship-diagnostics.css`、`src/types/cv.ts`、`src/types/debug.ts`、`src/types/recognitionDiagnostics.ts`、`sidecar/cv-code/mash_cv/runtime.py`、`sidecar/cv-code/mash_cv/*`、`sidecar/cv-code/tests/*`、`scripts/check-look-loops.mjs`、`scripts/check-boundaries.mjs`、`scripts/__tests__/look-loops.test.mjs`
- 测试：`pnpm module test 14`

### 15 资料与资源

从者和礼装资料、素材包、识别运行环境的下载和安装。

- 入口：`get_servants`、`get_craft_essences`、`get_runtime_status`、`download_asset_bundles`、`set_resource_storage_root`
- 自己的存档：`assets-version.json`、`runtime/runtime-version.json`、`storage_settings.json`
- 文件：`src-tauri/src/commands/assets*`、`src-tauri/src/commands/catalog*`、`src-tauri/src/commands/download_util*`、`src-tauri/src/commands/resource_storage.rs`、`src-tauri/src/commands/runtime*`、`src-tauri/src/server.rs`、`src-tauri/src/platform/artifacts.rs`、`src-tauri/src/tests/asset*`、`src-tauri/src/tests/bundled_resources.rs`、`src-tauri/src/tests/catalog*`、`src-tauri/src/tests/runtime_installation.rs`、`src-tauri/src/tests/server.rs`、`src/features/setup/`、`src/features/settings/AssetBundleButton.tsx`、`src/features/settings/RuntimeBundleButton.tsx`、`src/features/settings/ResourceStorageSettings.tsx`、`src/features/settings/SettingsResource*`、`src/features/settings/SettingsDataManagementPage.tsx`、`src/features/settings/__tests__/AssetBundleButton.test.tsx`、`src/features/settings/__tests__/RuntimeBundleButton.test.tsx`、`src/features/settings/__tests__/SettingsDataManagementPage.test.tsx`、`src/features/settings/__tests__/SettingsPage.resources.test.tsx`、`src/types/assets.ts`、`src/types/craftEssence.ts`、`src/types/dataManagement.ts`、`src/types/mysticCode.ts`、`src/types/runtime.ts`、`src/types/servant.ts`、`src/types/server.ts`、`src/devMock/resources.ts`、`sidecar/cv-code/tests/test_catalog_resources.py`
- 测试：`pnpm module test 15`

### 16 打包与发布

安装包、更新清单、资源生产、识别模型训练和各种检查脚本。

- 自己的存档：`versions.toml`
- 文件：`scripts/`、`tools/`、`src-tauri/build.rs`、`src-tauri/build_support.rs`、`src-tauri/windows/`、`sidecar/cv-runtime/`、`sidecar/cv-code/build_code.py`、`sidecar/cv-code/verify_code_release.py`、`sidecar/cv-code/tests/test_build_code.py`、`sidecar/cv-code/tests/test_verify_code_release.py`、`sidecar/cv-code/tests/test_slim_assets_pack.py`、`eslint.config.js`、`vite.config.ts`
- 测试：`pnpm module test 16`
