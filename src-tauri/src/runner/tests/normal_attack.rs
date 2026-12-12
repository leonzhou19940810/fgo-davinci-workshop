// Normal attack: kept in the parent test module to preserve test names and access.

#[test]
fn normal_priority_skips_missing_chain_card_then_uses_fallbacks() {
    let priority = vec![
        AttackCard {
            id: "chain_1".into(),
            card: Some("servant_1_buster".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_2".into(),
            card: Some("servant_1_np".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_3".into(),
            card: Some("servant_1_arts".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "fallback_1".into(),
            card: Some("servant_2_quick".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
    ];
    let cards = vec![
        command_card(0, Some(10), Some("a"), None),
        command_card(1, Some(20), Some("q"), None),
    ];
    let nps = vec![np_slot(0, true)];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert_eq!(pick_labels(&picks), vec!["C1", "NP0", "C0"]);
}

#[test]
fn normal_priority_preserves_chain_order_between_duplicate_card_colors_and_np() {
    let priority = vec![
        AttackCard {
            id: "chain_1".into(),
            card: Some("servant_1_buster".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_2".into(),
            card: Some("servant_1_np".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_3".into(),
            card: Some("servant_1_buster".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
    ];
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(10), Some("b"), None),
    ];
    let nps = vec![np_slot(0, true)];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "NP0", "C1"]);
}

#[test]
fn normal_priority_prefers_higher_crit_between_same_member_and_color() {
    let priority = vec![AttackCard {
        id: "chain_1".into(),
        card: Some("servant_1_buster".into()),
        member_id: None,
        servant_id: None,
        is_support: false,
    }];
    let cards = vec![
        command_card(0, Some(10), Some("b"), Some(20)),
        command_card(1, Some(20), Some("a"), Some(100)),
        command_card(3, Some(10), Some("b"), Some(80)),
    ];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority_with_crit(
        &priority,
        &cards,
        &[],
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
        true,
    );

    assert_eq!(pick_labels(&picks), vec!["C3"]);
}

#[test]
fn normal_fallback_prefers_higher_crit_between_same_member_and_color() {
    let cards = vec![
        command_card(0, Some(10), Some("b"), Some(20)),
        command_card(1, Some(20), Some("a"), Some(40)),
        command_card(2, Some(30), Some("q"), Some(60)),
        command_card(3, Some(10), Some("b"), Some(80)),
    ];
    let mut picks = Vec::new();
    let mut used_cards = HashSet::new();

    fill_remaining(&mut picks, &cards, &mut used_cards, true);

    assert_eq!(pick_labels(&picks), vec!["C3", "C1", "C2"]);
}

#[test]
fn normal_preference_keeps_slot_order_when_equivalent_crit_is_unrecognized() {
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(20), Some("a"), Some(40)),
        command_card(3, Some(10), Some("b"), Some(80)),
    ];
    let mut picks = Vec::new();
    let mut used_cards = HashSet::new();

    fill_remaining(&mut picks, &cards, &mut used_cards, true);

    assert_eq!(pick_labels(&picks), vec!["C0", "C1", "C3"]);
}

#[test]
fn normal_priority_all_matches_any_suit_for_servant() {
    let priority = vec![AttackCard {
        id: "chain_1".into(),
        card: Some("servant_1_all".into()),
        member_id: None,
        servant_id: None,
        is_support: false,
    }];
    let cards = vec![
        command_card(0, Some(20), Some("b"), None),
        command_card(1, Some(10), Some("q"), None),
        command_card(2, Some(10), Some("a"), None),
    ];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &[],
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert_eq!(pick_labels(&picks), vec!["C1"]);
}

#[test]
fn normal_priority_empty_fixed_slot_inherits_previous_non_np_rule() {
    let priority = vec![
        AttackCard {
            id: "chain_1".into(),
            card: Some("servant_1_np".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_2".into(),
            card: Some("servant_1_all".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_3".into(),
            card: None,
            member_id: None,
            servant_id: None,
            is_support: false,
        },
    ];
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(20), Some("b"), None),
        command_card(2, Some(10), Some("a"), None),
        command_card(3, Some(20), Some("a"), None),
        command_card(4, Some(10), Some("q"), None),
    ];
    let nps = vec![np_slot(0, true)];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert_eq!(pick_labels(&picks), vec!["NP0", "C0", "C2"]);
}

#[test]
fn normal_priority_fills_missed_first_fixed_slot_in_place() {
    let priority = vec![
        AttackCard {
            id: "chain_1".into(),
            card: Some("servant_3_np".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_2".into(),
            card: Some("servant_3_all".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_3".into(),
            card: Some("servant_3_all".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
    ];
    let cards = vec![
        command_card(0, Some(284), Some("a"), None),
        command_card(1, Some(309), Some("b"), None),
        command_card(2, Some(37), Some("a"), None),
        command_card(3, Some(309), Some("q"), None),
        command_card(4, Some(37), Some("a"), None),
    ];
    let nps = vec![np_slot(0, true)];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &nps,
        &[Some(284), Some(37), Some(309)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "C1", "C3"]);
}

#[test]
fn normal_fallback_priority_repeats_before_next_fallback() {
    let priority = vec![
        AttackCard {
            id: "chain_1".into(),
            card: Some("servant_1_buster".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_2".into(),
            card: Some("servant_1_np".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_3".into(),
            card: Some("servant_1_arts".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "fallback_1".into(),
            card: Some("servant_1_all".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "fallback_2".into(),
            card: Some("servant_2_all".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
    ];
    let cards = vec![
        command_card(0, Some(20), Some("b"), None),
        command_card(1, Some(10), Some("a"), None),
        command_card(2, Some(10), Some("q"), None),
        command_card(3, Some(20), Some("b"), None),
        command_card(4, Some(10), Some("q"), None),
    ];
    let nps = vec![np_slot(0, false)];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert_eq!(pick_labels(&picks), vec!["C2", "C4", "C1"]);
}

#[test]
fn normal_fallback_fills_missing_fixed_chain_slot_before_ready_nps() {
    let priority = vec![
        AttackCard {
            id: "chain_1".into(),
            card: Some("servant_1_arts".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_2".into(),
            card: Some("servant_1_np".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "chain_3".into(),
            card: Some("servant_2_np".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "fallback_1".into(),
            card: Some("servant_2_arts".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
        AttackCard {
            id: "fallback_2".into(),
            card: Some("servant_3_arts".into()),
            member_id: None,
            servant_id: None,
            is_support: false,
        },
    ];
    let cards = vec![command_card(0, Some(30), Some("a"), None)];
    let nps = vec![np_slot(0, true), np_slot(1, true)];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "NP0", "NP1"]);
}

#[test]
fn pick_by_priority_distinguishes_owned_and_support_cards_with_same_servant_id() {
    let cards = vec![
        command_card_with_support(0, Some(309), false, Some("a"), None),
        command_card_with_support(1, Some(309), true, Some("a"), None),
    ];
    let priority = vec![AttackCard {
        id: "atk_1".into(),
        card: Some("servant_1_arts".into()),
        member_id: None,
        servant_id: Some(309),
        is_support: true,
    }];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &[],
        &[Some(309), None, None],
        &[true, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert_eq!(picks.len(), 1);
    match &picks[0] {
        Pick::Card {
            slot, servant_id, ..
        } => {
            assert_eq!(*slot, 1);
            assert_eq!(*servant_id, Some(309));
        }
        _ => panic!("expected command card pick"),
    }
}

#[test]
fn command_card_priority_uses_stunned_cards_only_when_no_actionable_match_exists() {
    let cards = vec![
        command_card_with_state(0, Some(309), false, true, Some("a"), None),
        command_card_with_state(1, Some(309), false, false, Some("a"), None),
        command_card_with_state(2, Some(309), false, false, Some("b"), None),
    ];
    let priority = vec![AttackCard {
        id: "atk_1".into(),
        card: Some("servant_1_arts".into()),
        member_id: None,
        servant_id: Some(309),
        is_support: false,
    }];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();

    let picks = pick_by_priority(
        &priority,
        &cards,
        &[],
        &[Some(309), None, None],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );

    assert!(matches!(picks.first(), Some(Pick::Card { slot: 1, .. })));

    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();
    let only_stunned = vec![command_card_with_state(
        0,
        Some(309),
        false,
        true,
        Some("a"),
        None,
    )];
    let picks = pick_by_priority(
        &priority,
        &only_stunned,
        &[],
        &[Some(309), None, None],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );
    assert!(matches!(picks.first(), Some(Pick::Card { slot: 0, .. })));
}

#[test]
fn command_card_fillers_use_stunned_cards_only_after_actionable_cards() {
    let cards = vec![
        command_card_with_state(0, Some(1), false, true, Some("a"), None),
        command_card_with_state(1, Some(1), false, false, Some("a"), None),
        command_card_with_state(2, Some(1), false, false, Some("a"), None),
    ];
    let mut used_cards = HashSet::new();
    let mut fixed = [None, None, None];

    fill_empty_pick_slots(&mut fixed, &cards, &mut used_cards, false);
    assert!(matches!(fixed[0], Some(Pick::Card { slot: 1, .. })));
    assert!(matches!(fixed[1], Some(Pick::Card { slot: 2, .. })));
    assert!(matches!(fixed[2], Some(Pick::Card { slot: 0, .. })));

    let mut remaining = Vec::new();
    let mut used_cards = HashSet::new();
    fill_remaining(&mut remaining, &cards, &mut used_cards, false);
    assert!(matches!(remaining[0], Pick::Card { slot: 1, .. }));
    assert!(matches!(remaining[1], Pick::Card { slot: 2, .. }));
    assert!(matches!(remaining[2], Pick::Card { slot: 0, .. }));
}

#[test]
fn normal_mode_uses_other_actionable_cards_before_a_stunned_priority_target() {
    let all_cards = vec![
        // C1 Oberon Arts; C2/C3 Morgan Arts/Quick (stunned); C4 Oberon
        // Buster; C5 Nocnaree Quick. With a "Morgan, any card" rule, the
        // normal cards must fill left-to-right as C1, C4, C5.
        command_card_with_state(0, Some(304), false, false, Some("a"), None),
        command_card_with_state(1, Some(309), false, true, Some("a"), None),
        command_card_with_state(2, Some(309), false, true, Some("q"), None),
        command_card_with_state(3, Some(304), false, false, Some("b"), None),
        command_card_with_state(4, Some(383), false, false, Some("q"), None),
    ];
    let actionable = actionable_command_cards(&all_cards);
    let priority = vec![AttackCard {
        id: "atk_1".into(),
        card: Some("servant_1_all".into()),
        member_id: None,
        servant_id: Some(309),
        is_support: false,
    }];
    let mut used_cards = HashSet::new();
    let mut used_nps = HashSet::new();
    let mut picks = pick_by_priority(
        &priority,
        &actionable,
        &[],
        &[Some(309), Some(304), Some(383)],
        &[false, false, false],
        &mut used_cards,
        &mut used_nps,
    );
    fill_remaining(&mut picks, &actionable, &mut used_cards, false);

    assert_eq!(pick_labels(&picks), vec!["C0", "C3", "C4"]);
}
