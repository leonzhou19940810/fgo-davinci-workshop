// Advanced attack: kept in the parent test module to preserve test names and access.

#[test]
fn advanced_rule_matches_np_and_command_groups_with_and_between_types() {
    let rule = AdvancedRule {
        id: "rule".into(),
        np_condition_groups: vec![
            crate::AdvancedNpConditionGroup {
                id: "np1".into(),
                slots: vec![crate::AdvancedNpSlotCondition {
                    servant: "servant_1".into(),
                    ready: false,
                    member_id: None,
                    servant_id: None,
                    is_support: false,
                }],
            },
            crate::AdvancedNpConditionGroup {
                id: "np2".into(),
                slots: vec![crate::AdvancedNpSlotCondition {
                    servant: "servant_2".into(),
                    ready: true,
                    member_id: None,
                    servant_id: None,
                    is_support: false,
                }],
            },
        ],
        command_condition_groups: vec![crate::AdvancedCommandConditionGroup {
            id: "cmd".into(),
            cards: vec![AdvancedCommandCardCondition {
                slot: 0,
                servant: "servant_1".into(),
                suit: "buster".into(),
                min_crit_chance: Some(80),
                member_id: None,
                servant_id: None,
                is_support: false,
            }],
        }],
        actions: vec![],
    };
    let cards = vec![command_card(0, Some(11), Some("b"), Some(80))];
    let nps = vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)];
    let party_ids = [Some(11), Some(22), Some(33)];

    assert!(advanced_rule_matches(
        &rule,
        &cards,
        &nps,
        &party_ids,
        &[false, false, false],
    ));
}

#[test]
fn advanced_rule_rejects_when_command_group_misses_even_if_np_matches() {
    let rule = AdvancedRule {
        id: "rule".into(),
        np_condition_groups: vec![crate::AdvancedNpConditionGroup {
            id: "np".into(),
            slots: vec![crate::AdvancedNpSlotCondition {
                servant: "servant_1".into(),
                ready: true,
                member_id: None,
                servant_id: None,
                is_support: false,
            }],
        }],
        command_condition_groups: vec![crate::AdvancedCommandConditionGroup {
            id: "cmd".into(),
            cards: vec![AdvancedCommandCardCondition {
                slot: 0,
                servant: "servant_1".into(),
                suit: "arts".into(),
                min_crit_chance: Some(90),
                member_id: None,
                servant_id: None,
                is_support: false,
            }],
        }],
        actions: vec![],
    };
    let cards = vec![command_card(0, Some(11), Some("a"), Some(80))];
    let nps = vec![np_slot(0, true)];
    let party_ids = [Some(11), None, None];

    assert!(!advanced_rule_matches(
        &rule,
        &cards,
        &nps,
        &party_ids,
        &[false, false, false],
    ));
}

#[test]
fn ordinary_advanced_mode_uses_the_first_matching_rule_in_configured_order() {
    let cards = vec![
        command_card(0, Some(10), Some("b"), Some(20)),
        command_card(1, Some(20), Some("a"), Some(30)),
        command_card(2, Some(10), Some("q"), Some(40)),
        command_card(3, Some(20), Some("b"), Some(50)),
        command_card(4, Some(10), Some("a"), Some(60)),
    ];
    let members = [
        frontline_member("one", 0, 10, false),
        frontline_member("two", 1, 20, false),
        None,
    ];
    let slot =
        |member_id: &str, slot_index: u32, servant_id: u32, color: &str| GrandCardRuleSlotConfig {
            member_id: Some(member_id.into()),
            slot_index: Some(slot_index),
            servant_id: Some(servant_id),
            is_support: false,
            grand_servant: false,
            kind: "command".into(),
            color: color.into(),
        };
    let strategy = AdvancedCardStrategy {
        avoid_adjacent_same_servant: false,
        custom_rules: vec![
            GrandCardRuleConfig {
                id: "miss".into(),
                name: "不会命中".into(),
                slots: vec![
                    slot("one", 0, 10, "buster"),
                    slot("one", 0, 10, "buster"),
                    slot("one", 0, 10, "buster"),
                ],
            },
            GrandCardRuleConfig {
                id: "match".into(),
                name: "交错规则".into(),
                slots: vec![
                    slot("two", 1, 20, "arts"),
                    slot("one", 0, 10, "quick"),
                    slot("two", 1, 20, "buster"),
                ],
            },
        ],
    };

    let (picks, matched) = choose_ordinary_advanced_picks(&cards, &[], &members, &strategy);

    assert_eq!(pick_labels(&picks), vec!["C1", "C2", "C3"]);
    assert_eq!(matched.as_deref(), Some("交错规则"));
}

