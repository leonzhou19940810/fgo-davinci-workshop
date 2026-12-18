//! Cross-module property-based invariant tests (`proptest`) encoding the
//! bug-fix history of `codex/local-development` into executable mathematical
//! contracts. Every property uses bounded case counts (`64`) so `cargo test`
//! stays fast while exploring thousands of adversarial combinations.

use crate::runner::{
    allow_missing_card_owner_fallback, chapter_clear_returned_to_map_probe,
    chapter_clear_reward_probe, check_cn_dangerous_resource_screen, classify_cn_story_modal,
    cn_reward_continue_ocr_point, command_card_preference_order, decide_unavailable_skill_action,
    detect_cn_tutorial_forward_button, fill_remaining, has_cn_special_story_formation_evidence,
    is_cn_no_skip_dialogue_overlay, is_cn_story_start_confirm_body, is_cn_summon_dialogue_overlay,
    story_abort_quest_confirm_yes_button, story_auto_formation_apply_button,
    story_auto_formation_confirm_button, story_clear_post_battle_handoff,
    story_clear_returned_to_list_probe, story_info_modal_close_button,
    story_optional_feature_prompt_cancel_button, CnStoryModalVerdict, Pick, SkillUnavailableAction,
};
use crate::screen::{CommandCardMatch, NormRect, OcrFragment, Screen};
use crate::Server;
use proptest::prelude::*;
use std::collections::HashSet;

fn frag(text: &str, x: f64, y: f64, w: f64, h: f64, conf: f64) -> OcrFragment {
    OcrFragment {
        text: text.to_string(),
        region: NormRect { x, y, w, h },
        ocr_confidence: conf,
    }
}

fn make_card(slot: u32, suit: &str, servant_id: Option<u32>, crit: Option<u32>) -> CommandCardMatch {
    CommandCardMatch {
        slot,
        x: 0.1 + slot as f64 * 0.2,
        y: 0.72,
        card_region: NormRect {
            x: 0.05 + slot as f64 * 0.18,
            y: 0.55,
            w: 0.16,
            h: 0.32,
        },
        face_region: NormRect {
            x: 0.06 + slot as f64 * 0.18,
            y: 0.58,
            w: 0.14,
            h: 0.16,
        },
        crit_digit_regions: None,
        crit_digit_reads: None,
        suit: Some(suit.to_string()),
        icon_score: Some(0.95),
        icon_region: None,
        servant_id,
        is_support: false,
        is_stunned: false,
        ascension: None,
        face_score: servant_id.map(|_| 0.90),
        crit_chance: crit,
        support_icon_score: None,
        support_icon_region: None,
        command_code: None,
    }
}

fn danger_word_strategy() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        Just("AP恢复"),
        Just("行动力回复"),
        Just("黄金果实"),
        Just("使用圣晶石"),
        Just("使用令咒"),
        Just("续关"),
        Just("撤退"),
        Just("购买"),
        Just("消费"),
        Just("道具自动使用设定"),
        Just("自动使用设定"),
    ]
}

fn safe_info_title_strategy() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        Just("编成限制"),
        Just("编制限制"),
        Just("编成条件"),
        Just("攻略提示"),
        Just("战斗提示"),
        Just("关卡提示"),
        Just("领取结果"),
        Just("报酬领取结果"),
        Just("新地点开放"),
    ]
}

