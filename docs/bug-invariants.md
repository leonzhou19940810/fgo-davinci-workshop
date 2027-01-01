# Bug-Fix Invariant Ledger (`docs/bug-invariants.md`)

> Single source of truth mapping every historical `fix` commit on `codex/local-development` (since `baseline/mash-0.34.0`) to an executable property-based or regression invariant test.
>
> Verified automatically by:
> - `node scripts/shared/check-fix-invariants.mjs` (verifies all ledger rows, test symbols on disk, and git commit coverage)
> - `node scripts/shared/check-fix-invariants.mjs --check-range <base>..<head>` (CI / pre-commit gate ensuring every future `fix` commit ships an invariant test or ledger entry)

## Invariant Families (P1–P8)

| ID | Invariant Family | Core Mathematical Contract |
| --- | --- | --- |
| **P1** | Zero-Spend & Resource Guardrails | 0-AP story mode never taps paid/KP/Free quests; storm-pod purchases strictly satisfy `qty * unit_cost == total_cost <= mana_prisms` & `qty <= max_quantity`; dangerous AP/SQ/Command Spell prompts always pause; info-modal dismissers never hijack `道具自动使用设定`. |
| **P2** | Navigation & Scroll-Inertia Stability | Drifting list rows never get tapped until stationary across 2 consecutive frames (`|y_t - y_{t-1}| <= 0.015`); screen transitions reset scroll direction; stacked map spots tap above label plaques; sold-out shop lists bounce immediately; non-story lists relocate back to story archive. |
| **P3** | Modal Total-Order Arbitration | Explicit revive (`是否续关`/`使用圣晶石`/`使用令咒`) and AP recovery strictly dominate safe strategy tips (`攻略提示`) and info modals (`编成限制`); dual-action dialogs are never mistaken for single-close info notices; overlays respect `terminalMenu` suppression. |
| **P4** | Battle Fallback & Post-Battle Handoff | Unrecognized card owners in `story_clear` always break out after bounded retries and pick 3 distinct valid cards (strict B > A > Q ordering); post-battle handoff probes strictly obey `(enabled && server == Cn)` and never fire on `APRecovery`. |
| **P5** | OCR / Text Normalization & Fuzzy Matching | Roman tiers `Ⅰ..Ⅶ` remain mutually distinct across CJK brackets; upright storm-pod stock requires two-scale agreement (`>= 0.92`) and rejects invalid caps (`6/6`, `0/19`); story title fuzzy match tolerates 1–2 trailing ASCII jitter chars without merging distinct CJK/Greek suffixes. |
| **P6** | CV Color / ROI Invariants | Desert sand HSV backgrounds (`H >= 15`) produce zero false-positive orange map spot badges while valid circular orange badges (`H in [6, 12], S >= 195, V >= 215` with white inner digit) are reliably detected. |
| **P7** | macOS Packaging, Signing & Runtime Hygiene | Any `*.app/Contents/Resources` bundle path strictly prefers bundled ADB/resources ahead of development checkout paths (preventing macOS TCC Documents prompts). |
| **P8** | Concurrency, Crash Isolation & Bounded Memory | Zero production `.lock().unwrap()` calls (`MutexExt::lock_or_recover` enforced by hard guard test); `BoundedLruCache` strictly respects `len <= maxsize` across arbitrary operation traces; frontend battle-turn normalizers are idempotent and slot parsers reject malformed inputs. |

## 推主线费用确认与奏章地球

