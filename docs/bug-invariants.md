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

## Property-Based Test Suites (27 Generative Properties)

- **Rust (`proptest`, 18 properties)**:
  - `src-tauri/src/property_invariants.rs` (11 properties)
  - `src-tauri/src/commands/automation/cn_activity/tests.rs` (1 property)
  - `src-tauri/src/commands/automation/cn_storm_pod_shop/tests.rs` (2 properties)
  - `src-tauri/src/commands/automation/cn_chapter_clear/tests.rs` (3 properties)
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

From the repository root, run `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib chaos_` for the short suites. Run `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib chaos_soak_ -- --ignored --nocapture` for seeds 0 through 9,999. Each group must either finish all 50 phases or pause at the injected fault with no extra input, entry, claim or count. The soak stops on its first invariant failure.
