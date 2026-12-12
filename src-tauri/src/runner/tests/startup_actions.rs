// Startup actions: kept in the parent test module to preserve test names and access.

#[test]
fn grand_startup_skips_precheck_without_conditions_or_backline_swap() {
    let scene = empty_advanced_scene();
    let front_main = grand_config_at(1, 10, "buster", "damage");

    assert!(grand_startup_can_run_before_attack(&scene, &[front_main]));
}

#[test]
fn grand_startup_keeps_attack_precheck_for_backline_auto_order_change() {
    let mut scene = empty_advanced_scene();
    scene.grand_auto_order_change = Some(true);
    let back_main = grand_config_at(4, 10, "buster", "damage");

    assert!(!grand_startup_can_run_before_attack(&scene, &[back_main]));
}

#[test]
fn grand_startup_keeps_attack_precheck_for_command_card_conditions() {
    let mut scene = empty_advanced_scene();
    scene.command_conditions = vec![AdvancedCommandCardCondition {
        slot: 0,
        servant: "servant_1".into(),
        member_id: None,
        servant_id: Some(10),
        is_support: false,
        suit: "buster".into(),
        min_crit_chance: None,
    }];
    let front_main = grand_config_at(1, 10, "buster", "damage");

    assert!(!grand_startup_can_run_before_attack(&scene, &[front_main]));
}

#[test]
fn lancer_auto_order_change_brings_aoe_forward_without_removing_front_single() {
    let cards = vec![
        command_card(0, Some(10), Some("a"), None),
        command_card(1, Some(10), Some("q"), None),
        command_card(2, Some(10), Some("b"), None),
        command_card(3, Some(30), Some("a"), None),
        command_card(4, Some(40), Some("a"), None),
    ];
    let action = grand_auto_order_change_action(
        &cards,
        &[Some(10), Some(30), Some(40)],
        &[false, false, false],
        &[
            GrandServantRuntimeConfig {
                role: "single".into(),
                ..grand_config_at(0, 10, "buster", "damage")
            },
            GrandServantRuntimeConfig {
                role: "aoe".into(),
                ..grand_config_at(4, 20, "arts", "damage")
            },
        ],
        GrandClass::Lancer,
    )
    .unwrap();

    match action {
        Action::Equipment {
            order_change: Some(order_change),
            ..
        } => {
            assert_eq!(order_change.front.as_deref(), Some("servant_2"));
            assert_eq!(order_change.back.as_deref(), Some("servant_5"));
        }
        _ => panic!("expected Lancer auto Order Change action"),
    }
}

#[test]
fn startup_action_selected_slot_resolves_to_current_position_after_auto_order_change() {
    let original_ids = [Some(10), Some(20), Some(30), Some(99), None, None];
    let changed_ids = [Some(99), Some(20), Some(30), Some(10), None, None];
    let swapped_out_source = Action::Servant {
        id: "a1".into(),
        servant: Some("servant_1".into()),
        servant_member_id: None,
        servant_id: None,
        servant_is_support: false,
        skill: Some("skill_1".into()),
        skill_form_id: None,
        skill_selection: None,
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
    };
    let main_grand_source = Action::Servant {
        id: "a4".into(),
        servant: Some("servant_4".into()),
        servant_member_id: None,
        servant_id: None,
        servant_is_support: false,
        skill: Some("skill_1".into()),
        skill_form_id: None,
        skill_selection: None,
        target: Some("servant_2".into()),
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
    };
    let unchanged_source = Action::Servant {
        id: "a2".into(),
        servant: Some("servant_2".into()),
        servant_member_id: None,
        servant_id: None,
        servant_is_support: false,
        skill: Some("skill_1".into()),
        skill_form_id: None,
        skill_selection: None,
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
    };
    let swapped_target = Action::Equipment {
        id: "a3".into(),
        skill: Some("skill_1".into()),
        target: Some("servant_1".into()),
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
        order_change: None,
    };

    assert!(
        resolve_action_to_current_positions(&changed_ids, &original_ids, &swapped_out_source)
            .is_none()
    );
    let resolved =
        resolve_action_to_current_positions(&changed_ids, &original_ids, &main_grand_source)
            .unwrap();
    match resolved {
        Action::Servant {
            servant, target, ..
        } => {
            assert_eq!(servant.as_deref(), Some("servant_1"));
            assert_eq!(target.as_deref(), Some("servant_2"));
        }
        _ => panic!("expected servant action"),
    }
    assert!(
        resolve_action_to_current_positions(&changed_ids, &original_ids, &unchanged_source)
            .is_some()
    );
    assert!(
        resolve_action_to_current_positions(&changed_ids, &original_ids, &swapped_target).is_none()
    );
}