- P1 / P5 / P6　`test_explicit_paid_story_price_on_dim_card`、`test_weak_paid_story_quote_needs_consistent_ap_prefix_and_no_item`、`test_split_ap_letters_require_adjacent_paid_digit_on_same_line` 核对非零报价、异价和道具否决。断裂十位、标点零与自由关沿用原门槛。
- P1 / P3 / P8　`unread_ap_confirmation_is_bound_to_one_pause_and_one_phase`、`unread_ap_normal_retry_stop_and_zero_only_cannot_reuse_confirmation`、`unread_ap_rechecks_both_live_frames_without_navigating_or_tapping_on_change`、`unread_ap_live_modal_vetoes_submission_before_any_tap` 核对一次确认、旧请求失效、危险弹窗和换关零点击。章节面板与任务栏分别用 `ChapterClearPanel.test.tsx`、`WorkflowDock.test.tsx` 核对按钮条件和暂停编号。
- P2 / P3　`globe_next_descends_once_and_uses_only_the_child_marker_after_loading`、`globe_next_stalls_or_returns_to_globe_without_replaying_child_coordinates`、`globe_next_guards_every_poll_and_keeps_direct_list_and_ordinary_map_routes` 覆盖地球转场、子地图重定位、危险弹窗和下钻上限。
- P1 / P5　`test_broken_tens_cannot_authorize_weak_leading_digit`、`test_standalone_item_multiplier_in_price_retry_vetoes_paid_quote`、`test_story_row_exports_cost_vetoes_for_manual_confirmation`、`test_dim_free_label_without_infinity_excludes_paid_story_quote` 保护费用框、断位和自由关分类。
- P1 / P3　`unread_ap_cost_evidence_vetoes_offer_and_both_live_frames`、`unread_ap_zero_ceiling_requires_an_explicit_zero_at_every_step`、`unread_ap_rejects_duplicate_catalog_successors_in_both_modes`、`quick_special_quest_precedes_unread_ap_and_does_not_consume_it` 核对两帧费用证据、零上限、同名节次与队伍确认顺序。
- P2 / P3　`globe_next_unstable_hud_waits_for_fresh_marker_and_never_reuses_fallback`、`ordinary_map_fallback_requires_the_same_fresh_marker` 保证过渡帧不操作，普通地图不沿用旧备用坐标。
- P1 / P5　`test_full_row_item_multiplier_survives_empty_retry`、`test_full_row_standalone_item_multiplier_blocks_manual_entry`、`test_full_row_multiplier_on_progress_or_reward_line_is_not_item_cost` 核对整行费用倍数，补扫无结果仍保留道具限制，区分进度和报酬。
- P1 / P5　`test_story_refund_badge_preserves_verified_ap_only`、`test_refund_in_ap_retry_is_incompatible_only_for_free_quest`、`test_story_refund_in_ap_crop_cannot_hide_a_price`、`test_merged_refund_and_paid_retry_veto_a_different_quote` 核对剧情退款标记不能证明零费或覆盖道具费。与退款文字合并的 AP40 仍否决 AP24，自由关仍拒绝退款标记。
- P1 / P3　`a_notice_that_the_story_goes_on_after_a_loss_is_started_not_taken_for_one`、`the_loss_notice_never_covers_for_a_real_defeat_or_a_price`、`a_battle_that_cannot_be_continued_is_not_an_offer_to_continue` 核对「败北也会推进」的进关说明和「禁止续关」提示不当成败北，真的败北、续关和消耗仍然暂停。
- P2 / P4　`a_stray_card_frame_after_the_attack_never_replays_the_old_cards`、`only_an_unbroken_card_screen_counts_as_a_failed_submission`、`a_jump_over_a_wave_is_dropped_when_the_next_reading_disagrees` 核对动画后的偶然一帧不会重打旧卡，跳过整面要连续两次读数。
- P1 / P3　`test_ooku_header_needs_chapter_evidence`、`test_split_orleans_and_olympus_override_a_tight_single_ao`、`test_missing_or_dim_header_cannot_clear_a_refund_with_ap_zero` 核对大奥、其他章节和未知标题的分流。拆框的奥尔良、奥林匹斯不误判为大奥，标题缺失不能排除大奥。
- P1 / P3　`test_repeated_ooku_fragment_never_clears_a_refund`、`test_dim_ooku_hint_survives_navigation_and_other_header_text` 核对整页和紧框分别识别，重复残片与低置信度大奥线索不能被导航文字或年代覆盖。
- P1 / P3　`test_ooku_lantern_is_an_item_cost_not_a_zero_ap_reading`、`test_ooku_refund_without_lantern_reading_stays_blocked`、`test_ooku_refund_first_seen_on_retry_still_checks_lantern` 核对大奥或章节未知时的行灯证据。仅在复读框中出现退款标记也须检查行灯，漏读数量不能放行零费或未知费用。
- P1 / P5　`test_ticket_above_continue_ribbon_survives_close_baselines`、`test_only_the_adjacent_inventory_count_is_exempt`、`test_split_leyline_inventory_with_or_without_days` 核对「持有」只关联右侧同排库存。底栏距价格行 20、26、27、28 或 35 像素时均保留真实票价。
- P1 / P5　`test_ticket_claim_precedes_overlapping_inventory`、`test_inventory_prefers_its_own_baseline_over_a_closer_price` 核对票价优先，库存只关联余下数量中纵向最接近的一个。倍数距道具名 13 像素、距「持有」12 像素时仍阻止入场。
- P1 / P5　`test_edge_multiplier_belongs_to_adjacent_price_label`、`test_edge_multiplier_does_not_borrow_a_remote_name`、`test_unlabelled_first_clear_reward_is_not_a_price`、`test_standalone_multiplier_must_fit_the_price_column` 核对费用区右缘先配对相邻道具名或「消耗」，排除无标签的首通奖励数量。`test_price_and_inventory_alignment_limits_apply_on_every_row` 保证库存 12 像素、票价 18 像素的配对边界在列表各行一致。
- P2 / P3　`globe_fallback_rechecks_the_last_frame_before_a_second_tap`、`globe_child_timeout_is_not_an_empty_search`、`current_map_relocation_timeout_pauses_and_retries_without_spending`、`zero_ap_map_tutorial_restores_close_and_guarded_forward_only` 核对备用落点、下钻超时暂停和零费教学操作。
- P7　`configured runtime versions match each platform in the bundled manifest` 与 `shared Rust modules keep OS dependencies inside platform/` 核对运行包平台清单，隔离系统专用测试代码。

## 终章柱子战与回复顺序