fn screen_strategy() -> impl Strategy<Value = Screen> {
    prop_oneof![
        Just(Screen::Unknown),
        Just(Screen::Battle),
        Just(Screen::Attack),
        Just(Screen::SupportSelect),
        Just(Screen::TeamConfirm),
        Just(Screen::TeamChange),
        Just(Screen::BattleResultBond),
        Just(Screen::BattleResultExp),
        Just(Screen::BattleResultLoot),
        Just(Screen::BattleResultContinue),
        Just(Screen::BattleResultFriendRequest),
        Just(Screen::APRecovery),
        Just(Screen::InterludeStory),
        Just(Screen::InterludeList),
        Just(Screen::InterludeMap),
        Just(Screen::InterludeCompletion),
        Just(Screen::RankUpQuest),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// P1/P3 (c087d0a8, b8f287f8, dd8621f9, 5ee81a9c, 72bc59c5, 121d2762):
    /// `story_info_modal_close_button` must NEVER hijack `道具自动使用设定` or
    /// any AP/revive/spend modal, regardless of surrounding noise or button placement.
    #[test]
    fn prop_p1_story_info_modal_never_hijacks_quest_items_or_spend_dialogs(
        danger in danger_word_strategy(),
        prefix in "[\\p{Han}a-zA-Z0-9]{0,6}",
        suffix in "[\\p{Han}a-zA-Z0-9]{0,6}",
        btn_x in 0.42f64..0.52f64,
        btn_y in 0.74f64..0.84f64,
        conf in 0.92f64..0.999f64,
    ) {
        let title_text = format!("{prefix}{danger}{suffix}");
        let titles = vec![frag(&title_text, 0.36, 0.12, 0.28, 0.06, conf)];
        let buttons = vec![frag("关闭", btn_x, btn_y, 0.08, 0.06, conf)];
        prop_assert!(
            story_info_modal_close_button(&titles, &buttons).is_none(),
            "danger/quest-items modal must never be dismissed by story_info_modal_close_button: {title_text}"
        );
    }

    /// P3 (dd8621f9, b8f287f8, 5ee81a9c):
    /// Clean informational modals (`编成限制`, `攻略提示`, read-only `领取结果`)
    /// with a single centered `关闭` button MUST return a close tap point inside
    /// the centered button box; adding a second action button suppresses auto-close.
    #[test]
    fn prop_p3_clean_info_modals_return_close_button_only_when_single_action(
        title in safe_info_title_strategy(),
        btn_x in 0.43f64..0.51f64,
        btn_y in 0.75f64..0.83f64,
        conf in 0.93f64..0.999f64,
        second_action in prop_oneof![Just("决定"), Just("确定"), Just("确认"), Just("开始"), Just("开启")],
        second_x in prop_oneof![Just(0.56f64), Just(0.62f64)],
    ) {
        let titles = vec![frag(title, 0.40, 0.12, 0.20, 0.06, conf)];
        let single_btn = vec![frag("关闭", btn_x, btn_y, 0.08, 0.06, conf)];
        let pt = story_info_modal_close_button(&titles, &single_btn);
        prop_assert!(pt.is_some(), "clean safe modal '{title}' should be dismissible");

        let dual_btn = vec![
            frag("关闭", 0.36, btn_y, 0.08, 0.06, conf),
            frag(second_action, second_x, btn_y, 0.08, 0.06, conf),
        ];
        prop_assert!(
            story_info_modal_close_button(&titles, &dual_btn).is_none(),
            "dual-action modal ({title} + {second_action} at x={second_x}) must never be treated as single-close info"
        );
    }

    /// P1/P3 (5a2fb1fe):
    /// `story_optional_feature_prompt_cancel_button` ONLY cancels calendar reminder
    /// prompts via the left `取消` button and NEVER fires when any spend/defeat word
    /// appears or when `取消` is missing.
    #[test]
    fn prop_p1_optional_feature_prompt_only_cancels_safe_calendar_notices(
        danger in danger_word_strategy(),
        conf in 0.93f64..0.999f64,
        has_danger in any::<bool>(),
    ) {
        let mut titles = vec![frag("日历提醒订阅功能已实装", 0.30, 0.14, 0.40, 0.06, conf)];
        if has_danger {
            titles.push(frag(danger, 0.30, 0.40, 0.30, 0.06, conf));
        }
        let left_buttons = vec![frag("取消", 0.30, 0.78, 0.10, 0.06, conf)];
        let result = story_optional_feature_prompt_cancel_button(&titles, &left_buttons);
        if has_danger {
            prop_assert!(result.is_none(), "danger word '{danger}' must block calendar cancel");
        } else {
            prop_assert!(result.is_some(), "clean calendar subscription notice should return left 取消");
        }
    }

    /// P3 (a15094e3, dd8621f9, e387f3e4, b610b747):
    /// Total-order modal arbitration: explicit AP recovery or revive prompts ALWAYS
    /// produce `DangerousPrompt` even if a `攻略提示` header and `关闭` button are
    /// simultaneously present; conversely, clean `攻略提示` containing gimmick wording
    /// (`视为败北`) resolves to `SafeStrategyTipClose`.
    #[test]
    fn prop_p3_modal_classifier_danger_strictly_dominates_safe_modals(
        explicit_danger in prop_oneof![
            Just("行动力回复"),
            Just("AP恢复"),
            Just("使用令咒"),
            Just("使用圣晶石"),
            Just("是否续关"),
            Just("是否继续战斗"),
        ],
        gimmick_word in prop_oneof![Just("视为败北"), Just("特殊机制"), Just("全员登场")],
        conf in 0.93f64..0.999f64,
    ) {
        let titles = vec![frag("攻略提示", 0.42, 0.11, 0.16, 0.05, conf)];
        let buttons = vec![frag("关闭", 0.46, 0.80, 0.08, 0.06, conf)];

        let dangerous_body = vec![frag(explicit_danger, 0.30, 0.35, 0.40, 0.08, conf)];
        prop_assert_eq!(
            classify_cn_story_modal(&dangerous_body, &titles, &buttons),
            CnStoryModalVerdict::DangerousPrompt
        );
        prop_assert!(
            check_cn_dangerous_resource_screen(Some(Screen::Unknown), &dangerous_body).is_err()
        );
        prop_assert!(
            check_cn_dangerous_resource_screen(Some(Screen::APRecovery), &[]).is_err()
        );

        let safe_gimmick_body = vec![frag(&format!("回合结束时{gimmick_word}"), 0.25, 0.40, 0.50, 0.08, conf)];
        prop_assert!(matches!(
            classify_cn_story_modal(&safe_gimmick_body, &titles, &buttons),
            CnStoryModalVerdict::SafeStrategyTipClose(_)
        ));
    }

    /// P3 (50d18159, 02182632, c69455e1, 1f6ee42f, a15094e3):
    /// Multi-page tutorial `前进`, no-skip dialogue overlays, zero-cost `关卡中断`,
    /// pure-story `任务开始`, and `请点击游戏界面` continue prompts obey strict
    /// terminal/danger suppression guards.
    #[test]
    fn prop_p3_overlays_and_confirmations_respect_terminal_and_spend_guards(
        terminal_visible in any::<bool>(),
        spend_word in prop_oneof![Just("消耗AP"), Just("圣晶石"), Just("令咒"), Just("购买")],
        conf in 0.93f64..0.999f64,
    ) {
        let forward_frags = vec![frag("前进", 0.74, 0.82, 0.10, 0.07, conf)];
        let fwd = detect_cn_tutorial_forward_button(&forward_frags, terminal_visible);
        if terminal_visible {
            prop_assert!(fwd.is_none(), "terminal menu must suppress tutorial 前进");
        } else {
            prop_assert!(fwd.is_some());
        }

        let control_frags = vec![
            frag("剧情记录", 0.60, 0.04, 0.08, 0.05, conf),
            frag("自动播放", 0.72, 0.04, 0.08, 0.05, conf),
        ];
        prop_assert_eq!(
            is_cn_no_skip_dialogue_overlay(&control_frags, &[], terminal_visible),
            !terminal_visible
        );

        let abort_body_clean = vec![
            frag("关卡中断", 0.36, 0.20, 0.28, 0.06, conf),
            frag("将返回关卡选择界面", 0.30, 0.42, 0.40, 0.06, conf),
        ];
        let abort_body_dirty = vec![
            frag("关卡中断", 0.36, 0.20, 0.28, 0.06, conf),
            frag("将返回关卡选择界面", 0.30, 0.42, 0.40, 0.06, conf),
            frag(spend_word, 0.30, 0.50, 0.30, 0.06, conf),
        ];
        let yes_btn = vec![frag("是", 0.62, 0.76, 0.08, 0.06, conf)];
        prop_assert!(story_abort_quest_confirm_yes_button(&abort_body_clean, &yes_btn).is_some());
        if matches!(spend_word, "圣晶石" | "令咒") {
            prop_assert!(story_abort_quest_confirm_yes_button(&abort_body_dirty, &yes_btn).is_none());
        }

        let pure_story_body = vec![frag("是否开始关卡？", 0.30, 0.42, 0.40, 0.06, conf)];
        prop_assert!(is_cn_story_start_confirm_body(&pure_story_body));
        let paid_story_body = vec![
            frag("是否开始关卡？", 0.30, 0.42, 0.40, 0.06, conf),
            frag("消耗40AP", 0.30, 0.50, 0.20, 0.06, conf),
        ];
        prop_assert!(!is_cn_story_start_confirm_body(&paid_story_body));

        let reward_clean = vec![frag("请点击游戏界面", 0.40, 0.88, 0.20, 0.05, conf)];
        prop_assert!(cn_reward_continue_ocr_point(&reward_clean).is_some());
        let reward_danger = vec![
            frag("请点击游戏界面", 0.40, 0.88, 0.20, 0.05, conf),
            frag("使用圣晶石", 0.40, 0.84, 0.20, 0.05, conf),
        ];
        prop_assert!(cn_reward_continue_ocr_point(&reward_danger).is_none());
    }

    #[test]
    fn prop_support_only_confirms_never_accept_spend_or_deployment_errors(
        phrase in prop::sample::select(vec![
            "只有选中的支援角色可出击", "只有选中的支援从者可出击",
            "只有选中的助战角色可出击", "只有选中的助战从者可出击",
            "仅限所选支援", "仅限选中的支援", "仅限所选助战", "仅限选中的助战",
            "仅可使用所选支援", "只能使用所选支援", "仅限支援角色出击", "仅限助战可出击",
        ]),
        danger in prop::sample::select(vec![
            "消耗", "AP", "圣晶石", "令咒", "苹果", "果实", "败北", "撤退", "恢复", "购买",
            "消费", "无法出击", "出击不可", "编成不足", "人数不足", "道具自动使用", "续关",
        ]),
        confidence in 0.30f64..1.0,
    ) {
        let mut rows = vec![frag(phrase, 0.3, 0.4, 0.4, 0.04, 0.95)];
        prop_assert!(crate::runner::is_cn_story_support_only_confirm_body(&rows));
        let split = danger.chars().next().unwrap().len_utf8();
        rows.push(frag(&danger[split..], 0.4, 0.5, 0.1, 0.04, confidence));
        rows.push(frag(&danger[..split], 0.3, 0.5, 0.1, 0.04, confidence));
        prop_assert!(!crate::runner::is_cn_story_support_only_confirm_body(&rows));
    }

    /// P3/P4 (bec385cd, c9218bfc, 1ed89926, 5c2a3808, 121d2762):
    /// Auto-formation dialogs and special story formation detection consistently
    /// identify restricted parties and never match spend modals.
    #[test]
    fn prop_p3_auto_formation_and_special_story_evidence_invariants(
        marker in prop_oneof![
            Just("仅限先发"),
            Just("出击成员固定"),
            Just("固定编成"),
            Just("特殊编成"),
            Just("只有助战"),
            Just("仅限助战"),
            Just("限定3骑出击"),
            Just("无法出击"),
            Just("出击不可"),
        ],
        danger in prop_oneof![Just("购买"), Just("AP恢复"), Just("使用圣晶石")],
        conf in 0.92f64..0.999f64,
    ) {
        let header = vec![frag(marker, 0.30, 0.14, 0.30, 0.06, conf)];
        prop_assert!(has_cn_special_story_formation_evidence(&header, &[]));
        let event = vec![frag("战斗开始 期间限定 活动限定", 0.55, 0.45, 0.30, 0.06, conf)];
        prop_assert!(!has_cn_special_story_formation_evidence(&event, &event));
        prop_assert!(has_cn_special_story_formation_evidence(&event, &header));
        prop_assert!(!has_cn_special_story_formation_evidence(&[], &[]));

        let auto_titles = vec![frag("自动编成执行确认", 0.36, 0.14, 0.28, 0.06, conf)];
        let auto_buttons = vec![frag("自动编成", 0.62, 0.78, 0.14, 0.06, conf)];
        prop_assert!(story_auto_formation_confirm_button(&auto_titles, &auto_buttons).is_some());

        let dirty_titles = vec![
            frag("自动编成执行确认", 0.36, 0.14, 0.28, 0.06, conf),
            frag(danger, 0.40, 0.40, 0.20, 0.06, conf),
        ];
        prop_assert!(story_auto_formation_confirm_button(&dirty_titles, &auto_buttons).is_none());

        let apply_headers = vec![frag("编成限制", 0.40, 0.05, 0.20, 0.06, conf)];
        let apply_btns = vec![frag("决定", 0.84, 0.88, 0.12, 0.06, conf)];
        prop_assert!(story_auto_formation_apply_button(&apply_headers, &apply_btns).is_some());
    }

    /// P4 (ebe9522c, b58a9b2e, 7b423532):
    /// For ANY 5-card hand (arbitrary suits, arbitrary servant IDs including
    /// unconfigured backline/support owners, arbitrary crit values):
    /// 1) `allow_missing_card_owner_fallback` always breaks out in story_clear after bounded retries;
    /// 2) `command_card_preference_order` strictly ranks Buster < Arts < Quick when crit mode is off;
    /// 3) `fill_remaining` ALWAYS produces 3 distinct valid slot picks from 0..5.
    #[test]
    fn prop_p4_attack_card_fallback_always_terminates_and_prefers_baq(
        suits in prop::array::uniform5(prop_oneof![Just("b"), Just("a"), Just("q")]),
        owners in prop::array::uniform5(prop::option::of(1u32..500u32)),
        crits in prop::array::uniform5(prop::option::of(0u32..=100u32)),
        prefer_crit in any::<bool>(),
        attempts in 3u32..20u32,
    ) {
        prop_assert!(allow_missing_card_owner_fallback(false, true, attempts));
        prop_assert!(!allow_missing_card_owner_fallback(false, false, attempts));
        prop_assert!(allow_missing_card_owner_fallback(true, false, 0));

        let cards: Vec<CommandCardMatch> = (0..5)
            .map(|i| make_card(i as u32, suits[i], owners[i], crits[i]))
            .collect();

        // Check strict B < A < Q ordering when crit priority is disabled.
        let b_card = make_card(0, "b", None, Some(10));
        let a_card = make_card(1, "a", None, Some(100));
        let q_card = make_card(2, "q", None, Some(100));
        let baq = vec![b_card.clone(), a_card.clone(), q_card.clone()];
        prop_assert!(
            command_card_preference_order(&b_card, &baq, false)
                < command_card_preference_order(&a_card, &baq, false)
        );
        prop_assert!(
            command_card_preference_order(&a_card, &baq, false)
                < command_card_preference_order(&q_card, &baq, false)
        );

        let mut picks: Vec<Pick> = Vec::new();
        let mut used: HashSet<u32> = HashSet::new();
        fill_remaining(&mut picks, &cards, &mut used, prefer_crit);
        prop_assert_eq!(picks.len(), 3, "must always pick 3 cards from any 5-card hand");
        prop_assert_eq!(used.len(), 3, "picked slots must all be distinct");
        prop_assert!(used.iter().all(|&s| s < 5));
    }

    /// P4 (a15094e3, b8b734f6, c14237fa):
    /// Post-battle handoff & return probes NEVER fire when disabled or on non-CN
    /// servers across the entire Cartesian product of Screen pairs.
    #[test]
    fn prop_p4_post_battle_handoff_probes_respect_mode_and_server_contract(
        enabled in any::<bool>(),
        server in prop_oneof![Just(Server::Jp), Just(Server::Cn), Just(Server::Tw)],
        previous in screen_strategy(),
        current in screen_strategy(),
        completed in 0u32..5u32,
    ) {
        let reward = chapter_clear_reward_probe(enabled, server, previous, current, completed);
        let story = story_clear_post_battle_handoff(enabled, server, previous, current, completed);
        let map_ret = chapter_clear_returned_to_map_probe(enabled, server, previous, current, completed);
        let list_ret = story_clear_returned_to_list_probe(enabled, server, previous, current, completed);

        if !enabled || server != Server::Cn {
            prop_assert!(!reward);
            prop_assert!(!story);
            prop_assert!(!map_ret);
            prop_assert!(!list_ret);
        }
        // AP recovery must NEVER be mistaken for post-battle story handoff.
        if current == Screen::APRecovery {
            prop_assert!(!story);
        }
    }

    /// P4 (7b423532):
    /// In CN `story_clear` mode, unavailable skills ALWAYS skip and continue
    /// rather than aborting the whole battle; normal/Grand runs strictly retry
    /// once (when verification is enabled) and otherwise fail the battle.
    #[test]
    fn prop_p4_unavailable_skill_skips_in_story_clear_and_fails_in_normal_mode(
        story_clear in any::<bool>(),
        attempt in 0u32..5u32,
        verify in any::<bool>(),
    ) {
        let action = decide_unavailable_skill_action(story_clear, attempt, verify);
        if story_clear {
            prop_assert_eq!(action, SkillUnavailableAction::SkipAndContinue);
        } else if attempt == 0 && verify {
            prop_assert_eq!(action, SkillUnavailableAction::RetryTap);
        } else {
            prop_assert_eq!(action, SkillUnavailableAction::FailBattle);
        }
    }

    /// P3 (38fda50b):
    /// Welfare servant summon dialogue overlays ONLY advance when `terminalMenu`
    /// is absent, an explicit summon cue + punctuation is present, and zero
    /// forbidden modal/spend keywords appear.
    #[test]
    fn prop_p3_summon_dialogue_overlay_requires_explicit_cue_and_rejects_spend_or_terminal(
        cue in prop_oneof![Just("从者"), Just("响应召唤"), Just("御主"), Just("请多关照")],
        punct in prop_oneof![Just("。"), Just("！"), Just("？")],
        forbidden in prop_oneof![Just("取消"), Just("圣晶石"), Just("令咒"), Just("撤退"), Just("AP")],
        terminal_visible in any::<bool>(),
        inject_forbidden in any::<bool>(),
        conf in 0.90f64..0.999f64,
    ) {
        let mut frags = vec![frag(
            &format!("我是新来的{cue}，以后多多指教{punct}"),
            0.15,
            0.78,
            0.70,
            0.12,
            conf,
        )];
        if inject_forbidden {
            frags.push(frag(forbidden, 0.40, 0.85, 0.12, 0.05, conf));
        }
        let expected = !terminal_visible && !inject_forbidden;
        prop_assert_eq!(is_cn_summon_dialogue_overlay(&frags, terminal_visible), expected);
    }

    /// P7 (d3d0e7a0):
    /// Any path under `*.app/Contents/Resources` ALWAYS puts bundled ADB paths
    /// ahead of any development checkout fallback, preventing macOS TCC prompts.
    #[test]
    fn prop_p7_macos_app_bundle_always_prefers_bundled_resources_first(
        app_name in "[A-Za-z0-9_-]{1,12}",
    ) {
        let bundle_res = std::path::PathBuf::from(format!(
            "/Users/tester/Applications/{app_name}.app/Contents/Resources"
        ));
        let candidates = crate::adb::bundled_adb_candidates(bundle_res.clone());
        prop_assert!(!candidates.is_empty());
        prop_assert!(
            candidates[0].starts_with(&bundle_res),
            "first candidate must live inside .app bundle, got {:?}",
            candidates[0]
        );
    }

    /// P8 (S4 3A privacy redaction):
    /// Arbitrary home paths, ADB serials, labeled UIDs, Master names, and API keys
    /// NEVER survive diagnostic redaction, while FGO battle/resource numbers stay intact.
    #[test]
    fn prop_p8_diagnostic_redaction_strips_pii_and_preserves_gameplay_numbers(
        user in "[a-z][a-z0-9_-]{3,10}",
        uid_a in 100u32..999u32,
        uid_b in 100u32..999u32,
        uid_c in 100u32..999u32,
        port in 5000u16..5999u16,
        master in "[A-Za-z][A-Za-z0-9]{4,10}",
        hp in 10_000u32..999_999u32,
    ) {
        let uid = format!("{uid_a},{uid_b},{uid_c}");
        let unix_path = format!("/Users/{user}/mash/secret");
        let win_path = format!("C:\\Users\\{user}\\mash\\secret");
        let serial = format!("emulator-{port}");
        let tcp = format!("127.0.0.1:{port}");
        let mut value = serde_json::json!({
            "uid": uid,
            "masterName": master,
            "serial": tcp,
            "message": format!(
                "路径 {unix_path} {win_path} 设备 {serial} UID: {uid} 御主名：{master} HP {hp} 0 AP"
            ),
        });
        crate::recognition_diagnostics::logs::redact(&mut value, &[]);
        let dumped = value.to_string();
        prop_assert!(!dumped.contains(&format!("/Users/{user}")), "unix home leaked: {dumped}");
        prop_assert!(!dumped.contains(&format!("Users\\\\{user}")), "windows home leaked: {dumped}");
        prop_assert!(!dumped.contains(&uid), "uid leaked: {dumped}");
        prop_assert!(!dumped.contains(&master), "master name leaked: {dumped}");
        prop_assert!(!dumped.contains(&serial), "emulator serial leaked: {dumped}");
        prop_assert!(!dumped.contains(&tcp), "tcp serial leaked: {dumped}");
        prop_assert!(dumped.contains(&format!("HP {hp} 0 AP")), "gameplay numbers altered: {dumped}");
    }
}

#[test]
fn bug_invariants_ledger_symbols_exist_on_disk() {
    let repo_root = std::fs::canonicalize(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("src-tauri must live under repo root"),
    )
    .expect("repo root must canonicalize");
    let ledger = std::fs::read_to_string(repo_root.join("docs/bug-invariants.md"))
        .expect("docs/bug-invariants.md must exist");
    let start = ledger
        .find("<!-- LEDGER_START -->")
        .expect("missing LEDGER_START");
    let end = ledger
        .find("<!-- LEDGER_END -->")
        .expect("missing LEDGER_END");
    let mut checked = 0usize;
    for line in ledger[start..end].lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = trimmed
            .split('|')
            .skip(1)
            .map(str::trim)
            .collect();
        if cells.len() < 6 || cells[0] == "#" || cells[0].chars().all(|c| c == '-') {
            continue;
        }
        let file = cells[4].trim_matches('`');
        let symbol = cells[5].trim_matches('`');
        assert!(
            !file.starts_with('/') && !file.contains(".."),
            "ledger file path must be relative inside repo: '{file}'"
        );
        let abs = std::fs::canonicalize(repo_root.join(file))
            .unwrap_or_else(|e| panic!("ledger file '{file}' unreadable: {e}"));
        assert!(
            abs.starts_with(&repo_root),
            "ledger file '{file}' escapes repository root"
        );
        let ext = abs.extension().and_then(|e| e.to_str()).unwrap_or("");
        assert!(
            matches!(ext, "rs" | "py" | "ts" | "tsx" | "js" | "mjs"),
            "ledger file '{file}' must be an executable test source file, not '.{ext}'"
        );
        let content = std::fs::read_to_string(&abs)
            .unwrap_or_else(|e| panic!("ledger file '{file}' unreadable: {e}"));
        let lines: Vec<&str> = content.lines().collect();
        let found = match ext {
            "rs" => {
                let needle = format!("fn {symbol}(");
                lines.iter().enumerate().any(|(idx, line)| {
                    let code = line.split("//").next().unwrap_or("");
                    if !code.contains(&needle) {
                        return false;
                    }
                    let mut j = idx;
                    let mut inside_attr = false;
                    while j > 0 {
                        j -= 1;
                        let raw = lines[j].split("//").next().unwrap_or("").trim();
                        if raw.is_empty() {
                            continue;
                        }
                        if raw.contains("#[test]") || raw.contains("#[tokio::test]") {
                            return true;
                        }
                        if raw.starts_with("#[") {
                            inside_attr = false;
                            continue;
                        }
                        if raw.ends_with(']') && !raw.contains('{') && !raw.contains('}') {
                            inside_attr = true;
                            continue;
                        }
                        if inside_attr {
                            continue;
                        }
                        break;
                    }
                    false
                })
            }
            "py" => {
                let needle = format!("def {symbol}(");
                lines.iter().any(|line| {
                    let trimmed = line.trim_start();
                    !trimmed.starts_with('#') && trimmed.starts_with(&needle)
                })
            }
            _ => {
                let double_it = format!("it(\"{symbol}\"");
                let single_it = format!("it('{symbol}'");
                let double_test = format!("test(\"{symbol}\"");
                let single_test = format!("test('{symbol}'");
                lines.iter().any(|line| {
                    let code = line.split("//").next().unwrap_or("");
                    code.contains(&double_it)
                        || code.contains(&single_it)
                        || code.contains(&double_test)
                        || code.contains(&single_test)
                })
            }
        };
        assert!(
            found,
            "executable test symbol '{symbol}' not found as a real test definition in '{file}'"
        );
        checked += 1;
    }
    assert!(checked >= 52, "expected at least 52 ledger entries, found {checked}");
}

#[test]
fn p4_post_battle_handoff_cn_positive_transitions_always_fire() {
    assert!(chapter_clear_reward_probe(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::InterludeCompletion,
        0
    ));
    assert!(story_clear_post_battle_handoff(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::InterludeStory,
        0
    ));
    assert!(chapter_clear_returned_to_map_probe(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
    assert!(story_clear_returned_to_list_probe(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
}