#[test]
fn startup_action_member_id_resolves_after_team_reorder() {
    let original_members = [
        Some(PartyMemberRuntime {
            member_id: Some("slot-a".into()),
            slot_index: 0,
            servant_id: Some(10),
            is_support: false,
        }),
        Some(PartyMemberRuntime {
            member_id: Some("slot-b".into()),
            slot_index: 1,
            servant_id: Some(20),
            is_support: false,
        }),
        None,
        None,
        None,
        None,
    ];
    let changed_members = [
        Some(PartyMemberRuntime {
            member_id: Some("slot-b".into()),
            slot_index: 1,
            servant_id: Some(20),
            is_support: false,
        }),
        Some(PartyMemberRuntime {
            member_id: Some("slot-a".into()),
            slot_index: 0,
            servant_id: Some(10),
            is_support: false,
        }),
        None,
        None,
        None,
        None,
    ];
    let action = Action::Servant {
        id: "startup_member".into(),
        servant: Some("servant_2".into()),
        servant_member_id: Some("slot-b".into()),
        servant_id: Some(20),
        servant_is_support: false,
        skill: Some("skill_1".into()),
        skill_form_id: None,
        skill_selection: Some(crate::SkillSelection {
            selection_type: "SelectAddInfo".into(),
            index: 1,
            option_count: Some(2),
            label: Some("测试选项".into()),
        }),
        target: Some("servant_1".into()),
        target_member_id: Some("slot-a".into()),
        target_servant_id: Some(10),
        target_is_support: false,
    };

    let resolved =
        resolve_action_to_current_member_positions(&changed_members, &original_members, &action)
            .unwrap();

    match resolved {
        Action::Servant {
            servant,
            target,
            skill_selection,
            ..
        } => {
            assert_eq!(servant.as_deref(), Some("servant_1"));
            assert_eq!(target.as_deref(), Some("servant_2"));
            assert_eq!(
                skill_selection
                    .as_ref()
                    .and_then(|selection| selection.label.as_deref()),
                Some("测试选项")
            );
        }
        _ => panic!("expected servant action"),
    }
}

#[test]
fn auto_order_change_startup_flow_replays_control_after_swap() {
    let auto_order_change = Action::Equipment {
        id: "auto_oc".into(),
        skill: Some("skill_3".into()),
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
        order_change: Some(crate::OrderChangeSelection {
            front: Some("servant_1".into()),
            front_member_id: None,
            front_servant_id: None,
            front_is_support: false,
            back: Some("servant_4".into()),
            back_member_id: None,
            back_servant_id: None,
            back_is_support: false,
        }),
    };
    let first_control = Action::Equipment {
        id: "control_1".into(),
        skill: Some("skill_1".into()),
        target: Some("servant_1".into()),
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
        order_change: None,
    };
    let second_control = Action::Equipment {
        id: "control_2".into(),
        skill: Some("skill_2".into()),
        target: Some("servant_2".into()),
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
        order_change: None,
    };
    let startup = Action::Servant {
        id: "startup_1".into(),
        servant: Some("servant_1".into()),
        servant_member_id: None,
        servant_id: None,
        servant_is_support: false,
        skill: Some("skill_1".into()),
        skill_form_id: None,
        skill_selection: None,
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
    };
    let scene = AdvancedBattleScene {
        id: "advanced_scene_1".into(),
        enemy_target: None,
        main_output: None,
        grand_auto_order_change: Some(true),
        command_conditions: Vec::new(),
        control_actions: vec![first_control, second_control],
        turns: vec![crate::AdvancedBattleTurn {
            id: "turn_1".into(),
            grand_card_strategy: None,
            actions: vec![startup],
        }],
        startup_actions: Vec::new(),
        rules: Vec::new(),
    };

    let actions = advanced_startup_flow_actions(&scene, 2, 1, 1, Some(&auto_order_change));
    let ids: Vec<&str> = actions
        .iter()
        .map(|action| match action {
            Action::Servant { id, .. }
            | Action::Equipment { id, .. }
            | Action::CommandSpell { id, .. }
            | Action::EnemyTarget { id, .. } => id.as_str(),
        })
        .collect();

    assert_eq!(ids, vec!["auto_oc", "control_1", "startup_1", "control_2"]);
}