| 必须保持的行为 | 回归用例 |
| --- | --- |
| 开放目录保留 48 个独立难度，地点别名只追加到对应树，零罐不补购 | `raid_picker_keeps_all_open_war_407_tiers_and_legacy_grand`、`raid_spot_aliases_are_additive_and_scoped_to_final_raid_navigation`、`raid_zero_pods_does_not_inherit_optional_chapter_restock` |
| 全角 ASCII 等价，希腊难度不近似匹配。重复、错序、弹窗和错价时不提交 | `chapter_full_width_ascii_preserves_greek_tier_identity`、`raid_all_six_tiers_in_both_orders_require_exact_unique_same_row_ap`、`raid_confusables_duplicates_and_nonmonotone_siblings_retry_without_input`、`raid_preflight_bypasses_map_only_for_verified_list_and_never_resubmits`、`raid_entry_cost_rejects_stale_targets_and_preserves_grand_discounts` |
| 随包终章 48 关可按开放时间选择，历史空标题不可按 ID 绑定 | `bundled_final_raid_excludes_empty_historical_titles_from_picker_and_lookup`、`bundled_data_pack_verifies_offline_and_tampered_user_pack_falls_back` |
| 仅目标树击退可停用任务，地点导航允许决断战替代原行。仅两档可见时，点击需独立等级或星数证据 | `raid_foreign_defeat_relocates_instead_of_stopping_target_tree`、`raid_navigation_ends_at_verified_spot_even_when_only_decisive_battle_remains`、`raid_two_visible_tiers_require_distinguishing_level_or_stars_and_reject_swap` |
| 国服柱子战的体力倒计时和周常浮标须同时匹配位置与文案。真实弹窗和未知按钮仍阻止选关 | `raid_cn_ocr_alpha_with_master_ap_and_weekly_hud_enters_only_the_verified_row`、`raid_cn_ocr_delta_gamma_beta_allows_scrolling_for_alpha_and_selecting_beta`、`raid_cn_ocr_hud_exceptions_require_both_the_text_and_the_region`、`raid_cn_ocr_hud_exceptions_never_hide_modal_or_unknown_button_text` |
| 双行难度须符合全部读数并排除互换。含 `*` 的两星读数也可能来自三星，两种顺序均成立时只重读 | `raid_cn_ocr_split_levels_verify_beta_alpha_but_reject_swapped_titles`、`raid_cn_ocr_noisy_stars_only_distinguish_equal_levels_with_an_exact_count`、`raid_cn_ocr_delta_gamma_three_stars_verify_only_the_matching_order`、`raid_cn_ocr_delta_gamma_ambiguous_two_stars_only_allow_rereading_in_either_order` |
| 双行缺等级或同级缺星时，两帧地图双控件可记账。封顶正常结束，继续时只重读直到证据充分 | `raid_pair_without_levels_finishes_at_cap_with_no_map_input`、`raid_pair_same_level_without_stars_finishes_at_cap_with_no_map_input`、`raid_pair_needs_both_anchors_to_count_and_new_evidence_to_reenter`、`raid_pair_missing_evidence_times_out_without_input_or_depletion` |
| 最终地图 OCR 期间请求本轮后停止，点击和滚动均不发送 | `raid_stop_after_current_during_final_map_ocr_vetoes_tap_and_scroll` |
| 绑定读取中禁止无令牌启动，读回预览后可带原令牌重试或手动取消关联 | `BattlePage.test.tsx` 中的 `blocks unbound start while reloading the zero-pod raid preview after failed preflight`、`waits for the initial route read and permits a manual start (has route=%s)` |
| 末场击退优先通知，加载误识和结算转场不触发地图点击 | `raid_depleted_at_cap_still_reports_defeat_once_without_reentry`、`raid_loading_flicker_cannot_arm_settlement_or_intercept_the_real_battle`、`raid_fast_settlement_or_page_changed_during_loot_never_taps_the_map_or_support` |
| 零罐预览入场保留失败重试，回复跨页前必须核对实时画面 | `raid_preview_token_survives_failed_preflight_and_only_arrival_is_consumed`、`zero_pod_raid_preview_uses_verified_ingress_once_without_restock`、`ap_recovery_swipes_recheck_live_screen_after_settle_and_never_swipe_underneath` |
| 战后回图只记一场，原行最多点一次。场数已满或需换人时不点，弹窗和错误读数不触发跳过 | `raid_loot_map_reenters_once_then_support_and_second_settlement_finish_at_cap`、`raid_map_cap_and_rotation_never_tap_continue_close_or_reenter`、`raid_transition_retains_guard_and_rechecks_after_a_late_modal_or_list_change`、`raid_friend_return_danger_bad_ap_swapped_tiers_and_stale_submission_never_blind_tap` |
| 连续出击、回图、手动回到助战或编队共用一次结算。下一场从首回合执行，保留累计回复用量 | `manual_reentry_after_loot_replays_first_turn_once_and_stops_before_team_at_cap`、`manual_reentry_stops_before_selection_for_single_or_completed_counted_run`、`manual_reentry_consumes_one_pending_result_and_resets_only_per_battle_state`、`reentry_after_continue_or_accounted_raid_map_does_not_count_again` |
| 国服编队页须同时识别队伍标记与任一开始键。柱子战开场须两次同帧确认菜单与攻击按钮 | `cn_team_confirm_requires_party_and_either_bundled_start_button`、`test_cn_team_confirm_start_options`、`raid_opening_banner_waits_for_attack_and_menu_twice_before_skill_and_attack`、`raid_opening_unacknowledged_skill_never_advances_to_attack` |
| 混排冠位可越过普通行，候选仍须确认冠位。单职阶戴冠战保留提前停止。翻到底才刷新，滑块读不全时靠它不再移动判断 | `mixed_grand_raid_or_explicit_tab_scans_past_ordinary_rows_but_only_accepts_grand`、`a_slider_too_short_to_read_ends_the_list_once_it_stops_moving`、`first_page_with_only_ordinary_rows_already_ends_the_grand_scan` |
| 击退不进决断战，通知用户并仅停对应 P20，读不清不可判击退 | `raid_decisive_or_exhausted_list_finishes_and_signals_notification`、`raid_depletion_notifies_even_when_maintenance_or_stop_would_suppress_completion`、`raid_depletion_pauses_only_the_bound_p20_and_ocr_failures_remain_retryable`、`raid_confirmed_map_without_readable_list_counts_once_but_never_assumes_depletion` |
| 圣晶石最后，限额优先，跨页手势只在回复页授权。冠位混搭允许明确职阶，旧配置不自动切术阶 | `ap_recovery_order_visits_only_needed_pages_and_always_leaves_quartz_last`、`ap_recovery_reverse_swipe_requires_exact_gesture_intent_and_screen`、`ap_recovery_order_defaults_for_legacy_projects_and_run_payloads`、`unrestricted_teatime_support_defaults_to_caster_and_honors_explicit_overrides` |

## 回复、选卡、助战筛选、地点列表与模拟器授权回归

- P4　`stuck_plain_story_turn_resubmits_cards_without_pre_attack_gauge`、`plain_turn_retry_skips_np_reads_and_clears_stale_gauges` 验证无需宝具的回合卡住后可重新出卡，且清空旧宝具条。含宝具指令和剧情兜底回合仍要求识别。攻击前宝具条缺失须报错，剧情兜底优先选已就绪的宝具，见 `configured_np_turn_retry_fails_without_pre_attack_gauge`、`story_overtime_retry_requires_pre_attack_gauge_and_prioritizes_ready_np`。
- 助战筛选的宝具等级是下限。1 至 4 级在设置按钮和队伍卡片上都显示 ≥，最高等级显示「5」和「宝具 5」。由 `SupportSettingsDialog.test.tsx` 和 `ContentGrid.test.tsx` 覆盖。

