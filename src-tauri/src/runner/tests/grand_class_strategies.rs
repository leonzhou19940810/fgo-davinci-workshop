// Grand class strategies: kept in the parent test module to preserve test names and access.

#[test]
fn berserker_grand_auto_main_np_color_chain_clicks_np_last() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(20), Some("b"), None),
        command_card(1, Some(30), Some("b"), None),
        command_card(2, Some(10), Some("a"), None),
        command_card(3, Some(30), Some("q"), None),
        command_card(4, Some(20), Some("a"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)];
    let grands = vec![grand_config(10, "buster", "damage")];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "C1", "NP0"]);
}

#[test]
fn lancer_grand_dual_np_prefers_exquisite_chain_and_fixed_np_order() {
    let picks = lancer_picks(
        vec![
            command_card(0, Some(30), Some("b"), None),
            command_card(1, Some(20), Some("q"), None),
            command_card(2, Some(10), Some("q"), None),
        ],
        vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)],
        "buster",
        "arts",
    );

    assert_eq!(pick_labels(&picks), vec!["NP1", "NP0", "C2"]);
}

#[test]
fn lancer_grand_dual_np_prefers_same_color_then_owner_priority() {
    let same_color = lancer_picks(
        vec![
            command_card(0, Some(20), Some("a"), None),
            command_card(1, Some(10), Some("a"), None),
            command_card(2, Some(10), Some("b"), None),
        ],
        vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)],
        "arts",
        "arts",
    );
    assert_eq!(pick_labels(&same_color), vec!["NP1", "NP0", "C1"]);

    let fallback = lancer_picks(
        vec![
            command_card(0, Some(20), Some("a"), None),
            command_card(1, Some(10), Some("b"), None),
            command_card(2, Some(30), Some("a"), None),
        ],
        vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)],
        "buster",
        "arts",
    );
    assert_eq!(pick_labels(&fallback), vec!["NP1", "NP0", "C1"]);
}

#[test]
fn lancer_grand_single_ready_np_uses_single_aoe_other_and_a_q_b_filler_order() {
    let picks = lancer_picks(
        vec![
            command_card(0, Some(20), Some("a"), None),
            command_card(1, Some(10), Some("b"), None),
            command_card(2, Some(10), Some("q"), None),
            command_card(3, Some(10), Some("a"), None),
            command_card(4, Some(30), Some("a"), None),
        ],
        vec![np_slot(0, false), np_slot(1, true), np_slot(2, false)],
        "buster",
        "arts",
    );

    assert_eq!(pick_labels(&picks), vec!["NP1", "C3", "C2"]);
}

#[test]
fn lancer_grand_ignores_non_grand_np_and_uses_command_cards_when_grand_nps_unready() {
    let picks = lancer_picks(
        vec![
            command_card(0, Some(20), Some("a"), None),
            command_card(1, Some(10), Some("b"), None),
            command_card(2, Some(10), Some("q"), None),
            command_card(3, Some(10), Some("a"), None),
            command_card(4, Some(30), Some("a"), None),
        ],
        vec![np_slot(0, false), np_slot(1, false), np_slot(2, true)],
        "buster",
        "arts",
    );

    assert_eq!(pick_labels(&picks), vec!["C3", "C2", "C1"]);
}

#[test]
fn lancer_grand_incomplete_hand_keeps_owner_and_a_q_b_priority() {
    let picks = lancer_picks(
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(10), Some("a"), None),
        ],
        Vec::new(),
        "buster",
        "arts",
    );

    assert_eq!(pick_labels(&picks), vec!["C1", "C0"]);
}

#[test]
fn extra_grand_dual_np_prefers_same_color_and_main_deputy_order() {
    for grand_class in [
        GrandClass::Extra1Fire,
        GrandClass::Assassin,
        GrandClass::Archer,
        GrandClass::Rider,
        GrandClass::Caster,
    ] {
        let picks = extra_picks(
            grand_class,
            vec![
                command_card(0, Some(30), Some("q"), None),
                command_card(1, Some(10), Some("a"), None),
                command_card(2, Some(20), Some("a"), None),
            ],
            vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)],
            vec![
                grand_config(10, "arts", "damage"),
                grand_config_at(1, 20, "arts", "damage"),
            ],
        );

        assert_eq!(pick_labels(&picks), vec!["NP0", "NP1", "C1"]);
    }
}

