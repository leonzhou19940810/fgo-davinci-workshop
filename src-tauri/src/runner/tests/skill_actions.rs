// Skill actions: kept in the parent test module to preserve test names and access.

#[test]
fn action_log_meta_serializes_skill_icons_in_camel_case() {
    let meta = ActionLogMeta::ServantSkill {
        servant_id: Some(309),
        skill_index: 2,
        target_servant_id: Some(16),
    };

    assert_eq!(
        serde_json::to_value(meta).unwrap(),
        serde_json::json!({
            "kind": "servantSkill",
            "servantId": 309,
            "skillIndex": 2,
            "targetServantId": 16,
        })
    );
}

#[test]
fn skill_failure_labels_identify_actor_and_skill() {
    assert_eq!(
        servant_skill_failure_label(Some("servant_2"), Some(309), 0),
        "从者 servant_2 (#309) 技能 1"
    );
    assert_eq!(
        equipment_skill_failure_label(2, true),
        "御主技能 3 / Order Change"
    );
    assert_eq!(command_spell_failure_label("restore"), "令咒 回复");
}

// --- command_spell_index -------------------------------------------

#[test]
fn command_spell_index_maps_known_names_to_dialog_rows() {
    // Dialog row order is documented next to `COMMAND_SPELL_OPTIONS`:
    // 0 = 宝具解放 (np_release), 1 = 灵基修复 (restore). If anyone
    // swaps the array entries without updating the helper the runner
    // would tap the wrong spell; this test pins the mapping.
    assert_eq!(command_spell_index(Some("np_release")), Some(0));
    assert_eq!(command_spell_index(Some("restore")), Some(1));
}

#[test]
fn battle_close_button_element_names_are_stable() {
    assert_eq!(
        SKILL_TARGET_CLOSE_BUTTON_ELEMENT,
        "skill_target_close_button"
    );
    assert_eq!(
        COMMAND_SPELL_CLOSE_BUTTON_ELEMENT,
        "command_spell_close_button"
    );
    assert_eq!(
        ORDER_CHANGE_CLOSE_BUTTON_ELEMENT,
        "order_change_close_button"
    );
    assert_eq!(ATTACK_BUTTON_ELEMENT, "attack_button");
    assert_eq!(BATTLE_ACTION_MENU_ELEMENT, "battle_action_menu");
    assert_eq!(
        CANNOT_USE_NP_CLOSE_BUTTON_ELEMENT,
        "cannot_use_np_close_button"
    );
    approx(CANNOT_USE_NP_CLOSE_POINT.x, 0.7765);
    approx(CANNOT_USE_NP_CLOSE_POINT.y, 0.356);
}

#[test]
fn attack_speed_element_names_are_stable() {
    assert_eq!(ATTACK_SCREEN, "Attack");
    assert_eq!(ATTACK_SCREEN_SPEED_2_ELEMENT, "battle_speed_2");
    assert_eq!(ATTACK_SCREEN_SPEED_1_ELEMENT, "battle_speed_1");
}

#[test]
fn attack_recovery_uses_the_bottom_right_return_button() {
    approx(ATTACK_SCREEN_RETURN.x, 0.938);
    approx(ATTACK_SCREEN_RETURN.y, 0.947);
}

#[test]
fn order_change_extra_settle_matches_expected_delay() {
    assert_eq!(ORDER_CHANGE_EXTRA_SETTLE, Duration::from_secs(1));
}

#[test]
fn order_change_selection_confirmation_is_bounded() {
    assert_eq!(
        ORDER_CHANGE_SELECTION_CONFIRM_DELAY,
        Duration::from_millis(500)
    );
    assert_eq!(ORDER_CHANGE_SELECTION_TIMEOUT, Duration::from_secs(3));
}

#[test]
fn command_spell_index_returns_none_for_unknown_or_missing() {
    // Unknown / missing spell names cause the runner's loop to
    // `continue` instead of tapping a phantom row; mirrors how
    // `skill_position` handles malformed inputs.
    assert_eq!(command_spell_index(None), None);
    assert_eq!(command_spell_index(Some("")), None);
    assert_eq!(command_spell_index(Some("self_destruct")), None);
}

