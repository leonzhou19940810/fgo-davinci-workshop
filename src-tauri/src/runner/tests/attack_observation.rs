// Attack observation: kept in the parent test module to preserve test names and access.

#[test]
fn stuck_selection_test_only_consumes_at_third_attack_pick() {
    use fault_injection::should_consume_stuck_selection_test as should_consume;

    assert!(!should_consume("Attack", 0));
    assert!(!should_consume("Attack", 1));
    assert!(should_consume("Attack", 2));
    assert!(!should_consume("Battle", 2));
}

#[test]
fn retry_picks_replace_np_that_is_no_longer_ready() {
    let picks = vec![
        Pick::Np {
            slot: 2,
            point: Point::new(0.0, 0.0),
            from_priority: "servant_3_np".into(),
        },
        Pick::Card {
            slot: 0,
            point: Point::new(0.0, 0.0),
            servant_id: Some(10),
            suit: Some("a".into()),
            from_priority: None,
        },
        Pick::Card {
            slot: 1,
            point: Point::new(0.0, 0.0),
            servant_id: Some(20),
            suit: Some("b".into()),
            from_priority: None,
        },
    ];
    let cards = (0..5)
        .map(|slot| command_card(slot, Some(10 + slot), Some("a"), None))
        .collect::<Vec<_>>();
    let nps = vec![np_slot(2, false)];

    let refreshed = refresh_retry_picks_for_np_state(&picks, &cards, &nps, false);

    assert_eq!(refreshed.len(), 3);
    assert!(matches!(refreshed[0], Pick::Card { slot: 2, .. }));
    assert_eq!(pick_labels(&refreshed), vec!["C2", "C0", "C1"]);
}

#[test]
fn attack_log_command_cards_keep_slot_suit_and_servant_id() {
    let mut cards = vec![
        command_card(0, Some(309), Some("q"), None),
        command_card(1, None, Some("b"), None),
        command_card(2, Some(16), None, None),
    ];
    cards[1].is_stunned = true;

    assert_eq!(
        command_cards_log_meta(&cards),
        vec![
            AttackLogCommandCard {
                slot: 0,
                suit: Some("q".into()),
                servant_id: Some(309),
                is_support: false,
                is_stunned: false,
            },
            AttackLogCommandCard {
                slot: 1,
                suit: Some("b".into()),
                servant_id: None,
                is_support: false,
                is_stunned: true,
            },
            AttackLogCommandCard {
                slot: 2,
                suit: None,
                servant_id: Some(16),
                is_support: false,
                is_stunned: false,
            },
        ]
    );
}

#[test]
fn attack_log_meta_serializes_selected_pick_in_camel_case() {
    let meta = AttackLogMeta {
        front_servant_ids: [Some(284), Some(16), Some(309)],
        candidate_servant_ids: Some(vec![284, 16, 309]),
        command_cards: None,
        ready_np_slots: Some(vec![2]),
        selected_pick: Some(AttackLogSelectedPick {
            step: 1,
            total: 3,
            from_priority: Some("servant_3_np".into()),
            kind: AttackLogPickKind::Np,
            slot: 2,
            suit: None,
            servant_id: Some(309),
        }),
    };

    let json = serde_json::to_value(meta).unwrap();

    assert_eq!(
        json,
        serde_json::json!({
            "frontServantIds": [284, 16, 309],
            "candidateServantIds": [284, 16, 309],
            "readyNpSlots": [2],
            "selectedPick": {
                "step": 1,
                "total": 3,
                "fromPriority": "servant_3_np",
                "kind": "np",
                "slot": 2,
                "servantId": 309
            }
        })
    );
}

