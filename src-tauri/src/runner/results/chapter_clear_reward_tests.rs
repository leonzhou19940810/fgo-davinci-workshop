use super::*;

#[test]
fn first_result_frame_or_count_latches_even_when_the_next_frame_is_battle() {
    for screen in [
        Screen::BattleResultBond,
        Screen::BattleResultExp,
        Screen::BattleResultLoot,
        Screen::BattleResultFriendRequest,
        Screen::BattleResultContinue,
    ] {
        let mut progress = BattleRunProgressEvent::default();
        progress.observe_battle_screen(Screen::Battle);
        assert!(!progress.reached_settlement);
        progress.observe_battle_screen(screen);
        assert!(progress.reached_settlement);
        progress.observe_battle_screen(Screen::Unknown);
        progress.observe_battle_screen(Screen::Battle);
        assert!(progress.reached_settlement);
    }
    let mut progress = BattleRunProgressEvent {
        completed_runs: 1,
        ..Default::default()
    };
    progress.observe_battle_screen(Screen::Unknown);
    assert!(progress.reached_settlement);
}
#[test]
fn reward_hook_is_scoped_to_confirmed_single_battle_settlement() {
    assert!(chapter_clear_reward_probe(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
    assert!(chapter_clear_reward_probe(
        true,
        Server::Cn,
        Screen::BattleResultExp,
        Screen::InterludeCompletion,
        0
    ));
    assert!(!chapter_clear_reward_probe(
        false,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
    assert!(!chapter_clear_reward_probe(
        true,
        Server::Jp,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
    assert!(!chapter_clear_reward_probe(
        true,
        Server::Cn,
        Screen::Battle,
        Screen::Unknown,
        0
    ));
    assert!(!chapter_clear_reward_probe(
        true,
        Server::Cn,
        Screen::SupportSelect,
        Screen::Unknown,
        0
    ));
    assert!(!chapter_clear_reward_probe(
        true,
        Server::Cn,
        Screen::BattleResultContinue,
        Screen::Unknown,
        1
    ));
    assert!(!chapter_clear_reward_probe(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::BattleResultContinue,
        0
    ));
}

#[test]
fn chapter_clear_map_return_probe_accepts_post_loot_return_only() {
    assert!(chapter_clear_returned_to_map_probe(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
    assert!(chapter_clear_returned_to_map_probe(
        true,
        Server::Cn,
        Screen::BattleResultFriendRequest,
        Screen::Unknown,
        0
    ));
    assert!(!chapter_clear_returned_to_map_probe(
        false,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
    assert!(!chapter_clear_returned_to_map_probe(
        true,
        Server::Jp,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
    assert!(!chapter_clear_returned_to_map_probe(
        true,
        Server::Cn,
        Screen::Battle,
        Screen::Unknown,
        0
    ));
    assert!(!chapter_clear_returned_to_map_probe(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::Unknown,
        1
    ));
}

#[test]
fn post_result_latch_survives_phantom_post_loot_battle_frame_and_resets_on_new_entry() {
    // Live OC4 regression: BattleResultBond -> Exp -> Loot -> 1 phantom
    // Screen::Battle glitch during fade -> Unknown (spot quest list with 菜单).
    let mut latch = None;
    for screen in [
        Screen::SupportSelect,
        Screen::TeamConfirm,
        Screen::Battle,
        Screen::Attack,
        Screen::Battle,
    ] {
        latch = update_post_result_latch(latch, screen);
        assert_eq!(latch, None, "must stay unlatched before settlement");
    }
    latch = update_post_result_latch(latch, Screen::BattleResultBond);
    assert_eq!(latch, Some(Screen::BattleResultBond));
    latch = update_post_result_latch(latch, Screen::BattleResultExp);
    assert_eq!(latch, Some(Screen::BattleResultExp));
    latch = update_post_result_latch(latch, Screen::BattleResultLoot);
    assert_eq!(latch, Some(Screen::BattleResultLoot));

    // Phantom non-actionable Screen::Battle glitch during post-loot fade
    // must NOT erase BattleResultLoot.
    latch = update_post_result_latch(latch, Screen::Battle);
    assert_eq!(latch, Some(Screen::BattleResultLoot));
    let effective = latch.unwrap_or(Screen::Battle);
    assert!(chapter_clear_returned_to_map_probe(
        true,
        Server::Cn,
        effective,
        Screen::Unknown,
        0
    ));
    assert!(chapter_clear_reward_probe(
        true,
        Server::Cn,
        effective,
        Screen::Unknown,
        0
    ));
    assert!(story_clear_returned_to_list_probe(
        true,
        Server::Cn,
        effective,
        Screen::Unknown,
        0
    ));

    // Transitioning into BattleResultContinue updates the latch so map-return
    // does not fire prematurely, and entering SupportSelect / TeamConfirm /
    // Attack clears it for the next battle.
    latch = update_post_result_latch(latch, Screen::BattleResultContinue);
    assert_eq!(latch, Some(Screen::BattleResultContinue));
    assert!(!chapter_clear_returned_to_map_probe(
        true,
        Server::Cn,
        latch.unwrap(),
        Screen::Unknown,
        0
    ));
    for reset_screen in [
        Screen::SupportSelect,
        Screen::TeamConfirm,
        Screen::TeamChange,
        Screen::ServantSelect,
        Screen::RankUpQuest,
        Screen::Attack,
        Screen::APRecovery,
    ] {
        let cleared = update_post_result_latch(Some(Screen::BattleResultLoot), reset_screen);
        assert_eq!(cleared, None, "expected latch clear on {reset_screen:?}");
    }
}

#[test]
fn story_clear_handoff_accepts_post_battle_story_and_completion_only() {
    assert!(story_clear_post_battle_handoff(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::InterludeStory,
        0
    ));
    assert!(story_clear_post_battle_handoff(
        true,
        Server::Cn,
        Screen::BattleResultExp,
        Screen::InterludeCompletion,
        0
    ));
    assert!(!story_clear_post_battle_handoff(
        false,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::InterludeStory,
        0
    ));
    assert!(!story_clear_post_battle_handoff(
        true,
        Server::Cn,
        Screen::Battle,
        Screen::InterludeStory,
        0
    ));
    assert!(!story_clear_post_battle_handoff(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::InterludeStory,
        1
    ));
    assert!(story_clear_returned_to_list_probe(
        true,
        Server::Cn,
        Screen::BattleResultLoot,
        Screen::Unknown,
        0
    ));
    assert!(!story_clear_returned_to_list_probe(
        true,
        Server::Cn,
        Screen::Battle,
        Screen::Unknown,
        0
    ));
}

#[test]
fn story_info_modal_close_button_matches_formation_notice_and_rejects_spend_dialogs() {
    let frag = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
        text: text.into(),
        region: crate::screen::NormRect {
            x,
            y,
            w: 0.08,
            h: 0.06,
        },
        ocr_confidence: 0.99,
    };
    let pt =
        story_info_modal_close_button(&[frag("编成限制", 0.43, 0.09)], &[frag("关闭", 0.46, 0.80)])
            .expect("should match 编成限制 + 关闭");
    assert!((pt.x - 0.50).abs() < 0.01);
    assert!((pt.y - 0.83).abs() < 0.01);

    assert!(story_info_modal_close_button(
        &[frag("AP恢复", 0.43, 0.09)],
        &[frag("关闭", 0.46, 0.80)]
    )
    .is_none());
    assert!(story_info_modal_close_button(
        &[frag("战斗败北", 0.43, 0.09)],
        &[frag("关闭", 0.46, 0.80)]
    )
    .is_none());
    assert!(story_info_modal_close_button(
        &[frag("编成限制", 0.43, 0.09)],
        &[frag("确定", 0.46, 0.80)]
    )
    .is_none());

    let yes_pt = story_abort_quest_confirm_yes_button(
        &[
            frag("关卡中断", 0.44, 0.33),
            frag("将返回关卡选择界面。", 0.36, 0.37),
            frag("将不消耗道具。", 0.40, 0.56),
        ],
        &[frag("是", 0.63, 0.73)],
    )
    .expect("should match 关卡中断 + 是");
    assert!((yes_pt.x - 0.67).abs() < 0.02);
    assert!((yes_pt.y - 0.76).abs() < 0.02);

    assert!(story_abort_quest_confirm_yes_button(
        &[frag("使用圣晶石继续战斗", 0.36, 0.37)],
        &[frag("是", 0.63, 0.73)],
    )
    .is_none());

    assert!(is_cn_story_start_confirm_body(&[
        frag("该任务没有战斗", 0.41, 0.41),
        frag("是否开始任务？", 0.39, 0.65),
    ]));
    assert!(is_cn_story_start_confirm_body(&[
        frag(
            "本关卡的战斗内容会随着对话时的剧情选择而发生变化。",
            0.28,
            0.36
        ),
        frag("是否开始关卡？", 0.39, 0.51),
    ]));
    assert!(!is_cn_story_start_confirm_body(&[
        frag("消耗圣晶石恢复AP", 0.41, 0.41),
        frag("是否开始任务？", 0.39, 0.65),
    ]));
    assert!(story_reward_replacement_start_button(
        &[
            frag("关于灵衣的替换", 0.40, 0.31),
            frag("已获得过灵衣开放权时，", 0.30, 0.46),
            frag("将会被替换成稀有魔力棱镜1个。", 0.28, 0.52),
        ],
        &[frag("开始", 0.63, 0.77)],
    )
    .is_some());
    assert!(story_reward_replacement_start_button(
        &[frag("消耗圣晶石替换", 0.40, 0.31)],
        &[frag("开始", 0.63, 0.77)],
    )
    .is_none());
    assert!(story_info_modal_close_button(
        &[frag("新地点开放", 0.45, 0.12)],
        &[frag("关闭", 0.48, 0.80)],
    )
    .is_some());
    assert!(story_info_modal_close_button(
        &[
            frag("在「市中心」", 0.43, 0.33),
            frag("出现了特别观光关卡。", 0.40, 0.38),
            frag("通关特别观光关卡，", 0.40, 0.47),
            frag("提升幸福计数值吧！", 0.40, 0.52),
        ],
        &[frag("关闭", 0.48, 0.77)],
    )
    .is_some());
    assert!(story_info_modal_close_button(
        &[frag("出击不可：编制需符合要求", 0.40, 0.38)],
        &[frag("关闭", 0.48, 0.77)],
    )
    .is_none());
    assert!(story_info_modal_close_button(
        &[frag("消耗圣晶石开放", 0.45, 0.12)],
        &[frag("关闭", 0.48, 0.80)],
    )
    .is_none());
    assert!(story_info_modal_close_button(
        &[
            frag("编成条件", 0.46, 0.11),
            frag("需要设置3骑从者", 0.44, 0.48)
        ],
        &[frag("关闭", 0.46, 0.80)],
    )
    .is_some());
    assert!(story_info_modal_close_button(
        &[
            frag("攻略提示", 0.46, 0.13),
            frag("如果不在8回合内击败所有敌人就视为败北。", 0.25, 0.34),
            frag("敌人无法进行普通行动。", 0.25, 0.55),
        ],
        &[frag("关闭", 0.46, 0.75)],
    )
    .is_some());
    assert!(story_info_modal_close_button(
        &[
            frag("攻略提示", 0.46, 0.13),
            frag("使用圣晶石续关", 0.25, 0.34)
        ],
        &[frag("关闭", 0.46, 0.75)],
    )
    .is_none());
    assert!(story_info_modal_close_button(
        &[
            frag("领取结果", 0.44, 0.13),
            frag("占星茶壶×1", 0.42, 0.21),
            frag("圣晶石×3", 0.42, 0.26),
        ],
        &[frag("关闭", 0.46, 0.75)],
    )
    .is_some());
    assert!(story_info_modal_close_button(
        &[frag("领取结果", 0.44, 0.13), frag("AP恢复", 0.42, 0.21)],
        &[frag("关闭", 0.46, 0.75)],
    )
    .is_none());
    assert!(story_info_modal_close_button(
        &[
            frag("道具自动使用设定", 0.36, 0.14),
            frag("任务开始时自动使用道具", 0.32, 0.30),
        ],
        &[frag("关闭", 0.46, 0.76)],
    )
    .is_none());
    assert!(story_optional_feature_prompt_cancel_button(
        &[frag("日历提醒订阅功能已实装", 0.34, 0.16)],
        &[frag("取消", 0.31, 0.74)],
    )
    .is_some());
    assert!(story_optional_feature_prompt_cancel_button(
        &[
            frag("日历提醒订阅功能已实装", 0.34, 0.16),
            frag("消耗圣晶石", 0.34, 0.30)
        ],
        &[frag("取消", 0.31, 0.74)],
    )
    .is_none());
    assert!(story_optional_feature_prompt_cancel_button(
        &[frag("日历提醒订阅功能已实装", 0.34, 0.16)],
        &[frag("开启", 0.62, 0.74)],
    )
    .is_none());
    assert!(cn_reward_continue_ocr_point(&[frag("请点击游戏界面", 0.39, 0.85)]).is_some());
    assert!(cn_reward_continue_ocr_point(&[
        frag("请点击游戏界面", 0.39, 0.85),
        frag("AP恢复", 0.39, 0.80),
    ])
    .is_none());
    assert!(cn_reward_continue_ocr_point(&[
        frag("请点击游戏界面", 0.39, 0.85),
        frag("战斗败北", 0.39, 0.80),
    ])
    .is_none());

    let auto_pt = story_auto_formation_confirm_button(
        &[
            frag("自动编成执行确认", 0.44, 0.10),
            frag("该关卡为不使用通常编队设置的特殊关卡", 0.32, 0.21),
            frag("是否进行自动编队？", 0.42, 0.42),
        ],
        &[frag("自动编成", 0.68, 0.81)],
    )
    .expect("should match special-quest auto-formation confirm");
    assert!((auto_pt.x - 0.72).abs() < 0.02);
    assert!(story_auto_formation_confirm_button(
        &[frag("是否进行自动编队？", 0.42, 0.42)],
        &[frag("自动编成", 0.68, 0.81)],
    )
    .is_none());
    assert!(story_auto_formation_confirm_button(
        &[
            frag("自动编成执行确认", 0.44, 0.10),
            frag("消耗圣晶石", 0.42, 0.42)
        ],
        &[frag("自动编成", 0.68, 0.81)],
    )
    .is_none());

    let apply_pt = story_auto_formation_apply_button(
        &[
            frag("编成限制", 0.46, 0.03),
            frag("请将玛修设置为首发队员。", 0.40, 0.09),
        ],
        &[frag("决定", 0.87, 0.90)],
    )
    .expect("should match restricted formation preview 决定");
    assert!((apply_pt.x - 0.91).abs() < 0.02);
    assert!(story_auto_formation_apply_button(
        &[frag("撤退", 0.46, 0.20)],
        &[frag("决定", 0.87, 0.90)],
    )
    .is_none());
}

#[test]
fn defeat_revive_guard_flags_saint_quartz_and_command_spell_continue_dialogs() {
    let make = |texts: &[&str]| {
        texts
            .iter()
            .map(|text| crate::screen::OcrFragment {
                text: (*text).to_string(),
                ocr_confidence: 0.96,
                region: crate::screen::NormRect {
                    x: 0.3,
                    y: 0.4,
                    w: 0.3,
                    h: 0.05,
                },
            })
            .collect::<Vec<_>>()
    };
    assert!(contains_defeat_revive_prompt(&make(&[
        "是否使用圣晶石继续战斗？",
        "撤退"
    ])));
    assert!(contains_defeat_revive_prompt(&make(&[
        "使用3划令咒复活",
        "撤退"
    ])));
    assert!(contains_defeat_revive_prompt(&make(&[
        "是否使用3划令咒或1个圣晶石续关？",
        "撤退",
        "使用令咒",
        "使用圣晶石"
    ])));
    for word in ["战斗失败", "败北", "全灭", "战败"] {
        assert!(!contains_explicit_revive_prompt(&make(&[word])));
        for action in ["撤退", "继续战斗", "续关", "复活"] {
            assert!(contains_explicit_revive_prompt(&make(&[word, action])));
        }
    }
    assert!(contains_defeat_revive_prompt(&make(&["战斗失败"])));
    assert!(contains_defeat_revive_prompt(&make(&["败北"])));
    assert!(!contains_defeat_revive_prompt(&make(&[
        "任务完成",
        "获得报酬",
        "获得圣晶石×1"
    ])));
    assert!(!contains_defeat_revive_prompt(&make(&[
        "首次报酬",
        "消耗AP0"
    ])));
}

#[test]
fn classify_cn_story_modal_distinguishes_strategy_tip_from_defeat_and_ap_recovery() {
    let make_at = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
        text: text.into(),
        ocr_confidence: 0.97,
        region: crate::screen::NormRect {
            x,
            y,
            w: 0.2,
            h: 0.05,
        },
    };
    let close_btn = vec![make_at("关闭", 0.45, 0.80)];

    // Positive: `攻略提示` header (y < 0.22) whose body explains gimmick using `"视为败北"`.
    let tip_title = vec![
        make_at("攻略提示", 0.44, 0.14),
        make_at("如果不在8回合内击败所有敌人就视为败北", 0.28, 0.45),
    ];
    assert!(matches!(
        classify_cn_story_modal(&tip_title, &tip_title, &close_btn),
        CnStoryModalVerdict::SafeStrategyTipClose(_)
    ));

    // Negative 1: real defeat / continue dialog MUST ALWAYS return DangerousPrompt.
    let revive_body = vec![
        make_at("续关", 0.46, 0.16),
        make_at("是否使用3划令咒或1个圣晶石续关？", 0.30, 0.32),
        make_at("撤退", 0.22, 0.44),
        make_at("使用令咒", 0.45, 0.44),
        make_at("使用圣晶石", 0.70, 0.44),
    ];
    assert_eq!(
        classify_cn_story_modal(&revive_body, &revive_body, &close_btn),
        CnStoryModalVerdict::DangerousPrompt
    );

    // Negative 2: CN AP recovery fruit dialogs MUST ALWAYS return DangerousPrompt.
    let apple_body = vec![
        make_at("行动力回复", 0.44, 0.16),
        make_at("是否消耗1个白银果实回复行动力？", 0.30, 0.40),
    ];
    assert!(contains_ap_recovery_prompt(&apple_body));
    assert_eq!(
        classify_cn_story_modal(&apple_body, &apple_body, &close_btn),
        CnStoryModalVerdict::DangerousPrompt
    );
}

#[test]
fn tutorial_forward_no_skip_and_summon_classifiers_reject_negative_cases() {
    let mk = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
        text: text.into(),
        ocr_confidence: 0.96,
        region: crate::screen::NormRect {
            x,
            y,
            w: 0.10,
            h: 0.05,
        },
    };

    // Tutorial `[前进]` requires terminalMenu absent and unique exact match.
    assert!(detect_cn_tutorial_forward_button(&[mk("前进", 0.85, 0.91)], false).is_some());
    assert!(detect_cn_tutorial_forward_button(&[mk("前进", 0.85, 0.91)], true).is_none());
    assert!(detect_cn_tutorial_forward_button(&[mk("前进道路", 0.85, 0.91)], false).is_none());
    assert!(detect_cn_tutorial_forward_button(
        &[mk("前进", 0.82, 0.91), mk("前进", 0.90, 0.91)],
        false
    )
    .is_none());

    // No-skip dialogue (`记录` + `自动`) MUST reject when occluded by a modal dialog.
    let controls = vec![mk("记录", 0.93, 0.78), mk("自动", 0.93, 0.84)];
    assert!(is_cn_no_skip_dialogue_overlay(&controls, &[], false));
    assert!(!is_cn_no_skip_dialogue_overlay(
        &controls,
        &[mk("是否执行？", 0.45, 0.45)],
        false
    ));
    assert!(!is_cn_no_skip_dialogue_overlay(
        &controls,
        &[mk("确定", 0.65, 0.75)],
        false
    ));
    assert!(!is_cn_no_skip_dialogue_overlay(&controls, &[], true));

    // Summon dialogue MUST reject ordinary 4-char sentences without summon cues.
    assert!(!is_cn_summon_dialogue_overlay(
        &[mk("今天天气真好。", 0.2, 0.82)],
        false
    ));
    assert!(!is_cn_summon_dialogue_overlay(
        &[mk("通信连接失败。", 0.2, 0.82)],
        false
    ));
    assert!(!is_cn_summon_dialogue_overlay(
        &[mk("从者，请多关照。", 0.2, 0.82), mk("决定", 0.65, 0.80)],
        false
    ));
    assert!(is_cn_summon_dialogue_overlay(
        &[mk("从者Archer，响应召唤而来。请多关照，御主！", 0.15, 0.82)],
        false
    ));

    // Real CN `ap_recovery_cn_enabled_row.png` text MUST abort dangerous resource check.
    let ap_row_ocr = vec![
        mk("物品", 0.22, 0.20),
        mk("自银果实202个持有消耗1个，回复行动力50%", 0.35, 0.25),
        mk("青铜果实104个持有消耗1个，回复行动力+40", 0.35, 0.45),
    ];
    assert!(check_cn_dangerous_resource_screen(Some(Screen::APRecovery), &ap_row_ocr).is_err());
    assert!(check_cn_dangerous_resource_screen(None, &ap_row_ocr).is_err());
}

#[test]
fn seraph_event_item_unlock_info_modal_closes_while_exchange_action_dialogs_are_rejected() {
    let mk = |text: &str, x: f64, y: f64, conf: f64| crate::screen::OcrFragment {
        text: text.into(),
        ocr_confidence: conf,
        region: crate::screen::NormRect {
            x,
            y,
            w: 0.16,
            h: 0.06,
        },
    };
    // Exact PP-OCRv6 fragments captured from real MuMu screenshot (`MuMu-20261213-201935-098.png`).
    let titles = vec![
        mk("活动道具兌换中", 0.393, 0.295, 0.930),
        mk("「大门钥匙」", 0.417, 0.397, 0.998),
        mk("已可进行兑换。", 0.394, 0.504, 0.996),
    ];
    let close_only = vec![mk("关闭", 0.466, 0.747, 1.000)];
    assert!(story_info_modal_close_button(&titles, &close_only).is_some());

    // Negative: any dialog carrying an actual `兑换` / `兌换` action button — even at
    // moderate OCR confidence — MUST be rejected.
    for (label, conf) in [("兑换", 0.99), ("兌换", 0.98), ("兑换", 0.55), ("决定", 0.60)] {
        let two_btn = vec![
            mk("关闭", 0.35, 0.75, 0.99),
            mk(label, 0.56, 0.75, conf),
        ];
        assert!(
            story_info_modal_close_button(&titles, &two_btn).is_none(),
            "two-button dialog with {label:?}@{conf} must be rejected"
        );
    }

    // Negative: generic `"已追加"` alone without an explicit safe marker is rejected.
    let broad_added = vec![mk("已追加新的道具", 0.40, 0.40, 0.99)];
    assert!(story_info_modal_close_button(&broad_added, &close_only).is_none());
}

#[test]
fn prebattle_support_modal_requires_zero_cost_proof_and_selection_receipt() {
    let mk = |text: &str, x: f64, y: f64, conf: f64| crate::screen::OcrFragment {
        text: text.into(),
        ocr_confidence: conf,
        region: crate::screen::NormRect {
            x,
            y,
            w: 0.10,
            h: 0.05,
        },
    };
    let idle_unverified = PrebattleSupportModalContext::default();
    let idle_verified = PrebattleSupportModalContext {
        verified_free_support_context: true,
        selection_state: PrebattleSupportSelectionState::Idle,
    };

    // B1 negative 1: Without zero-cost proof AND outside verified free chapter,
    // `支援请求 + 推荐 + 决定` MUST NOT select or confirm.
    let list_unproven_no_skip = vec![
        mk("支援请求", 0.44, 0.12, 0.98),
        mk("推荐", 0.28, 0.42, 0.95),
        mk("决定", 0.64, 0.80, 0.98),
    ];
    assert!(
        story_prebattle_support_modal_decision(&list_unproven_no_skip, idle_unverified).is_none(),
        "unproven cost without `不使用` must not select or confirm"
    );

    // B1 negative 2: Without zero-cost proof, if `不使用` is present, ONLY `SkipUnused` is allowed.
    let mut list_unproven_with_skip = list_unproven_no_skip.clone();
    list_unproven_with_skip.push(mk("不使用", 0.30, 0.80, 0.97));
    assert!(matches!(
        story_prebattle_support_modal_decision(&list_unproven_with_skip, idle_unverified),
        Some(PrebattleSupportModalDecision::SkipUnused(_))
    ));

    // B1 negative 3: Uninitiated confirm popup without explicit zero-cost proof MUST NOT confirm,
    // even in verified chapter when state is Idle.
    let confirm_popup = vec![
        mk("是否发动支援请求？", 0.35, 0.40, 0.97),
        mk("取消", 0.30, 0.78, 0.98),
        mk("是", 0.65, 0.78, 0.98),
    ];
    assert!(story_prebattle_support_modal_decision(&confirm_popup, idle_unverified).is_none());
    assert!(story_prebattle_support_modal_decision(&confirm_popup, idle_verified).is_none());

    // B1 positive: Explicit zero-cost text on list screen proves zero cost even in unverified mode.
    let list_explicit_free = vec![
        mk("支援请求", 0.44, 0.12, 0.98),
        mk("无消耗", 0.64, 0.18, 0.96),
        mk("回避×2次", 0.44, 0.46, 0.95),
        mk("推荐", 0.28, 0.42, 0.95),
        mk("不使用", 0.30, 0.80, 0.97),
        mk("决定", 0.64, 0.80, 0.98),
    ];
    let first = story_prebattle_support_modal_decision(&list_explicit_free, idle_unverified);
    assert!(matches!(
        first,
        Some(PrebattleSupportModalDecision::SelectRecommended {
            confirm_candidate_visible_now: true,
            ..
        })
    ));

    // B2: Identical list screen after `SelectRecommended` MUST NOT escalate to `Confirm`!
    // Retries selection once, then pauses safely.
    let mut state = PrebattleSupportSelectionState::Idle;
    state.record_decision(&first.unwrap());
    let second = story_prebattle_support_modal_decision(
        &list_explicit_free,
        PrebattleSupportModalContext {
            verified_free_support_context: false,
            selection_state: state,
        },
    );
    assert!(matches!(
        second,
        Some(PrebattleSupportModalDecision::SelectRecommended { .. })
    ));
    state.record_decision(&second.unwrap());
    let third = story_prebattle_support_modal_decision(
        &list_explicit_free,
        PrebattleSupportModalContext {
            verified_free_support_context: false,
            selection_state: state,
        },
    );
    assert!(matches!(
        third,
        Some(PrebattleSupportModalDecision::Pause(_))
    ));

    // B2-1: Confidence jitter on an already-present `决定` button (e.g. 0.887 -> 0.929)
    // MUST NEVER forge a "newly appeared confirm button" receipt!
    let list_jitter_before = vec![
        mk("支援请求", 0.44, 0.12, 0.98),
        mk("无消耗", 0.64, 0.18, 0.96),
        mk("推荐", 0.28, 0.42, 0.95),
        mk("决定", 0.64, 0.80, 0.887),
    ];
    let jitter_pick =
        story_prebattle_support_modal_decision(&list_jitter_before, idle_unverified).unwrap();
    assert!(matches!(
        jitter_pick,
        PrebattleSupportModalDecision::SelectRecommended {
            confirm_candidate_visible_now: true,
            ..
        }
    ));
    let mut jitter_state = PrebattleSupportSelectionState::Idle;
    jitter_state.record_decision(&jitter_pick);
    let list_jitter_after = vec![
        mk("支援请求", 0.44, 0.12, 0.98),
        mk("无消耗", 0.64, 0.18, 0.96),
        mk("推荐", 0.28, 0.42, 0.95),
        mk("决定", 0.64, 0.80, 0.929),
    ];
    let jitter_second = story_prebattle_support_modal_decision(
        &list_jitter_after,
        PrebattleSupportModalContext {
            verified_free_support_context: false,
            selection_state: jitter_state,
        },
    )
    .unwrap();
    assert!(
        matches!(
            jitter_second,
            PrebattleSupportModalDecision::SelectRecommended { .. }
        ),
        "0.887 -> 0.929 jitter must NOT confirm, got {jitter_second:?}"
    );
    jitter_state.record_decision(&jitter_second);
    assert!(matches!(
        story_prebattle_support_modal_decision(
            &list_jitter_after,
            PrebattleSupportModalContext {
                verified_free_support_context: false,
                selection_state: jitter_state,
            }
        ),
        Some(PrebattleSupportModalDecision::Pause(_))
    ));

    // B2-1 multi-candidate before tap (e.g. 2 confirm-like fragments) must also prevent forged receipt.
    let list_multi_before = vec![
        mk("支援请求", 0.44, 0.12, 0.98),
        mk("推荐", 0.28, 0.42, 0.95),
        mk("决定", 0.64, 0.80, 0.95),
        mk("使用", 0.52, 0.80, 0.95),
    ];
    let multi_pick =
        story_prebattle_support_modal_decision(&list_multi_before, idle_verified).unwrap();
    assert!(matches!(
        multi_pick,
        PrebattleSupportModalDecision::SelectRecommended {
            confirm_candidate_visible_now: true,
            ..
        }
    ));

    // Suggestion #2 negative: negated or zero-count selection text (`未选中`, `未选择`, `请选择`,
    // `已选择0`, `已选0`, `0/1`) MUST NOT unlock `Confirm`.
    let mut one_tap_state = PrebattleSupportSelectionState::Idle;
    one_tap_state.record_decision(&first.unwrap());
    for neg_marker in ["未选中", "未选择", "请选择支援", "已选择0", "已选0个", "选择中 0/1"] {
        let mut neg_list = list_explicit_free.clone();
        neg_list.push(mk(neg_marker, 0.50, 0.42, 0.96));
        let dec = story_prebattle_support_modal_decision(
            &neg_list,
            PrebattleSupportModalContext {
                verified_free_support_context: false,
                selection_state: one_tap_state,
            },
        );
        assert!(
            !matches!(dec, Some(PrebattleSupportModalDecision::Confirm(_))),
            "negative/zero selection text {neg_marker:?} must NOT unlock Confirm, got {dec:?}"
        );
    }

    // B2 positive 1: Observable positive selection marker (`已选择`) unlocks `Confirm`.
    let mut list_selected = list_explicit_free.clone();
    list_selected.push(mk("已选择", 0.50, 0.42, 0.94));
    assert!(matches!(
        story_prebattle_support_modal_decision(
            &list_selected,
            PrebattleSupportModalContext {
                verified_free_support_context: false,
                selection_state: one_tap_state,
            }
        ),
        Some(PrebattleSupportModalDecision::Confirm(_))
    ));

    // B2 positive 2: Truly newly revealed `决定` button after `SelectRecommended` (ZERO confirm
    // candidates down to 0.30 before tap) unlocks `Confirm`.
    let list_before_confirm = vec![
        mk("支援请求", 0.44, 0.12, 0.98),
        mk("推荐", 0.28, 0.42, 0.95),
    ];
    let pick_verified =
        story_prebattle_support_modal_decision(&list_before_confirm, idle_verified).unwrap();
    assert!(matches!(
        pick_verified,
        PrebattleSupportModalDecision::SelectRecommended {
            confirm_candidate_visible_now: false,
            ..
        }
    ));
    let mut verified_state = PrebattleSupportSelectionState::Idle;
    verified_state.record_decision(&pick_verified);
    let list_after_confirm_revealed = vec![
        mk("支援请求", 0.44, 0.12, 0.98),
        mk("推荐", 0.28, 0.42, 0.95),
        mk("决定", 0.64, 0.80, 0.98),
    ];
    assert!(matches!(
        story_prebattle_support_modal_decision(
            &list_after_confirm_revealed,
            PrebattleSupportModalContext {
                verified_free_support_context: true,
                selection_state: verified_state,
            }
        ),
        Some(PrebattleSupportModalDecision::Confirm(_))
    ));

    // B2 positive 3: Separate confirm popup after verified `SelectionSent` unlocks `Confirm`.
    assert!(matches!(
        story_prebattle_support_modal_decision(
            &confirm_popup,
            PrebattleSupportModalContext {
                verified_free_support_context: true,
                selection_state: verified_state,
            }
        ),
        Some(PrebattleSupportModalDecision::Confirm(_))
    ));
    // And in unverified mode, separate confirm popup requires explicit zero-cost text on screen.
    let mut confirm_explicit_free = confirm_popup.clone();
    confirm_explicit_free.push(mk("无消耗", 0.45, 0.50, 0.95));
    assert!(matches!(
        story_prebattle_support_modal_decision(&confirm_explicit_free, idle_unverified),
        Some(PrebattleSupportModalDecision::Confirm(_))
    ));

    // B2 negative: `SelectionVerified` returning to an unselected list pauses safely.
    assert!(matches!(
        story_prebattle_support_modal_decision(
            &list_explicit_free,
            PrebattleSupportModalContext {
                verified_free_support_context: true,
                selection_state: PrebattleSupportSelectionState::SelectionVerified,
            }
        ),
        Some(PrebattleSupportModalDecision::Pause(_))
    ));

    // B1 negative 4 + Suggestion #1: Item quantities, positive consumption, `持有10 消耗5`,
    // `10消耗`, `消耗05`, standalone `复活`, split fragments, and low-confidence (0.30..0.49)
    // danger words strictly reject even in verified free-support context!
    for (text, conf) in [
        ("炫彩鱼鳞×10", 0.96),
        ("炫目鱼鳍 x 20", 0.92),
        ("道具10个", 0.90),
        ("消耗10个炫彩鱼鳞", 0.60),
        ("消耗道具", 0.35),
        ("购买", 0.30),
        ("持有10 消耗5", 0.95),
        ("10消耗", 0.95),
        ("消耗05", 0.85),
        ("所需10", 0.60),
        ("圣晶石", 0.40),
        ("令咒", 0.40),
        ("复活", 0.40),
        ("復活", 0.40),
        ("黄金果实", 0.40),
        ("AP恢复", 0.60),
        ("道具自动使用设定", 0.60),
    ] {
        let mut paid = list_explicit_free.clone();
        paid.push(mk(text, 0.50, 0.55, conf));
        assert!(
            story_prebattle_support_modal_decision(&paid, idle_verified).is_none(),
            "forbidden/cost fragment {text:?}@{conf} must block support modal tap"
        );
    }

    // Standalone `0消耗` / `消耗0` (not adjacent to another digit) prove zero cost cleanly.
    for free_word in ["0消耗", "消耗0"] {
        let list_zero = vec![
            mk("支援请求", 0.44, 0.12, 0.98),
            mk(free_word, 0.64, 0.18, 0.95),
            mk("推荐", 0.28, 0.42, 0.95),
        ];
        assert!(matches!(
            story_prebattle_support_modal_decision(&list_zero, idle_unverified),
            Some(PrebattleSupportModalDecision::SelectRecommended { .. })
        ));
    }

    // B1 negative 5: Split fragments across adjacent boxes (`["消", "耗"]`, `["炫彩鱼鳞", "×10"]`, `["复", "活"]`).
    for (a, b) in [("消", "耗"), ("炫彩鱼鳞", "×10"), ("复", "活"), ("圣", "晶石")] {
        let mut split = list_explicit_free.clone();
        split.push(mk(a, 0.40, 0.56, 0.45));
        split.push(mk(b, 0.48, 0.56, 0.45));
        assert!(
            story_prebattle_support_modal_decision(&split, idle_verified).is_none(),
            "split forbidden pair ({a:?}, {b:?}) must block support modal tap"
        );
    }

    // B1-1: On-screen StoryList verification for 9145 (Imaginary Scramble) + cross-chapter revocation.
    assert!(story_list_verifies_free_prebattle_support(
        9145,
        false,
        "凹型虚数怪理 幻想海沟",
        "第一幕 不可知的暗礁(1/2)",
        &["第一幕 不可知的暗礁(1/2)"],
    ));
    assert!(story_list_verifies_free_prebattle_support(
        0,
        false,
        "",
        "【强敌】攻击敌舰(虚数属性：γ)",
        &["【强敌】攻击敌舰(虚数属性：γ)"],
    ));
    // Contradicting header overrides saved_chapter_id == 9145.
    assert!(!story_list_verifies_free_prebattle_support(
        9145,
        false,
        "德川回天迷宫 大奥",
        "温暖的走廊",
        &["温暖的走廊"],
    ));
    // Generic `攻击？？？` allowed ONLY before cross-chapter relocation when started on 9145.
    assert!(story_list_verifies_free_prebattle_support(
        9145,
        false,
        "",
        "攻击？？？",
        &["攻击？？？"],
    ));
    assert!(!story_list_verifies_free_prebattle_support(
        9145,
        true,
        "",
        "攻击？？？",
        &["攻击？？？"],
    ));
    // After relocating INTO 9145, positive on-screen header/title re-authorizes cleanly.
    assert!(story_list_verifies_free_prebattle_support(
        0,
        true,
        "凹型虚数怪理 幻想海沟",
        "【强敌】攻击敌舰(虚数属性：α)",
        &["【强敌】攻击敌舰(虚数属性：α)"],
    ));

    for label in ["是否发动印笼强化？", "是否使用印籠？"] {
        let prompt = mk(label, 0.35, 0.40, 0.98);
        assert_eq!(
            classify_in_run_story_skip_yes_prompt(std::slice::from_ref(&prompt), true),
            InRunStoryYesPrompt::Blocked,
        );
        assert_eq!(
            classify_in_run_story_skip_yes_prompt(&[prompt, mk("无消耗", 0.35, 0.52, 0.99)], false),
            InRunStoryYesPrompt::ZeroCostSupportConfirm,
        );
    }

    // B1-3: Shared `classify_in_run_story_skip_yes_prompt` enforces zero-cost proof and 0.30 danger guards.
    assert_eq!(
        classify_in_run_story_skip_yes_prompt(&[mk("是否跳过剧情？", 0.35, 0.40, 0.98)], false),
        InRunStoryYesPrompt::SkipCutscene
    );
    assert_eq!(
        classify_in_run_story_skip_yes_prompt(&[mk("是否发动援护效果？", 0.35, 0.40, 0.98)], false),
        InRunStoryYesPrompt::Blocked
    );
    assert_eq!(
        classify_in_run_story_skip_yes_prompt(
            &[
                mk("是否发动援护效果？", 0.35, 0.40, 0.98),
                mk("无消耗", 0.45, 0.50, 0.95),
            ],
            false,
        ),
        InRunStoryYesPrompt::ZeroCostSupportConfirm
    );
    assert_eq!(
        classify_in_run_story_skip_yes_prompt(&[mk("是否发动援护效果？", 0.35, 0.40, 0.98)], true),
        InRunStoryYesPrompt::ZeroCostSupportConfirm
    );
    assert_eq!(
        classify_in_run_story_skip_yes_prompt(
            &[
                mk("是否发动援护效果？", 0.35, 0.40, 0.98),
                mk("消耗道具", 0.45, 0.50, 0.35),
            ],
            true,
        ),
        InRunStoryYesPrompt::Blocked
    );
    assert_eq!(
        classify_in_run_story_skip_yes_prompt(
            &[
                mk("是否发动援护效果？", 0.35, 0.40, 0.98),
                mk("炫彩鱼鳞×10", 0.45, 0.50, 0.95),
            ],
            true,
        ),
        InRunStoryYesPrompt::Blocked
    );
}

#[test]
fn imaginary_support_skip_is_free_but_start_buttons_require_a_receipt() {
    let row = |text: &str, y| crate::screen::OcrFragment {
        text: text.into(),
        ocr_confidence: 0.99,
        region: crate::screen::NormRect {
            x: 0.54,
            y,
            w: 0.12,
            h: 0.04,
        },
    };
    assert!(story_list_verifies_free_prebattle_support(
        0,
        false,
        "",
        "虚数大海战 第三幕",
        &[]
    ));
    assert!(story_list_verifies_free_prebattle_support(
        0,
        false,
        "虚数大海战",
        "攻击？？？",
        &[]
    ));
    assert!(!story_list_verifies_free_prebattle_support(
        0,
        false,
        "",
        "攻击？？？",
        &[]
    ));
    for label in [
        "不使用援护",
        "不请求援护",
        "不需要援护",
        "不接受援护",
        "跳过援护",
    ] {
        let rows = [row("援护请求", 0.1), row(label, 0.77)];
        assert!(matches!(
            story_prebattle_support_modal_decision(&rows, Default::default()),
            Some(PrebattleSupportModalDecision::SkipUnused(_))
        ));
    }
    for label in ["任务开始", "战斗开始"] {
        let mut ctx = PrebattleSupportModalContext {
            verified_free_support_context: true,
            ..Default::default()
        };
        let popup = [
            row("是否发动援护请求？", 0.4),
            row("无消耗", 0.55),
            row(&format!("【{label}】"), 0.77),
        ];
        assert!(story_prebattle_support_modal_decision(&popup, ctx).is_none());
        let mut rows = vec![row("援护请求", 0.1), row(label, 0.77)];
        assert_eq!(
            story_prebattle_support_modal_decision(&rows, ctx),
            Some(PrebattleSupportModalDecision::WaitForOptions)
        );
        rows.push(row("推荐", 0.4));
        let pick = story_prebattle_support_modal_decision(&rows, ctx).unwrap();
        assert!(matches!(
            pick,
            PrebattleSupportModalDecision::SelectRecommended {
                confirm_candidate_visible_now: true,
                ..
            }
        ));
        ctx.selection_state.record_decision(&pick);
        assert!(matches!(
            story_prebattle_support_modal_decision(&popup, ctx),
            Some(PrebattleSupportModalDecision::Confirm(_))
        ));
        assert!(!matches!(
            story_prebattle_support_modal_decision(&rows, ctx),
            Some(PrebattleSupportModalDecision::Confirm(_))
        ));
        rows.push(row("已选中", 0.47));
        assert!(matches!(
            story_prebattle_support_modal_decision(&rows, ctx),
            Some(PrebattleSupportModalDecision::Confirm(_))
        ));
    }
}

#[test]
fn a_battle_that_cannot_be_continued_is_not_an_offer_to_continue() {
    let frag = |text: &str, x: f64, y: f64| crate::screen::OcrFragment {
        text: text.into(),
        region: crate::screen::NormRect { x, y, w: 0.08, h: 0.04 },
        ocr_confidence: 0.95,
    };
    let hud = || frag("令咒", 0.79, 0.165);
    for line in ["该关卡禁止续关", "本关卡无法续关", "不可续关"] {
        let rows = [hud(), frag(line, 0.36, 0.80)];
        assert!(!contains_explicit_revive_prompt(&rows), "{line}");
        assert!(!contains_defeat_revive_prompt(&rows), "{line}");
        for danger in ["是否续关", "撤退", "战斗败北", "使用圣晶石", "使用3划令咒"] {
            let rows = [hud(), frag(line, 0.36, 0.80), frag(danger, 0.40, 0.50)];
            assert!(contains_defeat_revive_prompt(&rows), "{line} {danger}");
        }
    }
    assert!(contains_explicit_revive_prompt(&[hud(), frag("续关", 0.40, 0.50)]));
}