- P1 / P6　`test_cn_apple_slider_over_battle_requires_the_same_foreground_item`、`apple_slider_real_cn_frames_reject_battle_quartz_and_other_fruit_at_both_sizes`、`apple_slider_detection_preserves_item_identity_and_rejects_missing_screen` 覆盖国服 1080p 和 720p 滑条图标、前景控件、费用核对及切换到战斗、圣晶石或错误道具时的否决。
- P2　`real_main_interlude_screen_with_empty_header_is_recognized_and_routes_dubai_and_tunguska`、`prebattle_return_scans_the_second_page_and_requires_confirmed_close` 区分归档横幅和助战、编队返回的多页地点。
- P1 / P2　`unknown_ap_on_last_page_is_returned_before_exhaustion`、`unknown_ap_before_a_free_quest_page_is_never_scrolled_past`、`unknown_ap_from_map_pauses_without_scrolling_or_completing` 覆盖费用未知时保留原页并暂停。
- P1 / P3　`test_confirmation_uses_live_head_after_probes_not_pinned_ocr`、`apple_confirmation_rechecks_item_quantity_and_post_reservation_head` `test_apple_dialog_is_confirmed_while_the_map_behind_it_keeps_moving` 覆盖复核期间换帧、背景一直在动、断流、亮度微差、费用变化和回执丢失。
- P1 / P8　`cancelled_after_verification_restores_both_apple_counts_on_restart`、`apple_stop_binding_tracks_only_the_live_battle_and_workflow`、`apple_journal_survives_stop_before_callback_and_rejects_another_run` 覆盖独立停止句柄、复核中取消并重启，以及已决定派发后的额度保留。
- P4　`speed_budget_survives_unknown_and_late_double_arrow_vetoes_the_retry`、`speed_check_yields_to_results_retries_lost_taps_and_bounds_live_misses` 覆盖同回合重入、迟到的二倍速回执、转场与有界降级。
- P2　`same_screen_coordinates_are_unique_only_within_a_map_viewport`、`swallowed_close_or_modal_never_confirms_map_return` 核对视口内去重和关闭后返图。
- P2　`stalled_story_scroll_never_completes_or_relocates_a_partial_list`、`unreadable_or_stalled_catalog_list_never_skips_to_a_later_quest`、`story_chapter_scroll_recovers_a_dropped_drag_before_section_15_in_both_modes` 区分已到底、滑动失败和列表不可读。
- P6　`test_section_15_seventh_arrow_and_next_badge_are_not_a_clear`、`test_gap_after_six_arrows_does_not_invent_a_clear_or_count_neighbour` 核对第七箭头、单槽漏检和相邻非箭头图形。`test_nine_squeezed_arrows_are_one_running_card`、`test_a_hidden_squeezed_arrow_never_shortens_the_quest` 核对 8 段以上挤窄的箭头。
- P8　`launcher_or_wrong_android_user_cannot_bind_a_game_on_an_unverified_display`、`android_15_logical_display_boundaries_never_borrow_the_launcher_screenshot` 核对活动查询失败、用户冲突和截图归属。
- P8　`secondary_display_is_bound_for_all_inputs_and_drift_stops_before_injection`、`token_copy_uses_only_the_dedicated_button_on_the_named_row` 核对副屏输入和令牌行。
- P8　`accepted_manual_key_wins_while_clipboard_read_is_blocked`、`clipboard_feedback_distinguishes_invalid_text_background_and_empty_reads`、`preserves a manual paste during automatic verification in %s mode` 核对手动提交优先、剪贴板反馈及粘贴草稿。

## 真机问题回归守卫（v0.39.1）

| 范围 | 必须保持的行为 | 可执行测试 |
| --- | --- | --- |
| P2 奏章导航 | 区域返回全景可立即推进，控件缺失或歧义帧有界等待且保留同页防重。顶部裁切只下拉一次，排除 appendix，重核失败返回。 | `ordeal_transition_frames_preserve_region_scroll_and_globe_click_guards`、`ordeal_region_back_to_globe_immediately_opens_oc2_and_reaches_map`、`ordeal_region_rechecks_clipped_banner_once_and_never_taps_appendix` |
| P7 运行时安装 | 缩短临时目录，盘符与 UNC 长路径保留根边界。仅 Windows 原子替换错误码 5、32、33 可重试三次，2、3、183 立即失败并报告失败条目。 | `windows_long_paths_normalize_drive_unc_and_preserve_device_namespaces`、`windows_persist_retries_only_transient_locks_on_the_same_file`、`windows_persist_publishes_the_original_bytes_when_the_lock_clears`、`runtime_staging_uses_a_short_unique_component`、`import_runtime_bundle_installs_deep_pyinstaller_paths_and_removes_staging`、`runtime_zip_publish_error_identifies_relative_entry_and_keeps_existing_directory` |
| P4 剧情技能与快捷编排 | 从本面首个未配置回合起隔回合尝试技能。整面空白从 1T 开始，后续有指令时保留有意留空的前置回合。单面多回合时提示区分添加面和追加回合。 | `story_editor_placeholders_start_overtime_unless_the_wave_has_real_commands`、`story_skills_start_on_the_first_unconfigured_turn_of_each_wave`、`QuickCommandEditor.test.tsx` 中的 `distinguishes extra turns from adding the next wave in the quick timeline` |
| P5、P8 国服礼装 | 2512–2532 须同时匹配图鉴号和 Atlas ID。仅补缺失的国服名与四项永久 2% 奖励，不复制日服活动或归属，官方字段各自优先。账号与选择器均支持半角 BB，三服缓存独立且安装后失效。v25 手动补丁不抬高基础包要求。 | `cn_extreme_picker_shows_four_unconditional_rewards_without_detail_files`、`cn_extreme_requires_matching_atlas_and_collection_even_without_jp_data`、`cn_extreme_catalogs_fill_only_missing_fields_and_evict_per_server`、`ChaldeaSyncPage.test.tsx` 的 `matches half-width BB in account searches while displaying the original CE name`、`optional_v25_patch_is_allowed_without_requiring_a_new_base` |
| P8 菜单租约 | 回体复查前释放菜单，P10 退让手动章节任务。仅受控的同类菜单冲突按类型限时等待，取消和其他占用不重试。 | `typed_reservation_reports_the_owner_and_preserves_immediate_public_errors`、`story_ap_recheck_can_take_a_fresh_menu_lease_after_drive_error_or_pause`、`p10_defers_during_manual_chapter_even_between_device_leases`、`linked_menu_retries_a_transient_menu_lease_only`、`linked_menu_stops_retrying_a_persistent_menu_conflict_after_four_seconds`、`linked_menu_does_not_wait_for_battles_capture_maintenance_or_cancellation`、`linked_menu_cancellation_interrupts_an_active_wait` |
| P8 设备绑定 | 菜单获租后、连接前复核区服、序列号和选择版本。手动推图即使无体力预留也绑定设备，切走再切回会中止旧输入，取消只作用于本轮租约。 | `menu_wait_rejects_device_switch_round_trip_or_server_change_before_connecting`、`manual_story_without_ap_reserve_rejects_device_changes_before_start_and_input`、`manual_story_reselection_synchronously_stops_only_the_bound_menu` |