#[test]
fn ordinary_advanced_rule_prefers_higher_crit_between_equivalent_cards() {
    let cards = vec![
        command_card(0, Some(10), Some("b"), Some(20)),
        command_card(1, Some(20), Some("a"), Some(40)),
        command_card(2, Some(30), Some("q"), Some(100)),
        command_card(3, Some(10), Some("b"), Some(80)),
    ];
    let members = [
        frontline_member("one", 0, 10, false),
        frontline_member("two", 1, 20, false),
        frontline_member("three", 2, 30, false),
    ];
    let slot =
        |member_id: &str, slot_index: u32, servant_id: u32, color: &str| GrandCardRuleSlotConfig {
            member_id: Some(member_id.into()),
            slot_index: Some(slot_index),
            servant_id: Some(servant_id),
            is_support: false,
            grand_servant: false,
            kind: "command".into(),
            color: color.into(),
        };
    let strategy = AdvancedCardStrategy {
        avoid_adjacent_same_servant: false,
        custom_rules: vec![GrandCardRuleConfig {
            id: "same-card".into(),
            name: "同色卡".into(),
            slots: vec![
                slot("one", 0, 10, "buster"),
                slot("two", 1, 20, "arts"),
                slot("one", 0, 10, "buster"),
            ],
        }],
    };

    let (picks, matched) =
        choose_ordinary_advanced_picks_with_crit(&cards, &[], &members, &strategy, true);

    assert_eq!(pick_labels(&picks), vec!["C3", "C1", "C0"]);
    assert_eq!(matched.as_deref(), Some("同色卡"));
}

#[test]
fn ordinary_advanced_mode_falls_back_to_actionable_command_cards_from_left_to_right() {
    let cards = vec![
        command_card_with_state(0, Some(10), false, true, Some("b"), Some(100)),
        command_card(1, Some(20), Some("a"), Some(30)),
        command_card(2, Some(10), Some("q"), Some(40)),
        command_card(3, Some(20), Some("b"), Some(50)),
        command_card(4, Some(10), Some("a"), Some(60)),
    ];
    let members = [
        frontline_member("one", 0, 10, false),
        frontline_member("two", 1, 20, false),
        None,
    ];

    let (picks, matched) =
        choose_ordinary_advanced_picks(&cards, &[], &members, &AdvancedCardStrategy::default());

    assert_eq!(pick_labels(&picks), vec!["C1", "C2", "C3"]);
    assert_eq!(matched, None);
}

#[test]
fn advanced_enemy_target_is_selected_only_when_scene_first_executes() {
    let mut first = empty_advanced_scene();
    first.enemy_target = Some("enemy_5".into());
    let scenes = [first, empty_advanced_scene()];

    assert_eq!(
        advanced_enemy_target_for_current_scene(&scenes, 0, true),
        Some("enemy_5")
    );
    assert_eq!(
        advanced_enemy_target_for_current_scene(&scenes, 0, false),
        None
    );
    assert_eq!(
        advanced_enemy_target_for_current_scene(&scenes, 1, true),
        None
    );
    assert_eq!(
        advanced_enemy_target_for_current_scene(&scenes, 2, true),
        None
    );
}

#[test]
fn advanced_attack_priority_still_requires_scene_config_used() {
    let scene = normal_scene(
        "scene_1",
        vec![normal_turn(
            vec![],
            vec![AttackCard {
                id: "chain_1".into(),
                card: Some("servant_1_all".into()),
                member_id: None,
                servant_id: None,
                is_support: false,
            }],
        )],
    );

    assert!(attack_priority_for_current_scene(true, false, &[scene], 0, 0).is_none());
}

#[test]
fn advanced_auto_picks_exclude_stunned_command_cards() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card_with_state(0, Some(10), false, true, Some("b"), None),
        command_card_with_state(1, Some(10), false, false, Some("a"), None),
        command_card_with_state(2, Some(20), false, false, Some("q"), None),
        command_card_with_state(3, Some(20), false, false, Some("b"), None),
    ];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &[],
        &[Some(10), Some(20), None],
        &[false, false, false],
        &[],
        &GrandCardStrategy::default(),
    );

    assert_eq!(pick_labels(&picks), vec!["C2", "C3", "C1"]);
}

#[test]
fn advanced_auto_picks_prefer_higher_crit_between_equivalent_cards() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("b"), Some(20)),
        command_card(1, Some(20), Some("a"), Some(40)),
        command_card(2, Some(30), Some("q"), Some(60)),
        command_card(3, Some(10), Some("b"), Some(80)),
        command_card(4, Some(40), Some("q"), Some(100)),
    ];

    let picks = choose_advanced_auto_picks_with_crit(
        &scene,
        &cards,
        &[],
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &[],
        &GrandCardStrategy::default(),
        GrandClass::Saber,
        true,
    );

    assert!(pick_labels(&picks).contains(&"C3".to_string()));
    assert!(!pick_labels(&picks).contains(&"C0".to_string()));
}