#[test]
fn shared_default_dual_np_prefers_exquisite_before_unrestricted_filler() {
    for grand_class in [
        GrandClass::Archer,
        GrandClass::Rider,
        GrandClass::Caster,
        GrandClass::Assassin,
        GrandClass::Extra1Fire,
        GrandClass::Extra1Earth,
        GrandClass::Extra2Wind,
        GrandClass::Extra2Water,
    ] {
        let picks = extra_picks(
            grand_class,
            vec![
                command_card(0, Some(30), Some("b"), None),
                command_card(1, Some(20), Some("q"), None),
                command_card(2, Some(30), Some("b"), None),
            ],
            vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)],
            vec![
                grand_config(10, "arts", "damage"),
                grand_config_at(1, 20, "buster", "damage"),
            ],
        );

        assert_eq!(pick_labels(&picks), vec!["NP0", "NP1", "C1"]);
    }
}

#[test]
fn shared_default_dual_np_fallback_precedes_main_brave_chain() {
    let picks = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("a"), None),
            command_card(1, Some(10), Some("a"), None),
            command_card(2, Some(30), Some("a"), None),
        ],
        vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)],
        vec![
            grand_config(10, "arts", "damage"),
            grand_config_at(1, 20, "buster", "damage"),
        ],
    );

    assert_eq!(pick_labels(&picks), vec!["NP0", "NP1", "C0"]);
}

#[test]
fn extra_grand_main_np_prefers_same_color_brave_chain_before_fallback() {
    for grand_class in [
        GrandClass::Extra2Wind,
        GrandClass::Assassin,
        GrandClass::Archer,
        GrandClass::Caster,
    ] {
        let picks = extra_picks(
            grand_class,
            vec![
                command_card(0, Some(10), Some("a"), None),
                command_card(1, Some(10), Some("a"), None),
                command_card(2, Some(20), Some("a"), None),
                command_card(3, Some(30), Some("a"), None),
            ],
            vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)],
            vec![
                grand_config(10, "arts", "damage"),
                grand_config_at(1, 20, "arts", "damage"),
            ],
        );

        assert_eq!(pick_labels(&picks), vec!["NP0", "C0", "C1"]);
    }
}

#[test]
fn shared_default_main_brave_prefers_exquisite_before_unrestricted_cards() {
    let picks = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(10), Some("q"), None),
            command_card(2, Some(30), Some("a"), None),
            command_card(3, Some(30), Some("a"), None),
            command_card(4, Some(30), Some("b"), None),
        ],
        vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)],
        vec![grand_config(10, "arts", "damage")],
    );

    assert_eq!(pick_labels(&picks), vec!["NP0", "C0", "C1"]);

    let unrestricted = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(10), Some("b"), None),
            command_card(2, Some(30), Some("a"), None),
            command_card(3, Some(30), Some("a"), None),
            command_card(4, Some(30), Some("q"), None),
        ],
        vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)],
        vec![grand_config(10, "arts", "damage")],
    );

    assert_eq!(pick_labels(&unrestricted), vec!["NP0", "C0", "C1"]);
}

#[test]
fn shared_default_main_np_uses_same_then_exquisite_then_unrestricted_cards() {
    let same_color = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("a"), None),
            command_card(1, Some(30), Some("a"), None),
            command_card(2, Some(30), Some("b"), None),
            command_card(3, Some(30), Some("q"), None),
        ],
        vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)],
        vec![grand_config(10, "arts", "damage")],
    );
    assert_eq!(pick_labels(&same_color), vec!["NP0", "C0", "C1"]);

    let exquisite = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(30), Some("q"), None),
            command_card(2, Some(30), Some("b"), None),
            command_card(3, Some(30), Some("q"), None),
        ],
        vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)],
        vec![grand_config(10, "arts", "damage")],
    );
    assert_eq!(pick_labels(&exquisite), vec!["NP0", "C0", "C1"]);

    let unrestricted = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(30), Some("b"), None),
            command_card(2, Some(30), Some("b"), None),
            command_card(3, Some(30), Some("b"), None),
        ],
        vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)],
        vec![grand_config(10, "arts", "damage")],
    );
    assert_eq!(pick_labels(&unrestricted), vec!["NP0", "C0", "C1"]);
}

#[test]
fn shared_default_deputy_np_uses_same_then_exquisite_then_unrestricted_cards() {
    let same_color = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("a"), None),
            command_card(1, Some(20), Some("a"), None),
            command_card(2, Some(30), Some("b"), None),
            command_card(3, Some(30), Some("q"), None),
        ],
        vec![np_slot(0, false), np_slot(1, true), np_slot(2, false)],
        vec![
            grand_config(10, "arts", "damage"),
            grand_config_at(1, 20, "arts", "damage"),
        ],
    );
    assert_eq!(pick_labels(&same_color), vec!["NP1", "C0", "C1"]);

    let exquisite = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("a"), None),
            command_card(1, Some(30), Some("q"), None),
            command_card(2, Some(30), Some("b"), None),
        ],
        vec![np_slot(0, false), np_slot(1, true), np_slot(2, false)],
        vec![
            grand_config(10, "arts", "damage"),
            grand_config_at(1, 20, "buster", "damage"),
        ],
    );
    assert_eq!(pick_labels(&exquisite), vec!["NP1", "C0", "C1"]);

    let unrestricted = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(10), Some("b"), None),
            command_card(2, Some(20), Some("b"), None),
            command_card(3, Some(30), Some("b"), None),
        ],
        vec![np_slot(0, false), np_slot(1, true), np_slot(2, false)],
        vec![
            grand_config(10, "arts", "damage"),
            grand_config_at(1, 20, "arts", "damage"),
        ],
    );
    assert_eq!(pick_labels(&unrestricted), vec!["NP1", "C0", "C1"]);
}