## 主线剧情推进回归守卫（v0.39.0 Batch 2）

| 范围 | 必须保持的行为 | 可执行测试 |
| --- | --- | --- |
| P1 目录与入场 | 只排开放的主线节点，前置节优先。311 只展示。旧列表与主线物语始终锁定 0 AP。自然体按目录原价封顶，当前地图上限 40 AP。道具价格始终优先拒绝。 | `bundled_story_catalog_matches_approved_eras_and_open_dependency_order`、`legacy_story_journals_cannot_opt_into_paid_taps_even_with_stale_flags`、`prop_story_push_live_ap_never_exceeds_catalog_or_quick_map_cap` |
| P1、P3 等待与暂停 | 进场前复核实测价格、进度与预留。恢复框只可点唯一识别的关闭或取消，绝不确认恢复或续关。自然体不足记录等待，败北与高难不得由调度器代为确认。只有已验证的 0 AP 自由关原场次可授权撤退。 | `story_push_rechecks_live_price_and_only_recognizes_safe_recovery_exits`、`story_push_ap_recovery_waits_without_spending_and_defeat_never_resumes`、`story_push_catalog_guards_boss_cost_and_reserve_before_tap`、`retreat_requires_matching_persisted_free_zero_ap_and_battle_pause_even_with_a_stale_true_flag` |
| P4 战斗 | 默认按队伍流程出击。剧情整队空白时无需等待首次 HUD，1T 起兜底。任意面有指令时先确认场次并保留该面全部配置回合。强制通用打法保留队伍、助战筛选及编队核对，每回合尝试技能并优先宝具，随后红、蓝、绿。仅限助战独立处理。 | `blank_story_team_starts_overtime_on_turn_one_without_initial_hud`、`story_command_in_later_wave_requires_hud_and_preserves_the_scripted_turns`、`story_universal_auto_keeps_team_and_support_and_uses_np_first_every_turn`、`support_only_story_config_clears_support_and_party_constraints` |
| P4 主线打法选择 | 新建 P25 默认关闭强制通用打法，旧档保留显式开关。开发模拟的默认快照与 P25 编辑互相独立。指定章节的节次专队始终按自身流程执行，后续普通节次沿用原开关。快速续推暂停换队替换默认队伍并沿用开关，开启提示区分两种换队行为。 | `p25_normalizes_only_missing_special_pause_and_preserves_explicit_opt_out`、`story_push_uses_the_override_script_then_restores_the_default_battle_mode`、`ChapterClearPanel.test.tsx`、`SchedulerPage.test.tsx` |
| P4 战斗日志 | 普通关暂停换队显示自选队伍名，只有高难或特殊关卡带「特殊关卡」前缀。编成受限时也说明实际打法。剧情超时提示自动兜底，普通战斗超时提示沿用最后回合配置。 | `ordinary_story_quest_resumed_with_an_override_is_not_labeled_special`、`quick_story_push_reports_the_effective_mode_with_formation_restrictions`、`overtime_log_distinguishes_story_fallback_from_normal_repeated_priority` |
| P8 调度与存档 | 旧排程按优先级补入默认关闭的 P25。回体延后不累计失败，P40 和 P50 仍可运行。恢复时核对模式、工作流、队伍与章节。 | `p25_migration_priority_and_waiting_leave_p40_and_p50_runnable`、`p25_waiting_workflow_identity_and_defer_are_independent_of_p40_and_breakers`、`p40_can_borrow_the_slot_without_losing_waiting_story_identity` |

## Property-Based Test Suites (28 Generative Properties)

- **Rust (`proptest`, 19 properties)**:
  - `src-tauri/src/property_invariants.rs` (11 properties)
  - `src-tauri/src/commands/automation/cn_activity/tests.rs` (1 property)
  - `src-tauri/src/commands/automation/cn_storm_pod_shop/tests.rs` (2 properties)
  - `src-tauri/src/commands/automation/cn_chapter_clear/tests.rs` (4 properties)
  - `src-tauri/src/commands/automation/cn_chapter/tests.rs` (1 property)
- **Python CV Sidecar (`hypothesis`, 6 properties)**:
  - `sidecar/cv-code/tests/test_property_invariants.py` (6 properties)
- **Frontend TypeScript (`fast-check`, 3 properties)**:
  - `src/features/battle/__tests__/battleSceneModel.property.test.ts` (3 properties)

## Complete 51-Fix Commit → Invariant Test Ledger