#[test]
fn command_card_owner_detection_retries_until_all_five_cards_have_owners() {
    let cards = vec![
        command_card(0, None, Some("a"), None),
        command_card(1, None, Some("q"), None),
    ];
    assert!(should_retry_command_card_owner_detection(
        &cards,
        &[10, 20],
        3
    ));

    let partial_owner = vec![
        command_card(0, None, Some("a"), None),
        command_card(1, Some(10), Some("q"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(10), Some("a"), None),
        command_card(4, Some(20), Some("q"), None),
    ];
    assert!(should_retry_command_card_owner_detection(
        &partial_owner,
        &[10, 20],
        3
    ));

    let complete = vec![
        command_card(0, Some(10), Some("a"), None),
        command_card(1, Some(10), Some("q"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(10), Some("a"), None),
        command_card(4, Some(20), Some("q"), None),
    ];
    assert!(!should_retry_command_card_owner_detection(
        &complete,
        &[10, 20],
        3
    ));

    let stunned_without_owner = vec![
        command_card_with_state(0, None, false, true, Some("a"), None),
        command_card(1, Some(10), Some("q"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(10), Some("a"), None),
        command_card(4, Some(20), Some("q"), None),
    ];
    assert!(!should_retry_command_card_owner_detection(
        &stunned_without_owner,
        &[10, 20],
        3
    ));

    assert!(!should_retry_command_card_owner_detection(&cards, &[], 3));
    assert!(should_retry_command_card_owner_detection(&[], &[10], 3));
}

#[test]
fn command_card_owner_detection_allows_unknown_owners_with_fewer_than_three_configured_servants() {
    let partial_owner = vec![
        command_card(0, None, Some("a"), None),
        command_card(1, Some(10), Some("q"), None),
        command_card(2, Some(20), Some("b"), None),
        command_card(3, Some(10), Some("a"), None),
        command_card(4, Some(20), Some("q"), None),
    ];

    assert!(!should_retry_command_card_owner_detection(
        &partial_owner,
        &[10, 20],
        2
    ));
}

#[test]
fn command_card_candidates_expand_from_frontline_to_all_six_members() {
    let front = [Some(10), Some(20), Some(30)];
    let full = [Some(10), Some(20), Some(30), Some(40), Some(20), Some(50)];

    assert_eq!(command_card_candidate_ids(&front), vec![10, 20, 30]);
    assert_eq!(command_card_candidate_ids(&full), vec![10, 20, 30, 40, 50]);
}

#[test]
fn command_card_visibility_waits_for_all_five_suits_without_requiring_owner() {
    let partial = vec![
        command_card(0, None, Some("a"), None),
        command_card(1, None, Some("q"), None),
    ];
    assert!(!command_cards_visible(&partial));

    let mut missing_suit = vec![
        command_card(0, None, Some("a"), None),
        command_card(1, None, Some("q"), None),
        command_card(2, None, Some("b"), None),
        command_card(3, None, Some("a"), None),
        command_card(4, None, None, None),
    ];
    for card in &mut missing_suit {
        card.icon_region = Some(rect());
    }
    assert!(!command_cards_visible(&missing_suit));

    let mut visible_without_owners = vec![
        command_card(0, None, Some("a"), None),
        command_card(1, None, Some("q"), None),
        command_card(2, None, Some("b"), None),
        command_card(3, None, Some("a"), None),
        command_card(4, None, Some("q"), None),
    ];
    for card in &mut visible_without_owners {
        card.icon_region = Some(rect());
    }
    assert!(command_cards_visible(&visible_without_owners));
    assert!(should_retry_command_card_owner_detection(
        &visible_without_owners,
        &[10, 20],
        3
    ));
}

#[test]
fn unavailable_np_replacements_skip_planned_cards_and_prefer_actionable_cards() {
    let picks = vec![
        Pick::Np {
            slot: 0,
            point: Point::new(0.1, 0.1),
            from_priority: "servant_1_np".into(),
        },
        Pick::Card {
            slot: 1,
            point: Point::new(0.3, 0.7),
            servant_id: Some(10),
            suit: Some("a".into()),
            from_priority: None,
        },
        Pick::Card {
            slot: 3,
            point: Point::new(0.7, 0.7),
            servant_id: Some(20),
            suit: Some("b".into()),
            from_priority: None,
        },
    ];
    let cards = vec![
        command_card_with_state(0, Some(30), false, true, Some("q"), None),
        command_card(1, Some(10), Some("a"), None),
        command_card(2, Some(20), Some("q"), None),
        command_card(3, Some(20), Some("b"), None),
        command_card(4, Some(30), Some("a"), None),
    ];

    let replacements: Vec<Pick> = replacement_command_card_picks(&picks, &cards)
        .into_iter()
        .collect();

    assert_eq!(pick_labels(&replacements), vec!["C2", "C4", "C0"]);
}

#[test]
fn plain_turn_retry_skips_np_reads_and_clears_stale_gauges() {
    use crate::commands::settings::NoblePhantasmDetectionMode::{Card, Gauge, GaugeBeforeAttack};
    for mode in [GaugeBeforeAttack, Gauge, Card] {
        let mut runner = story_gauge_retry_runner(0);
        runner.config.noble_phantasm_detection_mode = mode;
        assert!(!runner.is_story_clear_overtime_turn());
        for cached in [None, Some(vec![np_slot(0, true)])] {
            runner.battle.pre_attack_nps = cached;
            let nps = runner.read_noble_phantasms_for_retry().unwrap().unwrap();
            assert!(nps.is_empty());
            assert!(runner.battle.pre_attack_nps.is_none());
            assert_eq!(*runner.state.lock().unwrap(), RunnerState::Running);
        }
    }
}

fn story_gauge_retry_runner(turn: usize) -> Runner {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.story_clear = true;
    config.noble_phantasm_detection_mode =
        crate::commands::settings::NoblePhantasmDetectionMode::GaugeBeforeAttack;
    let mut runner = Runner::cancel_on_detection(config, &run);
    let np = AttackCard {
        id: "np3".into(),
        card: Some("servant_3_np".into()),
        member_id: None,
        servant_id: None,
        is_support: false,
    };
    runner.scenes = vec![normal_scene(
        "wave",
        vec![
            normal_turn(vec![], vec![]),
            normal_turn(vec![], vec![np]),
            normal_turn(vec![], vec![]),
        ],
    )];
    runner.battle.current_turn_index = turn;
    runner
}

fn assert_retry_requires_pre_attack_gauge(runner: &mut Runner) {
    runner.battle.pre_attack_nps = None;
    assert!(runner.read_noble_phantasms_for_retry().unwrap().is_none());
    assert!(matches!(
        &*runner.state.lock().unwrap(),
        RunnerState::Error { message } if message.contains("重试时读取攻击前宝具条")
    ));
}

#[test]
fn configured_np_turn_retry_fails_without_pre_attack_gauge() {
    let mut runner = story_gauge_retry_runner(1);
    assert!(!runner.is_story_clear_overtime_turn());
    assert_retry_requires_pre_attack_gauge(&mut runner);
}

#[test]
fn story_overtime_retry_requires_pre_attack_gauge_and_prioritizes_ready_np() {
    let mut runner = story_gauge_retry_runner(3);
    assert!(runner.is_story_clear_overtime_turn());
    runner.battle.pre_attack_nps =
        Some(vec![np_slot(0, true), np_slot(1, false), np_slot(2, false)]);
    let nps = runner.read_noble_phantasms_for_retry().unwrap().unwrap();
    let cards = (0..5)
        .map(|slot| command_card(slot, None, Some("a"), None))
        .collect::<Vec<_>>();
    let mut stale = Vec::new();
    fill_remaining(&mut stale, &cards, &mut HashSet::new(), false);
    let picks = runner.retry_attack_picks(&stale, &cards, &[None; 3], &nps);
    assert_eq!(pick_labels(&picks), ["NP0", "C0", "C1"]);
    assert_eq!(*runner.state.lock().unwrap(), RunnerState::Running);
    assert_retry_requires_pre_attack_gauge(&mut runner);
}

#[test]
fn stuck_normal_attack_reselects_newly_ready_np_from_current_turn() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let config = serde_json::from_value(minimal_run_config_json()).unwrap();
    let mut runner = Runner::cancel_on_detection(config, &run);
    let priority = vec![AttackCard {
        id: "np".into(),
        card: Some("servant_3_np".into()),
        member_id: None,
        servant_id: None,
        is_support: false,
    }];
    runner.scenes = vec![normal_scene(
        "wave",
        vec![normal_turn(vec![], vec![]), normal_turn(vec![], priority)],
    )];
    runner.battle.current_turn_index = 1;
    let cards = (0..5)
        .map(|slot| command_card(slot, None, Some("a"), None))
        .collect::<Vec<_>>();
    let mut stale = Vec::new();
    fill_remaining(&mut stale, &cards, &mut HashSet::new(), false);
    assert_eq!(pick_labels(&stale), ["C0", "C1", "C2"]);
    let ids = [Some(10), Some(20), Some(30)];
    let ready = [np_slot(2, true)];
    let picks = runner.retry_attack_picks(&stale, &cards, &ids, &ready);
    assert_eq!(pick_labels(&picks), ["NP2", "C0", "C1"]);
    let other = runner.retry_attack_picks(&stale, &cards, &ids, &[np_slot(0, true)]);
    assert_eq!(pick_labels(&other), pick_labels(&stale));
    runner.advanced_mode = true;
    let advanced = runner.retry_attack_picks(&stale, &cards, &ids, &ready);
    assert_eq!(pick_labels(&advanced), pick_labels(&stale));
}

#[test]
fn stuck_story_overtime_attack_reuses_all_np_priority() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.story_clear = true;
    let mut runner = Runner::cancel_on_detection(config, &run);
    let priority = vec![AttackCard {
        id: "np3".into(),
        card: Some("servant_3_np".into()),
        member_id: None,
        servant_id: None,
        is_support: false,
    }];
    runner.scenes = vec![normal_scene("wave", vec![normal_turn(vec![], priority)])];
    runner.battle.current_turn_index = 1;
    assert!(runner.is_story_clear_overtime_turn());
    let cards = (0..5)
        .map(|slot| command_card(slot, None, Some("a"), None))
        .collect::<Vec<_>>();
    let mut stale = Vec::new();
    fill_remaining(&mut stale, &cards, &mut HashSet::new(), false);
    let ready = [np_slot(0, true), np_slot(2, true)];
    let picks = runner.retry_attack_picks(&stale, &cards, &[None; 3], &ready);
    assert_eq!(pick_labels(&picks), ["NP0", "C0", "NP2"]);
}

#[test]
fn stuck_attack_after_order_change_distinguishes_support_from_identical_owned_servant() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(1));
    let mut config: RunConfig = serde_json::from_value(minimal_run_config_json()).unwrap();
    config.servant_selections = [10, 42, 30]
        .into_iter()
        .enumerate()
        .map(|(slot, id)| ServantSlotConfig {
            slot_index: slot as u32,
            servant_id: id,
            member_id: None,
        })
        .collect();
    config.support_servant_id = Some(42);
    config.support_slot_index = Some(3);
    let mut runner = Runner::cancel_on_detection(config, &run);
    let swap = Action::Equipment {
        id: "swap".into(),
        skill: Some("skill_3".into()),
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
        order_change: Some(crate::OrderChangeSelection {
            front: Some("servant_1".into()),
            front_member_id: None,
            front_servant_id: Some(10),
            front_is_support: false,
            back: Some("servant_4".into()),
            back_member_id: None,
            back_servant_id: Some(42),
            back_is_support: true,
        }),
    };
    let priority = [
        ("servant_1_np", true),
        ("servant_1_arts", true),
        ("servant_2_arts", false),
    ]
    .into_iter()
    .map(|(card, is_support)| AttackCard {
        id: card.into(),
        card: Some(card.into()),
        member_id: None,
        servant_id: Some(42),
        is_support,
    })
    .collect();
    runner.scenes = vec![normal_scene(
        "wave",
        vec![normal_turn(vec![swap], priority)],
    )];
    runner.battle.executed_turn_key = Some((0, 0));
    let ids = runner
        .normal_current_party_members()
        .map(|m| m.and_then(|m| m.servant_id));
    assert_eq!(ids, [Some(42), Some(42), Some(30)]);
    let cards = [
        command_card_with_support(0, Some(42), false, Some("a"), None),
        command_card_with_support(1, Some(30), false, Some("b"), None),
        command_card_with_support(2, Some(42), true, Some("a"), None),
    ];
    let mut stale = Vec::new();
    fill_remaining(&mut stale, &cards, &mut HashSet::new(), false);
    let picks = runner.retry_attack_picks(&stale, &cards, &ids, &[np_slot(0, true)]);
    assert_eq!(pick_labels(&picks), ["NP0", "C2", "C0"]);
}