#[test]
fn shared_default_command_cards_use_same_then_exquisite_then_unrestricted() {
    let same_color = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(10), Some("b"), None),
            command_card(2, Some(30), Some("b"), None),
            command_card(3, Some(30), Some("a"), None),
            command_card(4, Some(30), Some("q"), None),
        ],
        Vec::new(),
        vec![grand_config(10, "arts", "damage")],
    );
    assert_eq!(pick_labels(&same_color), vec!["C0", "C1", "C2"]);

    let exquisite = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(10), Some("a"), None),
            command_card(2, Some(30), Some("q"), None),
            command_card(3, Some(30), Some("b"), None),
        ],
        Vec::new(),
        vec![grand_config(10, "arts", "damage")],
    );
    assert_eq!(pick_labels(&exquisite), vec!["C0", "C1", "C2"]);

    let unrestricted = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("b"), None),
            command_card(1, Some(10), Some("q"), None),
            command_card(2, Some(30), Some("b"), None),
            command_card(3, Some(30), Some("q"), None),
        ],
        Vec::new(),
        vec![grand_config(10, "arts", "damage")],
    );
    assert_eq!(pick_labels(&unrestricted), vec!["C0", "C1", "C2"]);
}

#[test]
fn shared_default_caster_original_hand_picks_arts_chain_with_main_np() {
    let picks = extra_picks(
        GrandClass::Caster,
        vec![
            command_card(0, Some(10), Some("a"), None),
            command_card(1, Some(30), Some("q"), None),
            command_card(2, Some(30), Some("a"), None),
            command_card(3, Some(30), Some("a"), None),
            command_card(4, Some(30), Some("b"), None),
        ],
        vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)],
        vec![grand_config(10, "arts", "damage")],
    );

    assert_eq!(pick_labels(&picks), vec!["NP0", "C0", "C2"]);
}

#[test]
fn shared_default_main_np_exquisite_chain_uses_available_cards() {
    for grand_class in [
        GrandClass::Extra1Earth,
        GrandClass::Assassin,
        GrandClass::Archer,
        GrandClass::Caster,
    ] {
        let picks = extra_picks(
            grand_class,
            vec![
                command_card(0, Some(30), Some("a"), None),
                command_card(1, Some(10), Some("b"), None),
                command_card(2, Some(30), Some("q"), None),
                command_card(3, Some(30), Some("a"), None),
            ],
            vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)],
            vec![grand_config(10, "buster", "damage")],
        );

        assert_eq!(pick_labels(&picks), vec!["NP0", "C0", "C2"]);
    }
}

#[test]
fn shared_default_fallback_prefers_main_then_deputy_then_other_and_b_a_q() {
    for grand_class in [
        GrandClass::Extra2Water,
        GrandClass::Assassin,
        GrandClass::Archer,
        GrandClass::Caster,
    ] {
        let picks = extra_picks(
            grand_class,
            vec![
                command_card(0, Some(30), None, None),
                command_card(1, Some(20), Some("b"), None),
                command_card(2, Some(10), Some("q"), None),
                command_card(3, Some(30), Some("q"), None),
                command_card(4, Some(10), Some("b"), None),
            ],
            Vec::new(),
            vec![
                grand_config(10, "buster", "damage"),
                grand_config_at(1, 20, "buster", "damage"),
            ],
        );

        assert_eq!(pick_labels(&picks), vec!["C4", "C2", "C1"]);
    }
}

#[test]
fn assassin_grand_uses_default_np_fallbacks_and_incomplete_hand_order() {
    let grands = vec![
        grand_config(10, "buster", "damage"),
        grand_config_at(1, 20, "arts", "damage"),
    ];
    let cards = vec![
        command_card(0, Some(30), Some("b"), None),
        command_card(1, Some(20), Some("b"), None),
        command_card(2, Some(10), Some("q"), None),
        command_card(3, Some(10), Some("a"), None),
    ];
    for (main_ready, deputy_ready, expected) in [
        (true, true, vec!["NP0", "NP1", "C2"]),
        (true, false, vec!["NP0", "C2", "C3"]),
        (false, true, vec!["NP1", "C2", "C1"]),
    ] {
        let picks = extra_picks(
            GrandClass::Assassin,
            cards.clone(),
            vec![np_slot(0, main_ready), np_slot(1, deputy_ready)],
            grands.clone(),
        );
        assert_eq!(pick_labels(&picks), expected);
    }
    let picks = extra_picks(
        GrandClass::Assassin,
        vec![
            command_card(0, Some(10), Some("q"), None),
            command_card(1, Some(10), Some("b"), None),
        ],
        Vec::new(),
        grands,
    );
    assert_eq!(pick_labels(&picks), vec!["C1", "C0"]);
}