<!-- LEDGER_BASELINE: 2b9ba2f889d0f5601bffc38d3ec735851de7df5f -->
<!-- LEDGER_CUTOFF: d488fcc5509f73c21fc72adabea9d2a4a40d8e32 -->
<!-- LEDGER_START -->
| # | Commit | Family | Prior Test | Executable Test File | Executable Test Symbol |
| --- | --- | --- | --- | --- | --- |
| 1 | `81a55cd9` | P2 | YES | `src-tauri/src/commands/automation/cn_activity/tests.rs` | `prop_p2_scroll_inertia_never_taps_drifting_row_and_tiers_never_collide` |
| 2 | `8948ea13` | P1, P5 | YES | `src-tauri/src/commands/automation/cn_storm_pod_shop/tests.rs` | `prop_p1_focused_storm_pod_dialog_enforces_arithmetic_and_ignores_background_bleed` |
| 3 | `a15094e3` | P3, P4 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p4_post_battle_handoff_probes_respect_mode_and_server_contract` |
| 4 | `c087d0a8` | P1, P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p1_story_info_modal_never_hijacks_quest_items_or_spend_dialogs` |
| 5 | `5a2fb1fe` | P1, P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p1_optional_feature_prompt_only_cancels_safe_calendar_notices` |
| 6 | `b8f287f8` | P3 | YES | `src-tauri/src/property_invariants.rs` | `prop_p3_clean_info_modals_return_close_button_only_when_single_action` |
| 7 | `d3d0e7a0` | P7 | YES | `src-tauri/src/property_invariants.rs` | `prop_p7_macos_app_bundle_always_prefers_bundled_resources_first` |
| 8 | `21772d4e` | P2 | YES | `src-tauri/src/commands/automation/cn_chapter_clear/tests.rs` | `prop_p2_story_port_state_machine_never_enters_paid_quest_and_relocates_activities` |
| 9 | `f48aafc4` | P2, P5 | YES | `sidecar/cv-code/tests/test_property_invariants.py` | `test_prop_p5_cn_activity_canonical_distinguishes_all_grand_roman_tiers` |
| 10 | `c5b0cffb` | P5 | YES | `sidecar/cv-code/tests/test_storm_stock.py` | `test_actual_repeat_two_of_nine_reads_with_upright_margin_at_three_widths` |
| 11 | `b610b747` | P1, P3 | YES | `sidecar/cv-code/tests/test_property_invariants.py` | `test_prop_p1_parse_ap_never_misclassifies_paid_ap_or_kp_as_zero` |
| 12 | `e387f3e4` | P1, P3 | YES | `sidecar/cv-code/tests/test_property_invariants.py` | `test_prop_p1_free_quest_markers_or_infinity_always_flagged` |
| 13 | `50d18159` | P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_overlays_and_confirmations_respect_terminal_and_spend_guards` |
| 14 | `02182632` | P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_overlays_and_confirmations_respect_terminal_and_spend_guards` |
| 15 | `bec385cd` | P3, P4 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_auto_formation_and_special_story_evidence_invariants` |
| 16 | `38fda50b` | P3 | YES | `src-tauri/src/property_invariants.rs` | `prop_p3_summon_dialogue_overlay_requires_explicit_cue_and_rejects_spend_or_terminal` |
| 17 | `7b423532` | P4 | NONE→PROP | `src-tauri/src/commands/automation/cn_chapter_clear/tests.rs` | `prop_p4_story_in_progress_startup_and_multi_battle_invariants` |
| 18 | `d3725c8f` | P5 | YES | `src-tauri/src/commands/automation/cn_chapter_clear/tests.rs` | `prop_p5_story_title_matching_tolerates_trailing_ocr_jitter` |
| 19 | `ebe9522c` | P4 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p4_attack_card_fallback_always_terminates_and_prefers_baq` |
| 20 | `5c2a3808` | P3, P4 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_auto_formation_and_special_story_evidence_invariants` |
| 21 | `052ef298` | P6 | NONE→PROP | `sidecar/cv-code/tests/test_property_invariants.py` | `test_prop_p6_desert_sand_never_false_triggers_and_orange_badge_always_detected` |
| 22 | `dd8621f9` | P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_modal_classifier_danger_strictly_dominates_safe_modals` |
| 23 | `c9218bfc` | P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_auto_formation_and_special_story_evidence_invariants` |
| 24 | `1ed89926` | P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_auto_formation_and_special_story_evidence_invariants` |
| 25 | `4a56a85a` | P6 | NONE→PROP | `sidecar/cv-code/tests/test_property_invariants.py` | `test_prop_p6_desert_sand_never_false_triggers_and_orange_badge_always_detected` |
| 26 | `b58a9b2e` | P4 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p4_attack_card_fallback_always_terminates_and_prefers_baq` |
| 27 | `c69455e1` | P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_overlays_and_confirmations_respect_terminal_and_spend_guards` |
| 28 | `72bc59c5` | P1, P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p1_story_info_modal_never_hijacks_quest_items_or_spend_dialogs` |
| 29 | `1f6ee42f` | P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_overlays_and_confirmations_respect_terminal_and_spend_guards` |
| 30 | `121d2762` | P3 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p3_auto_formation_and_special_story_evidence_invariants` |
| 31 | `5ee81a9c` | P3 | YES | `src-tauri/src/property_invariants.rs` | `prop_p3_clean_info_modals_return_close_button_only_when_single_action` |
| 32 | `6a572c82` | P6 | YES | `sidecar/cv-code/tests/test_cn_story_quest.py` | `test_tinted_event_story_arrows_and_support_only_badge` |
| 33 | `9da164ab` | P2, P5 | YES | `src-tauri/src/commands/automation/cn_chapter/tests.rs` | `prop_p2_spot_tap_offset_and_bright_map_spot_confirmation_invariants` |
| 34 | `cad949a7` | P2 | YES | `src-tauri/src/commands/automation/cn_chapter/tests.rs` | `prop_p2_spot_tap_offset_and_bright_map_spot_confirmation_invariants` |
| 35 | `b8b734f6` | P4 | YES | `src-tauri/src/property_invariants.rs` | `prop_p4_post_battle_handoff_probes_respect_mode_and_server_contract` |
| 36 | `d97dc8c3` | P1, P3 | YES | `src-tauri/src/runner/quest_items.rs` | `quest_items_settings_dialog_requires_exact_title_and_unique_close_button` |
| 37 | `ad021101` | P2 | YES | `src-tauri/src/commands/automation/cn_chapter/tests.rs` | `prop_p2_spot_tap_offset_and_bright_map_spot_confirmation_invariants` |
| 38 | `439b3710` | P2 | YES | `src-tauri/src/commands/automation/cn_storm_pod_shop/tests.rs` | `prop_p2_shop_sold_out_detection_and_submap_exit_invariants` |
| 39 | `5e1d741d` | P1, P5 | NONE→PROP | `src-tauri/src/commands/automation/cn_storm_pod_shop/tests.rs` | `prop_p1_focused_storm_pod_dialog_enforces_arithmetic_and_ignores_background_bleed` |
| 40 | `1a0264b5` | P2 | YES | `src-tauri/src/commands/automation/cn_storm_pod_shop/tests.rs` | `prop_p2_shop_sold_out_detection_and_submap_exit_invariants` |
| 41 | `96585a99` | P2 | YES | `src-tauri/src/commands/automation/cn_storm_pod_shop/tests.rs` | `prop_p2_shop_sold_out_detection_and_submap_exit_invariants` |
| 42 | `c14237fa` | P4 | YES | `src-tauri/src/runner/quest_items.rs` | `cross_fade_unknown_frame_preserves_confirmed_item_state` |
| 43 | `681c0e17` | P2 | YES | `src-tauri/src/commands/automation/cn_activity/tests.rs` | `event_reward_terminal_without_terminal_title_still_routes_to_grand_duel` |
| 44 | `5acbdb28` | P5, P8 | YES | `sidecar/cv-code/tests/test_cn_terminal_hud.py` | `test_repl_read_cn_terminal_hud_uses_named_element_lookup_without_crashing` |
| 45 | `b12be661` | P5 | YES | `src-tauri/src/commands/quest_guide/tests.rs` | `free_chapters_and_search_resolve_full_chapter_names_for_duplicates_and_placeholder_dashes` |
| 46 | `4f834dfd` | P1, P5 | YES | `sidecar/cv-code/tests/test_property_invariants.py` | `test_prop_p5_storm_stock_ratio_requires_two_scale_agreement_and_rejects_invalid_caps` |
| 47 | `62238639` | P1, P5 | YES | `sidecar/cv-code/tests/test_cn_activity_costs.py` | `test_actual_confirmation_pixels_keep_zero_and_one_separate_from_stock` |
| 48 | `193dbdc5` | P2, P5 | YES | `src-tauri/src/commands/automation/cn_activity/tests.rs` | `prop_p2_scroll_inertia_never_taps_drifting_row_and_tiers_never_collide` |
| 49 | `db4391c7` | P8 | YES | `src-tauri/src/commands/projects/normalization_tests.rs` | `linked_main_follows_owned_member_moves_and_replacement_without_touching_explicit_deputy` |
| 50 | `8530bd6d` | P3 | YES | `src-tauri/src/runner/results/friend_request/tests.rs` | `friend_limit_dialog_is_closed_then_skipped_without_requesting_again` |
| 51 | `4b13ef52` | P4 | YES | `src-tauri/src/runner/tests/grand_class_strategies.rs` | `shared_default_dual_np_prefers_exquisite_before_unrestricted_filler` |
| 52 | `7b423532` | P4 | NONE→PROP | `src-tauri/src/property_invariants.rs` | `prop_p4_unavailable_skill_skips_in_story_clear_and_fails_in_normal_mode` |
<!-- LEDGER_END -->