#[test]
fn skill_selection_option_position_maps_supported_dialogs() {
    let selection = |selection_type: &str, index: u32, option_count: u32| crate::SkillSelection {
        selection_type: selection_type.into(),
        index,
        option_count: Some(option_count),
        label: None,
    };
    let point = |selection_type: &str, index: u32, option_count: u32| {
        skill_selection_option_position(&selection(selection_type, index, option_count))
            .map(|point| (point.x, point.y))
    };

    assert_eq!(
        point("SelectAddInfo", 0, 2),
        Some((
            SELECT_ADD_INFO_OPTIONS_2[0].x,
            SELECT_ADD_INFO_OPTIONS_2[0].y
        ))
    );
    assert_eq!(
        point("SelectAddInfo", 2, 3),
        Some((
            SELECT_ADD_INFO_OPTIONS_3[2].x,
            SELECT_ADD_INFO_OPTIONS_3[2].y
        ))
    );
    assert_eq!(
        point("selectTreasureDeviceInfo", 1, 2),
        Some((NP_SELECTION_OPTIONS_2[1].x, NP_SELECTION_OPTIONS_2[1].y))
    );
    assert_eq!(
        point("commandTypeSelfTreasureDevice", 2, 3),
        Some((NP_SELECTION_OPTIONS_3[2].x, NP_SELECTION_OPTIONS_3[2].y))
    );
    assert_eq!(point("SelectAddInfo", 2, 2), None);
    assert_eq!(point("SelectAddInfo", 0, 4), None);
    assert_eq!(point("unknown", 0, 2), None);
}

#[test]
fn skill_selection_close_region_maps_supported_dialogs() {
    assert_eq!(
        skill_selection_close_region(SelectionDialogKind::AddInfo).x,
        SELECT_ADD_INFO_CLOSE.x
    );
    assert_eq!(
        skill_selection_close_region(SelectionDialogKind::TreasureDevice).y,
        SELECT_TREASURE_DEVICE_CLOSE.y
    );
    assert_eq!(
        skill_selection_close_region(SelectionDialogKind::SelfTreasureDevice).w,
        COMMAND_TYPE_SELF_TREASURE_DEVICE_CLOSE.w
    );
    assert_eq!(
        selection_dialog_kind("SelectAddInfo"),
        Some(SelectionDialogKind::AddInfo)
    );
    assert!(selection_dialog_kind("unknown").is_none());
}

#[test]
fn skill_post_tap_expectation_prefers_selection_before_target_or_activation() {
    let selection = crate::SkillSelection {
        selection_type: "SelectAddInfo".into(),
        index: 0,
        option_count: Some(2),
        label: None,
    };
    assert!(matches!(
        skill_post_tap_expectation(Some(&selection), Some(SKILL_TARGETS[0]), false),
        SkillPostTapExpectation::SelectionDialog(SelectionDialogKind::AddInfo)
    ));
    assert!(matches!(
        skill_post_tap_expectation(None, Some(SKILL_TARGETS[0]), false),
        SkillPostTapExpectation::TargetPicker
    ));
    assert!(matches!(
        skill_post_tap_expectation(None, None, true),
        SkillPostTapExpectation::OrderChange
    ));
    assert!(matches!(
        skill_post_tap_expectation(None, None, false),
        SkillPostTapExpectation::ActivationStart
    ));
}

#[test]
fn order_change_slot_position_requires_one_front_and_one_back_range() {
    let front = order_change_slot_position(Some("servant_1"), 0..3).unwrap();
    assert_eq!(
        (front.x, front.y),
        (ORDER_CHANGE_SLOTS[0].x, ORDER_CHANGE_SLOTS[0].y)
    );
    let front_probe = order_change_selection_position(Some("servant_1"), 0..3).unwrap();
    approx(front_probe.x, 274.0 / 2560.0);
    approx(front_probe.y, 368.0 / 1440.0);

    let back = order_change_slot_position(Some("servant_4"), 3..6).unwrap();
    assert_eq!(
        (back.x, back.y),
        (ORDER_CHANGE_SLOTS[3].x, ORDER_CHANGE_SLOTS[3].y)
    );
    let back_probe = order_change_selection_position(Some("servant_4"), 3..6).unwrap();
    approx(back_probe.x, 1474.0 / 2560.0);
    approx(back_probe.y, 368.0 / 1440.0);

    assert!(order_change_slot_position(Some("servant_4"), 0..3).is_none());
    assert!(order_change_slot_position(Some("servant_2"), 3..6).is_none());
}