#[test]
fn advanced_auto_picks_fill_leftmost_stunned_card_when_actionable_cards_are_short() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card_with_state(0, None, false, true, Some("b"), None),
        command_card_with_state(1, Some(10), false, false, Some("a"), None),
        command_card_with_state(2, Some(20), false, false, Some("q"), None),
        command_card_with_state(3, None, false, true, Some("b"), None),
    ];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &[],
        &[Some(10), Some(20), None],
        &[false, false, false],
        &[],
        &GrandCardStrategy::default(),
    );

    assert_eq!(pick_labels(&picks), vec!["C2", "C1", "C0"]);
}

#[test]
fn advanced_auto_np_output_prefers_ready_np_and_arts_cards() {
    let scene = AdvancedBattleScene {
        id: "advanced_scene_1".into(),
        enemy_target: None,
        main_output: Some(crate::AdvancedMainOutput {
            member_id: None,
            servant: Some("servant_1".into()),
            servant_id: None,
            is_support: false,
            output_type: Some(AdvancedOutputType::Np),
            np_card: Some("arts".into()),
        }),
        grand_auto_order_change: None,
        command_conditions: Vec::new(),
        control_actions: Vec::new(),
        turns: Vec::new(),
        startup_actions: Vec::new(),
        rules: Vec::new(),
    };
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(10), Some("a"), None),
        command_card(2, Some(20), Some("a"), None),
        command_card(3, Some(30), Some("q"), None),
        command_card(4, Some(30), Some("b"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &[],
        &GrandCardStrategy::default(),
    );

    assert!(picks
        .iter()
        .any(|pick| matches!(pick, Pick::Np { slot: 0, .. })));
    assert!(picks
        .iter()
        .any(|pick| matches!(pick, Pick::Card { slot: 1, .. })));
    assert!(picks
        .iter()
        .any(|pick| matches!(pick, Pick::Card { slot: 2, .. })));
}

#[test]
fn alternating_normal_and_grand_strategy_defaults_and_roundtrip() {
    let ordinary: AdvancedCardStrategy = serde_json::from_str(r#"{"customRules":[]}"#).unwrap();
    let grand: GrandCardStrategy = serde_json::from_str("{}").unwrap();
    assert!(!ordinary.avoid_adjacent_same_servant && !grand.avoid_adjacent_same_servant);
    let enabled: GrandCardStrategy =
        serde_json::from_str(r#"{"avoidAdjacentSameServant":true}"#).unwrap();
    assert_eq!(
        serde_json::to_value(enabled).unwrap()["avoidAdjacentSameServant"],
        true
    );
}

#[test]
fn alternating_commands_prefer_other_slot_and_fall_back_without_dropping_cards() {
    let mut cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(10), Some("b"), None),
        command_card(2, Some(10), Some("a"), None),
        command_card_with_support(3, Some(10), true, Some("a"), None),
    ];
    let members = [
        frontline_member("owned", 0, 10, false),
        frontline_member("friend", 1, 10, true),
        None,
    ];
    let mut strategy = AdvancedCardStrategy::default();
    let pick = |cards: &[CommandCardMatch], strategy: &AdvancedCardStrategy| {
        pick_labels(&choose_ordinary_advanced_picks(cards, &[], &members, strategy).0)
    };
    assert_eq!(pick(&cards, &strategy), ["C0", "C1", "C2"]);
    strategy.avoid_adjacent_same_servant = true;
    assert_eq!(pick(&cards, &strategy), ["C0", "C3", "C2"]);
    cards[3].is_stunned = true;
    assert_eq!(pick(&cards, &strategy), ["C0", "C1", "C2"]);
}

#[test]
fn adjacent_preference_keeps_fixed_np_and_first_matching_rule() {
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(10), Some("a"), None),
        command_card(2, Some(20), Some("a"), None),
    ];
    let mut strategy = custom_strategy(GrandCardRuleConfig {
        id: "a".into(),
        name: "固定宝具".into(),
        slots: vec![
            custom_rule_slot(Some(10), "np", "any"),
            custom_rule_slot(None, "command", "any"),
            custom_rule_slot(None, "command", "any"),
        ],
    });
    strategy.avoid_adjacent_same_servant = true;
    let pick = |strategy: &GrandCardStrategy| {
        pick_labels(&choose_advanced_auto_picks(
            &empty_advanced_scene(),
            &cards,
            &[np_slot(0, true)],
            &[Some(10), Some(20), None],
            &[false; 3],
            &[grand_config(10, "buster", "damage")],
            strategy,
        ))
    };
    let labels = pick(&strategy);
    assert_eq!(&labels[..2], ["NP0", "C2"]);
    assert!(matches!(labels[2].as_str(), "C0" | "C1"));
    strategy.custom_rules[0].slots[1] = custom_rule_slot(Some(10), "command", "buster");
    assert_eq!(pick(&strategy), ["NP0", "C0", "C2"]);
}