#[test]
fn berserker_grand_auto_main_np_color_chain_prioritizes_grand_any_slots() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(30), Some("b"), None),
        command_card(1, Some(10), Some("b"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(30), Some("b"), None),
        command_card(4, Some(30), Some("a"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "buster", "damage"),
        grand_config_at(1, 20, "arts", "damage"),
    ];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C1", "C2", "NP0"]);
}

#[test]
fn berserker_grand_auto_main_np_outranks_deputy_np_color_chain() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("a"), None),
        command_card(1, Some(10), Some("a"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(30), Some("b"), None),
        command_card(4, Some(30), Some("a"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "arts", "damage"),
        grand_config_at(1, 20, "buster", "damage"),
    ];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "C1", "NP0"]);
}

#[test]
fn berserker_grand_auto_main_np_ready_prioritizes_grand_free_cards() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(20), Some("q"), None),
        command_card(2, Some(30), Some("b"), None),
        command_card(3, Some(30), Some("q"), None),
        command_card(4, Some(30), Some("b"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, false), np_slot(2, true)];
    let grands = vec![
        grand_config(10, "arts", "damage"),
        grand_config_at(1, 20, "buster", "damage"),
    ];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "C1", "NP0"]);
}

#[test]
fn berserker_grand_auto_main_np_color_chain_places_ready_deputy_np_second() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(20), Some("q"), None),
        command_card(2, Some(30), Some("b"), None),
        command_card(3, Some(30), Some("q"), None),
        command_card(4, Some(30), Some("q"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "buster", "damage"),
        grand_config_at(1, 20, "buster", "damage"),
    ];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "NP1", "NP0"]);
}

#[test]
fn berserker_grand_auto_main_np_ready_places_ready_deputy_np_second() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("b"), None),
        command_card(1, Some(20), Some("q"), None),
        command_card(2, Some(30), Some("b"), None),
        command_card(3, Some(30), Some("q"), None),
        command_card(4, Some(30), Some("q"), None),
    ];
    let nps = vec![np_slot(0, true), np_slot(1, true), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "arts", "damage"),
        grand_config_at(1, 20, "buster", "damage"),
    ];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C0", "NP1", "NP0"]);
}

#[test]
fn berserker_grand_auto_deputy_np_color_chain_outranks_main_other_same_color_without_main_np() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("a"), None),
        command_card(1, Some(10), Some("a"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(30), Some("b"), None),
        command_card(4, Some(30), Some("a"), None),
    ];
    let nps = vec![np_slot(0, false), np_slot(1, true), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "arts", "damage"),
        grand_config_at(1, 20, "buster", "damage"),
    ];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C3", "C2", "NP1"]);
}

#[test]
fn berserker_grand_auto_other_same_color_runs_when_main_np_is_unavailable() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(10), Some("a"), None),
        command_card(1, Some(20), Some("a"), None),
        command_card(2, Some(30), Some("a"), None),
        command_card(3, Some(20), Some("b"), None),
        command_card(4, Some(30), Some("q"), None),
    ];
    let nps = vec![np_slot(0, false), np_slot(1, false), np_slot(2, false)];
    let grands = vec![grand_config(10, "quick", "damage")];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C1", "C2", "C0"]);
}

#[test]
fn berserker_grand_auto_exquisite_chain_uses_buster_arts_quick_slot_order() {
    let scene = empty_advanced_scene();
    let cards = vec![
        command_card(0, Some(30), Some("q"), None),
        command_card(1, Some(20), Some("a"), None),
        command_card(2, Some(30), Some("b"), None),
        command_card(3, Some(10), Some("q"), None),
        command_card(4, Some(20), Some("a"), None),
    ];
    let nps = vec![np_slot(0, false), np_slot(1, false), np_slot(2, false)];
    let grands = vec![
        grand_config(10, "buster", "damage"),
        grand_config_at(1, 20, "arts", "damage"),
    ];
    let picks = choose_advanced_auto_picks_with_grand_class(
        &scene,
        &cards,
        &nps,
        &[Some(10), Some(20), Some(30)],
        &[false, false, false],
        &grands,
        &GrandCardStrategy::default(),
        GrandClass::Berserker,
    );

    assert_eq!(pick_labels(&picks), vec!["C2", "C1", "C3"]);
}