#[test]
fn enemy_target_position_maps_six_2k_reference_points() {
    let expected = [
        (282.0 / 2560.0, 66.0 / 1440.0),
        (682.0 / 2560.0, 66.0 / 1440.0),
        (1082.0 / 2560.0, 66.0 / 1440.0),
        (85.0 / 2560.0, 263.0 / 1440.0),
        (485.0 / 2560.0, 263.0 / 1440.0),
        (885.0 / 2560.0, 263.0 / 1440.0),
    ];

    for (index, (x, y)) in expected.into_iter().enumerate() {
        let point = enemy_target_position(Some(&format!("enemy_{}", index + 1))).unwrap();
        assert!((point.x - x).abs() < f64::EPSILON);
        assert!((point.y - y).abs() < f64::EPSILON);
    }

    assert!(enemy_target_position(None).is_none());
    assert!(enemy_target_position(Some("enemy_7")).is_none());
    assert!(enemy_target_position(Some("servant_1")).is_none());
}

#[test]
fn format_skill_tap_debug_includes_normalized_and_physical_position() {
    assert_eq!(
        format_skill_tap_debug("点击从者技能", Point::new(0.25, 0.5), 2560, 1440),
        "点击从者技能: x=0.250, y=0.500 (640, 720)"
    );
}

#[test]
fn turn_preparation_actions_preserves_configured_row_order() {
    let turn = BattleTurn {
        id: "turn_1".into(),
        preparation_actions: vec![
            Action::Equipment {
                id: "eq_1".into(),
                skill: Some("skill_2".into()),
                target: None,
                target_member_id: None,
                target_servant_id: None,
                target_is_support: false,
                order_change: None,
            },
            Action::Servant {
                id: "sa_1".into(),
                servant: Some("servant_1".into()),
                servant_member_id: None,
                servant_id: None,
                servant_is_support: false,
                skill: Some("skill_3".into()),
                skill_form_id: None,
                skill_selection: None,
                target: Some("servant_2".into()),
                target_member_id: None,
                target_servant_id: None,
                target_is_support: false,
            },
            Action::CommandSpell {
                id: "cs_1".into(),
                spell: Some("restore".into()),
                target: Some("servant_1".into()),
                target_member_id: None,
                target_servant_id: None,
                target_is_support: false,
            },
        ],
        servant_actions: vec![],
        equipment_actions: vec![],
        command_spell_actions: vec![],
        enemy_target: None,
        attack_priority: vec![],
        attack_mode: AttackMode::Normal,
        critical_strategy: CriticalAttackStrategy::default(),
        advanced_card_strategy: AdvancedCardStrategy::default(),
        card_combo: None,
    };

    let kinds: Vec<&str> = turn_preparation_actions(&turn)
        .map(|action| match action {
            Action::Servant { .. } => "servant",
            Action::Equipment { .. } => "equipment",
            Action::CommandSpell { .. } => "commandSpell",
            Action::EnemyTarget { .. } => "enemyTarget",
        })
        .collect();

    assert_eq!(kinds, vec!["equipment", "servant", "commandSpell"]);

    // Blocking #1 guard: both `chapter_clear` (Free / FreeQueue) and `story_clear`
    // forbid Command Spells both in `command_spell_allowed` and scene sanitization,
    // while preserving normal servant/equipment skills and normal farming runs.
    let make_scene = || {
        vec![BattleScene {
            id: "scene_1".into(),
            turns: vec![turn.clone()],
            preparation_actions: vec![],
            servant_actions: vec![],
            equipment_actions: vec![],
            command_spell_actions: vec![],
            enemy_target: None,
            attack_priority: vec![],
        }]
    };
    let project = crate::commands::projects::new_project("测试队".into(), false, Default::default());
    let mut normal_cfg = RunConfig::from_project(&project);
    assert!(command_spell_allowed(&normal_cfg));
    let normal_scenes = sanitize_scenes_for_run_config(&normal_cfg, make_scene());
    assert!(turn_preparation_actions(&normal_scenes[0].turns[0])
        .any(|a| matches!(a, Action::CommandSpell { .. })));

    normal_cfg.chapter_clear = true;
    assert!(!command_spell_allowed(&normal_cfg));
    let sanitized_chapter = sanitize_scenes_for_run_config(&normal_cfg, make_scene());
    assert!(
        !turn_preparation_actions(&sanitized_chapter[0].turns[0])
            .any(|a| matches!(a, Action::CommandSpell { .. })),
        "chapter_clear must strip CommandSpell actions from normal team scenes"
    );
    assert_eq!(sanitized_chapter[0].turns[0].preparation_actions.len(), 2);

    let mut story_cfg = RunConfig::from_project(&project);
    story_cfg.story_clear = true;
    assert!(!command_spell_allowed(&story_cfg));
    let sanitized_story = sanitize_scenes_for_run_config(&story_cfg, make_scene());
    assert!(
        !turn_preparation_actions(&sanitized_story[0].turns[0])
            .any(|a| matches!(a, Action::CommandSpell { .. }))
    );
}