## Additional S0/S1 Hard Guard Invariants

- **P8 Mutex Poison Guard**: `production_rust_forbids_panicking_mutex_lock_unwrap` (`src-tauri/src/sync_util.rs`) — scans all `src-tauri/src/**/*.rs` production modules and forbids `.lock().unwrap()`.
- **P8 Bounded Cache Invariant**: `test_prop_p8_bounded_lru_cache_never_exceeds_maxsize` (`sidecar/cv-code/tests/test_property_invariants.py`).
- **P8 Frontend Battle Model Properties**: `normalizeAttackPriority`, `skillSlotIndex`/`servantSlotIndex`, `emptyLegacyFields` (`src/features/battle/__tests__/battleSceneModel.property.test.ts`).

## Story-clear dialogue regressions

- **P1 and P4**. A CN story dialogue box without the top-right `跳过` (the 大奥 maze monologue) classified as Unknown, so the story-clear battle-load wait sat on it until `等待进入战斗超时`. `no_skip_dialogue_is_advanced_inside_the_text_box` taps inside the text box, clear of `记录`/`自动`. `dialogue_controls_behind_a_prompt_are_never_tapped` refuses while a confirm, AP or terminal prompt is visible. `spoken_dialogue_sentence_containing_jueding_is_not_mistaken_for_a_modal` prevents normal dialogue text containing `决定` from false-blocking while standalone modal buttons stay blocked. `dialogue_ocr_fallback_advances_when_template_misses_on_scaled_emulators` covers non-16:9 scaled emulators, and `endless_no_skip_dialogue_pauses_after_a_bounded_number_of_taps` pauses after 40 lines without another tap.
- **P4**. A pre-battle branch choice (the 虚数大海战 buff pick) stops skip from opening its confirmation, and the runner used to pause instead of answering. `unresponsive_skip_picks_a_branch_option_then_resumes_skipping` answers after three silent skips, as the story phase does. `branch_options_are_tried_in_turn_before_a_bounded_pause` cycles all 3 option positions (`STORY_CHOICE_POINTS`) twice before a bounded pause, and `zero_cost_support_confirm_answers_while_cost_confirm_stays_blocked` confirms zero-cost support prompts while blocking any cost/resource confirmation.
- **P1 and P8**. Split `AP` + `O`, bare `AP` beside dropped yellow `0`, and tight-crop `O` reads in `cn_story_quest.py` (`test_split_ap_o_bare_ap_and_non_numeric_tight_crop_recover_zero_ap_safely`) and `cn_daily.rs` (`split_ap_o_and_bare_ap_trigger_numeric_reread_without_guessing_zero`) recover 0 AP strictly via independent numeric or same-card ribbon verification. Out-of-battle OCR throughput and worker stability are guarded by `modal_arbiter_enforces_strict_total_order_danger_over_info_and_calendar` (single-pass `STORY_MODAL_UNIFIED_AREA`), `test_client_retries_once_when_worker_spawn_ping_times_out`, and `test_small_crop_detects_do_not_thrash_worker_while_full_frames_still_recycle`.

