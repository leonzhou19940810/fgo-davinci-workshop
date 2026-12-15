// Grand strategies: kept in the parent test module to preserve test names and access.

#[test]
fn grand_auto_order_change_targets_front_servant_with_most_cards() {
    let cards = vec![
        command_card(0, Some(20), Some("a"), None),
        command_card(1, Some(10), Some("q"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(30), Some("a"), None),
        command_card(4, Some(10), Some("b"), None),
    ];
    for grand_class in [GrandClass::Saber, GrandClass::Caster] {
        let action = grand_auto_order_change_action(
            &cards,
            &[Some(10), Some(20), Some(30)],
            &[false, false, false],
            &[grand_config_at(4, 99, "buster", "damage")],
            grand_class,
        )
        .unwrap();

        match action {
            Action::Equipment {
                skill,
                order_change: Some(order_change),
                ..
            } => {
                assert_eq!(skill.as_deref(), Some("skill_3"));
                assert_eq!(order_change.front.as_deref(), Some("servant_1"));
                assert_eq!(order_change.back.as_deref(), Some("servant_5"));
            }
            _ => panic!("expected auto Order Change action"),
        }
    }
}

#[test]
fn grand_auto_order_change_skips_when_main_grand_is_frontline() {
    let cards = vec![command_card(0, Some(99), Some("a"), None)];
    assert!(grand_auto_order_change_action(
        &cards,
        &[Some(99), Some(20), Some(30)],
        &[false, false, false],
        &[grand_config_at(0, 99, "buster", "damage")],
        GrandClass::Saber,
    )
    .is_none());
}

#[test]
fn grand_auto_picks_fill_leftmost_stunned_card_when_actionable_cards_are_short() {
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
        &[grand_config(10, "buster", "damage")],
        &GrandCardStrategy::default(),
    );

    assert_eq!(picks.len(), 3);
    assert_eq!(pick_labels(&picks)[2], "C0");
}

#[test]
fn grand_auto_order_change_uses_support_ownership_when_counting_cards() {
    let cards = vec![
        command_card_with_support(0, Some(20), false, Some("a"), None),
        command_card_with_support(1, Some(10), true, Some("b"), None),
        command_card_with_support(2, Some(10), true, Some("q"), None),
    ];

    let action = grand_auto_order_change_action(
        &cards,
        &[Some(20), Some(10), Some(30)],
        &[false, true, false],
        &[grand_config_at(4, 99, "buster", "damage")],
        GrandClass::Saber,
    )
    .unwrap();

    match action {
        Action::Equipment {
            order_change: Some(order_change),
            ..
        } => {
            assert_eq!(order_change.front.as_deref(), Some("servant_2"));
            assert!(order_change.front_is_support);
        }
        _ => panic!("expected auto Order Change action"),
    }
}

#[test]
fn grand_auto_main_exquisite_damage_puts_np_last() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("q"), None),
        command_card(1, Some(10), Some("a"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(30), Some("q"), None),
        command_card(4, Some(30), Some("a"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)];
    let grands = vec![grand_config(10, "buster", "damage")];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "C1", "NP0"]);
}

#[test]
fn grand_auto_main_np_color_chain_places_np_last() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(10), Some("b"), None),
        command_card(2, Some(20), Some("a"), None),
        command_card(3, Some(30), Some("q"), None),
        command_card(4, Some(30), Some("a"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)];
    let grands = vec![grand_config(10, "buster", "np")];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "C1", "NP0"]);
}

#[test]
fn grand_auto_fallback_uses_deputy_np_as_overcharge_before_main_np() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("a"), None),
        command_card(1, Some(20), Some("q"), None),
        command_card(2, Some(30), Some("b"), None),
        command_card(3, Some(30), Some("b"), None),
        command_card(4, Some(30), Some("b"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "arts", "np"),
        grand_config(20, "quick", "damage"),
    ];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
    );

    assert_eq!(pick_labels(&picks), vec!["NP1", "C0", "NP0"]);
}