#[test]
fn skill_animation_acceleration_uses_long_press_only_on_streamed_touch() {
    assert_eq!(
        skill_animation_skip_gesture(crate::touch::TouchTiming::Streamed),
        SkillSkipGesture::HoldMs(SKILL_ANIMATION_HOLD_MS)
    );
    assert!(SKILL_ANIMATION_HOLD_MS >= 300 && SKILL_ANIMATION_HOLD_MS <= 600);
    assert_eq!(
        skill_animation_skip_gesture(crate::touch::TouchTiming::CommandBased),
        SkillSkipGesture::Tap
    );
    // Keep the hold point strictly in the safe non-interactive top-right area:
    // well right of enemy 3 (0.423) and left of Command Spell button (0.829).
    assert!(SKIP_ANIMATION_BUTTON.x > 0.55 && SKIP_ANIMATION_BUTTON.x < 0.76);
    assert!(SKIP_ANIMATION_BUTTON.y > 0.05 && SKIP_ANIMATION_BUTTON.y < 0.16);
}

#[test]
fn opening_wave_confirmation_only_precedes_the_first_turn() {
    use super::engine::needs_opening_confirmation;
    let mut state = BattleState::new();
    assert!(needs_opening_confirmation(&state, Some(1), false));
    assert!(!needs_opening_confirmation(&state, Some(2), false));
    assert!(!needs_opening_confirmation(&state, Some(1), true));
    state.executed_turn_key = Some((0, 0));
    assert!(!needs_opening_confirmation(&state, Some(1), false));
    state.executed_turn_key = None;
    state.current_turn_index = 1;
    assert!(!needs_opening_confirmation(&state, Some(1), false));
}

#[test]
fn servant_skill_region_and_cooldown_match_the_hud_without_the_white_counter() {
    for pos in SERVANT_SKILLS.iter().flatten() {
        let rect = skill_slot_luma_region(*pos);
        assert!((rect.x + rect.w / 2. - pos.x).abs() < 1e-10);
        assert!((rect.y - pos.y + 0.036).abs() < 1e-10);
        assert_eq!((rect.w, rect.h), (0.044, 0.050));
        assert!(rect.x > 0. && rect.x + rect.w < 1. && rect.y + rect.h < 1.);
    }
    for (pre, post, expected) in [
        (148., 74., true),
        (100., 72., true),
        (100., 72.001, false),
        (35., 17., true),
        (34.999, 0., false),
        (35., 17.001, false),
        (74., 74., false),
        (35., 37., false),
        (0., 0., false),
    ] {
        assert_eq!(skill_luma_indicates_cooldown(pre, post), expected);
    }
}

#[test]
fn skill_response_never_retries_cancellation_or_confirms_a_black_screen() {
    use SkillPostTapOutcome::*;
    let dark = skill_luma_indicates_cooldown(148., 0.);
    for menu in [None, Some(false)] {
        assert_eq!(skill_poll_outcome(false, false, menu, dark, false), None);
        assert_eq!(
            skill_poll_outcome(false, false, menu, dark, true),
            Some(NotObserved)
        );
    }
    assert_eq!(
        skill_poll_outcome(false, false, Some(true), true, true),
        Some(AlreadyUsed)
    );
    assert_eq!(
        skill_poll_outcome(false, true, Some(false), false, false),
        Some(ProceedWithoutDialog)
    );
    assert_eq!(
        skill_poll_outcome(true, false, Some(true), false, true),
        Some(Cancelled)
    );
    assert_eq!(
        skill_poll_outcome(true, true, Some(true), true, false),
        Some(Cancelled)
    );
}