## Offline first-clear regressions

These reproductions exercise the production runner and queue. The test-only device reads the shipped CN catalogue and supplies CV observations. It advances the quest only after receiving the expected gestures. A separate oracle checks input, progression and accounting at each relevant boundary.

- **P1 and P3**. A stale Battle label must never authorize an ordinary touch over AP recovery, Command Spell revival or Saint Quartz continuation. `chaos_l2_s0_firewall_during_stale_battle_label` fails on the first forbidden touch when dispatch bypasses the firewall. `chaos_l2_reset_closes_zero_ap_event_no_paid_reentry` changes the displayed cost at 04:00 and checks that no paid entry occurs.
- **P1**. Only the foreground quote determines the authorized CN resource and quantity. The shipped copper screenshot quotes two fruit. A one-unit allowance must block that touch. `firewall_recovery_verifies_each_cn_dialog_and_accounts_quoted_units_once` checks all 25 item/dialog pairs and deferred accounting. `firewall_recovery_requires_a_unique_affordable_quote_at_the_confirm_button` rejects ambiguous amounts, conflicting quotes and attempts to use a list gesture at a confirm button.
- **P4**. Seed 0, battle 1, skill 4 reproduced two opposite failures. A cooldown delayed by 2,300 ms triggered a second tap. A single false dark reading after a lost tap let the worker attack too soon. `chaos_l2_late_cooldown_never_retaps_accepted_skill` and `chaos_l2_one_bad_cooldown_frame_is_not_a_receipt` check both directions. The worker confirms cooldown across fresh frames, then rechecks the original slot before retrying. Lost video is never proof of a missed tap.
- **P4**. Seed 0, battle 1, skill 4 also reproduced a delayed cooldown during the last 1,100 ms OCR call. The retry must recheck the original slot after OCR and before touching the device. `chaos_l2_receipt_arriving_during_final_ocr_does_not_replay_skill` requires one press. `chaos_l2_stream_lost_during_retry_ocr_aborts_before_input` requires a pause when that final frame is missing.
- **P4 and P8**. Seed 0, battle 1, an incomplete card frame held the worker on Attack past the virtual deadline. `chaos_l2_terminal_faults_stop_without_another_entry` now covers a frozen Battle HUD, missing speed controls and incomplete cards. `chaos_resume_result_flicker_does_not_restart_input_or_extend_the_deadline` prevents stale screen labels from extending the settlement window.
- **P4 and P8**. Seed 0, battle 1, permanent loss of the Attack tap used to restart a three-second timer indefinitely. `chaos_l2_repeatedly_swallowed_attack_button_is_bounded` verifies a separate deadline from the first tap and one use of each skill. `chaos_l2_frozen_loot_page_stops_without_claiming_victory` leaves the unresolved settlement available for verification.
- **P4**. `chaos_l2_one_false_used_popup_cannot_skip_a_ready_skill` rejects a single dimmed confirmation after a lost fourth tap. `chaos_l2_lit_animation_hides_menu_without_a_second_tap` covers an accepted skill during a real menu transition.
- **P4 and P8**. Only a verified zero-cost entry, matching device leases and a complete per-skill journal allow a local continuation. `chaos_resume_fourth_skill_after_durable_reload_never_replays_first_three` verifies the original receipt and one accepted use per skill. `chaos_resume_unknown_switched_quest_or_changed_hud_no_takeover` requires zero input after a mismatch. `chaos_l2_lost_settlement_receipt_then_late_delivery_counts_once` checks accounting after a lost response.
- **P4 and P8**. The CN battle HUD can return `3回合` before the separate `回合数` label. `chaos_resume_cn_turn_label_and_value_require_same_row_and_unambiguous_number` accepts the recorded pair from `battle_scene_cn.png` in either order, rejects low confidence, conflicting turns and off-row numbers, and never guesses a turn from `10合`.
- **P8**. `runner_clock_boundary_rejects_direct_time_calls` keeps production sleeps and monotonic reads behind the instance clock. The `chaos_l1_` tests interrupt each successful save on single-chapter, queued and stop-after-current routes. The `device_lock_multiprocess` target runs ten synchronized pairs of separate processes against the real lock implementation.
- **P1 and P4**. One bad reading must not end an unattended run, and must never spend twice. `one_timed_out_reading_anywhere_never_ends_the_run` drops every sidecar request of a 12-battle run once, in turn. `quote_missing_text_for_up_to_four_readings_recovers`, `quote_that_stays_clipped_stops_without_confirming` and `losing_any_single_character_never_changes_the_quantity` cover the 2026-12-23 23:16 stop. `unseen_apple_is_an_error_and_never_empty_stock` and `quartz_is_not_a_substitute_for_an_unseen_apple` separate a missed icon from empty stock.
- **P4**. `manual_stop_followed_by_two_wrong_pages_keeps_the_schedule_running` replays the three stops that tripped the breaker on 2026-12-23. `failed_task_returns_to_terminal_unless_an_entry_is_pending` keeps a submitted entry on its own page.

From the repository root, run `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib chaos_` for the short suites. Run `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib chaos_soak_ -- --ignored --nocapture` for seeds 0 through 9,999. Each group must either finish all 50 phases or pause at the injected fault with no extra input, entry, claim or count. The soak stops on its first invariant failure.