/// Reproduces the real-world Iori (id 405, buster NP) hand:
/// front [405, 7, 8] with hand [a/8, a/405, a/8, b/7, a/7] and NP1
/// (slot 0) ready. The hand can form a tier-3 "same-color arts +
/// has main 405" combo, but main NP is buster and only 1 buster
/// card is available, so the NP cannot fit any same-color chain.
/// Pre-fix the picker chose the all-arts combo and let the ready
/// main NP rot. With the new "main NP ready" tier, the picker must
/// include NP0 in the final picks.
#[test]
fn grand_auto_fires_ready_main_np_when_color_does_not_fit_same_color_chain() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(8), Some("a"), None),
        command_card(1, Some(405), Some("a"), None),
        command_card(2, Some(8), Some("a"), None),
        command_card(3, Some(7), Some("b"), None),
        command_card(4, Some(7), Some("a"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)];
    let grands = vec![grand_config(405, "buster", "damage")];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &nps,
        &[Some(405), Some(7), Some(8)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
    );

    assert!(
        picks
            .iter()
            .any(|pick| matches!(pick, Pick::Np { slot: 0, .. })),
        "picker dropped the ready main NP: {:?}",
        pick_labels(&picks)
    );
}

/// A ready main NP must outrank a deputy three-card same-color
/// chain, even though tier-4 deputy chains used to score above any
/// non-main combo. Front party: [10 (main), 20 (deputy), 30].
/// Hand contains a clean three-arts deputy chain plus the main NP
/// alone with no support cards from main, so the ONLY way to fire
/// the main NP is to give up the deputy chain.
#[test]
fn grand_auto_main_np_outranks_deputy_three_card_chain() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(20), Some("a"), None),
        command_card(1, Some(20), Some("a"), None),
        command_card(2, Some(20), Some("a"), None),
        command_card(3, Some(30), Some("b"), None),
        command_card(4, Some(30), Some("q"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "buster", "damage"),
        grand_config_at(1, 20, "arts", "np"),
    ];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
    );

    assert!(
        picks
            .iter()
            .any(|pick| matches!(pick, Pick::Np { slot: 0, .. })),
        "main NP was not fired: {:?}",
        pick_labels(&picks)
    );
}

#[test]
fn grand_auto_respects_custom_exquisite_brave_chain_priority_order() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(20), Some("a"), None),
        command_card(1, Some(20), Some("b"), None),
        command_card(2, Some(20), Some("q"), None),
        command_card(3, Some(30), Some("a"), None),
        command_card(4, Some(30), Some("q"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "buster", "damage"),
        grand_config_at(1, 20, "arts", "np"),
    ];
    let strategy = GrandCardStrategy {
        avoid_adjacent_same_servant: false,
        chain_priority: vec![
            GrandChainPriorityItem::DeputyBraveChain,
            GrandChainPriorityItem::MainReadyNp,
            GrandChainPriorityItem::MainBraveChain,
            GrandChainPriorityItem::MainColorChain,
            GrandChainPriorityItem::DeputyColorChain,
            GrandChainPriorityItem::Fallback,
        ],
        custom_rules: Vec::new(),
    };
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &strategy,
    );

    assert_eq!(pick_labels(&picks), vec!["C1", "C0", "C2"]);
}

/// A ready DEPUTY NP, on its own, must NOT outrank a main same-
/// color chain (tier 3). Only the main NP gets the priority bump,
/// because the user expectation of "fire NP instead of charging
/// it" is specifically about the main output.
#[test]
fn grand_auto_deputy_ready_np_does_not_outrank_main_same_color_chain() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("a"), None),
        command_card(1, Some(10), Some("a"), None),
        command_card(2, Some(30), Some("a"), None),
        command_card(3, Some(30), Some("b"), None),
        command_card(4, Some(30), Some("q"), None),
    ];
    let nps = vec![np_slot(0, false), np_slot(1, true), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "arts", "np"),
        grand_config_at(1, 20, "buster", "damage"),
    ];
    let picks = choose_advanced_auto_picks(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
    );

    let labels = pick_labels(&picks);
    assert!(
        !labels.iter().any(|label| label == "NP1"),
        "deputy NP should not displace main same-color chain: {:?}",
        labels
    );
}