#[test]
fn untargeted_skill_requires_two_lit_frames_or_a_visible_hud_with_cooldown() {
    use SkillPostTapOutcome::*;
    let mut probe = SkillActivationProbe::default();
    let mut poll = |luma, menu, post, timeout| {
        let e = probe.observe(luma, menu, Some((148., post)));
        skill_poll_outcome(false, e.hidden_twice, e.menu_visible, e.cooldown, timeout)
    };
    assert_eq!(poll(Some(0.), Some(false), 0., false), None);
    assert_eq!(poll(Some(0.), Some(true), 0., false), None);
    assert_eq!(poll(Some(11.99), Some(false), 0., false), None);
    assert_eq!(poll(Some(60.), Some(false), 0., false), None);
    assert_eq!(poll(None, None, 0., false), None);
    assert_eq!(poll(Some(60.), Some(false), 0., false), None);
    assert_eq!(poll(Some(0.), Some(false), 0., false), None);
    assert_eq!(poll(Some(60.), Some(false), 0., false), None);
    assert_eq!(poll(Some(60.), Some(true), 148., false), None);
    assert_eq!(poll(Some(60.), Some(false), 0., false), None);
    assert_eq!(poll(Some(60.), Some(true), 74., false), Some(AlreadyUsed));
    assert_eq!(poll(Some(12.), Some(false), 0., false), None);
    assert_eq!(
        poll(Some(12.), Some(false), 0., false),
        Some(ProceedWithoutDialog)
    );
    for attempt in 0..=1 {
        assert_eq!(poll(Some(90.), Some(true), 148., true), Some(NotObserved));
        assert_eq!(
            decide_unavailable_skill_action(false, attempt, true),
            if attempt == 0 {
                SkillUnavailableAction::RetryTap
            } else {
                SkillUnavailableAction::FailBattle
            }
        );
    }
}

#[test]
fn cancelling_during_skill_animation_never_dispatches_a_timeout_failure() {
    for ready in [true, false] {
        let mut state = RunnerState::Running;
        let wait = SkillWait::after_poll(ready, true);
        assert_eq!(wait, SkillWait::Cancelled);
        assert!(!wait.finish(|| {
            state = runner_lifecycle_transition(
                state.clone(),
                RunnerLifecycleEvent::Failed {
                    message: "等待攻击按钮超时".into(),
                },
            )
            .next;
        }));
        assert_eq!(state, RunnerState::Running);
        assert_eq!(
            runner_lifecycle_transition(state, RunnerLifecycleEvent::StopRequested).next,
            RunnerState::Idle
        );
    }
    let mut failed = false;
    assert!(!SkillWait::after_poll(false, false).finish(|| failed = true));
    assert!(failed);
}

#[test]
fn cancelling_during_master_panel_delay_suppresses_order_change_touch_and_error() {
    let cancel = AtomicBool::new(false);
    let mut taps = vec![];
    let mut state = RunnerState::Running;
    super::runtime::input_if_active(&cancel, || taps.push("panel"));
    cancel.store(true, Ordering::Release);
    let next = super::runtime::input_if_active(&cancel, || {
        taps.push("order-change");
        state = runner_lifecycle_transition(
            state.clone(),
            RunnerLifecycleEvent::Failed {
                message: "点击御主技能失败".into(),
            },
        )
        .next;
    });
    assert!(next.is_none());
    assert_eq!(taps, ["panel"]);
    assert_eq!(state, RunnerState::Running);
}

proptest::proptest! {
    #[test]
    fn prop_skill_cooldown_needs_all_three_bounds(pre in 0u16..=2550, post in 0u16..=2550) {
        let before = f64::from(pre) / 10.;
        let after = f64::from(post) / 10.;
        let observed = skill_luma_indicates_cooldown(before, after);
        if observed {
            proptest::prop_assert!(pre >= 350 && post + 180 <= pre && u32::from(post) * 100 <= u32::from(pre) * 72);
        }
        if pre >= 350 && post + 180 < pre && u32::from(post) * 100 < u32::from(pre) * 72 {
            proptest::prop_assert!(observed);
        }
        proptest::prop_assert!(!skill_luma_indicates_cooldown(before, before));
    }
}