#[test]
fn advanced_startup_flow_interleaves_multi_turn_actions_and_later_controls() {
    let turn_action = |id: &str| Action::EnemyTarget {
        id: id.into(),
        target: None,
    };
    let control_action = |id: &str, order_change| Action::Equipment {
        id: id.into(),
        skill: Some("skill_3".into()),
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
        order_change,
    };
    let scene = AdvancedBattleScene {
        id: "advanced_scene_1".into(),
        enemy_target: None,
        main_output: None,
        grand_auto_order_change: None,
        command_conditions: Vec::new(),
        control_actions: vec![
            control_action("control_1", None),
            control_action(
                "order_change_control_2",
                Some(crate::OrderChangeSelection {
                    front: Some("servant_1".into()),
                    front_member_id: None,
                    front_servant_id: None,
                    front_is_support: false,
                    back: Some("servant_4".into()),
                    back_member_id: None,
                    back_servant_id: None,
                    back_is_support: false,
                }),
            ),
            control_action("control_3", None),
        ],
        turns: vec![
            crate::AdvancedBattleTurn {
                id: "turn_1".into(),
                grand_card_strategy: None,
                actions: vec![turn_action("turn_1")],
            },
            crate::AdvancedBattleTurn {
                id: "turn_2".into(),
                grand_card_strategy: None,
                actions: vec![turn_action("turn_2")],
            },
            crate::AdvancedBattleTurn {
                id: "turn_3".into(),
                grand_card_strategy: None,
                actions: vec![turn_action("turn_3")],
            },
        ],
        startup_actions: Vec::new(),
        rules: Vec::new(),
    };

    let actions = advanced_startup_flow_actions(&scene, 3, 1, 3, None);
    let ids: Vec<&str> = actions
        .iter()
        .map(|action| match action {
            Action::Servant { id, .. }
            | Action::Equipment { id, .. }
            | Action::CommandSpell { id, .. }
            | Action::EnemyTarget { id, .. } => id.as_str(),
        })
        .collect();

    assert_eq!(
        ids,
        vec![
            "control_1",
            "turn_1",
            "order_change_control_2",
            "turn_2",
            "control_3",
            "turn_3",
        ]
    );
}

#[test]
fn advanced_turn_actions_supports_legacy_and_multi_turn_scenes() {
    let legacy_action = Action::EnemyTarget {
        id: "legacy".into(),
        target: Some("enemy_1".into()),
    };
    let mut scene = empty_advanced_scene();
    scene.startup_actions = vec![legacy_action];

    assert_eq!(advanced_turn_actions(&scene, 0).unwrap().len(), 1);
    assert!(advanced_turn_actions(&scene, 1).is_none());

    scene.turns = vec![
        crate::AdvancedBattleTurn {
            id: "turn_1".into(),
            grand_card_strategy: None,
            actions: Vec::new(),
        },
        crate::AdvancedBattleTurn {
            id: "turn_2".into(),
            grand_card_strategy: None,
            actions: vec![Action::EnemyTarget {
                id: "second".into(),
                target: Some("enemy_2".into()),
            }],
        },
    ];

    assert!(advanced_turn_actions(&scene, 0).unwrap().is_empty());
    assert_eq!(advanced_turn_actions(&scene, 1).unwrap().len(), 1);
    assert!(advanced_turn_actions(&scene, 2).is_none());
}
