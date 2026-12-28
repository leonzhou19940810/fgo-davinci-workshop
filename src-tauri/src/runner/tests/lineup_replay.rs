// Lineup replay: kept in the parent test module to preserve test names and access.

#[test]
fn normal_current_party_ids_apply_executed_order_change_before_attack() {
    let scene = normal_scene(
        "scene_1",
        vec![normal_turn(
            vec![Action::Equipment {
                id: "eq_1".into(),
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
            }],
            vec![],
        )],
    );

    let party_ids = normal_current_party_ids_from(
        [Some(10), Some(20), Some(30), Some(40), None, None],
        &[scene],
        0,
        0,
        Some((0, 0)),
    );

    assert_eq!(party_ids, [Some(40), Some(20), Some(30)]);
}

#[test]
fn normal_current_party_ids_apply_previous_scene_np_retreat_before_attack() {
    let scene_1 = normal_scene(
        "scene_1",
        vec![normal_turn(
            vec![],
            vec![AttackCard {
                id: "atk_1".into(),
                card: Some("servant_2_np".into()),
                member_id: None,
                servant_id: None,
                is_support: false,
            }],
        )],
    );
    let scene_2 = normal_scene("scene_2", vec![normal_turn(vec![], vec![])]);

    let party_ids = normal_current_party_ids_from(
        [Some(284), Some(16), Some(315), Some(211), None, None],
        &[scene_1, scene_2],
        1,
        0,
        Some((1, 0)),
    );

    assert_eq!(party_ids, [Some(284), Some(211), Some(315)]);
}

#[test]
fn normal_current_party_ids_replace_matsunaga_after_his_np() {
    let scene = normal_scene(
        "scene_1",
        vec![
            normal_turn(
                vec![],
                vec![AttackCard {
                    id: "matsunaga_np".into(),
                    card: Some("servant_2_np".into()),
                    member_id: None,
                    servant_id: None,
                    is_support: false,
                }],
            ),
            normal_turn(vec![], vec![]),
        ],
    );
    let initial = [Some(284), Some(486), Some(315), Some(211), None, None];

    assert_eq!(
        normal_current_party_ids_from(initial, std::slice::from_ref(&scene), 0, 0, Some((0, 0))),
        [Some(284), Some(486), Some(315)]
    );
    assert_eq!(
        normal_current_party_ids_from(initial, &[scene], 0, 1, Some((0, 1))),
        [Some(284), Some(211), Some(315)]
    );
}

#[test]
fn normal_current_party_ids_do_not_apply_current_scene_np_before_attack() {
    let scene = normal_scene(
        "scene_1",
        vec![normal_turn(
            vec![],
            vec![AttackCard {
                id: "atk_1".into(),
                card: Some("servant_2_np".into()),
                member_id: None,
                servant_id: None,
                is_support: false,
            }],
        )],
    );

    let party_ids = normal_current_party_ids_from(
        [Some(284), Some(16), Some(315), Some(211), None, None],
        &[scene],
        0,
        0,
        Some((0, 0)),
    );

    assert_eq!(party_ids, [Some(284), Some(16), Some(315)]);
}

#[test]
fn normal_current_party_ids_do_not_repeat_last_turn_prep_after_configured_turns() {
    let scene = normal_scene(
        "scene_1",
        vec![
            normal_turn(vec![], vec![]),
            normal_turn(
                vec![Action::Equipment {
                    id: "eq_1".into(),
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
                }],
                vec![],
            ),
        ],
    );

    let party_ids = normal_current_party_ids_from(
        [Some(10), Some(20), Some(30), Some(40), None, None],
        &[scene],
        0,
        2,
        None,
    );

    assert_eq!(party_ids, [Some(40), Some(20), Some(30)]);
}

#[test]
fn normal_current_party_ids_apply_previous_scene_end_of_turn_skill_exit() {
    let scene_1 = normal_scene(
        "scene_1",
        vec![normal_turn(
            vec![Action::Servant {
                id: "sa_1".into(),
                servant: Some("servant_1".into()),
                servant_member_id: None,
                servant_id: None,
                servant_is_support: false,
                skill: Some("skill_3".into()),
                skill_form_id: None,
                skill_selection: None,
                target: None,
                target_member_id: None,
                target_servant_id: None,
                target_is_support: false,
            }],
            vec![],
        )],
    );
    let scene_2 = normal_scene("scene_2", vec![normal_turn(vec![], vec![])]);

    let party_ids = normal_current_party_ids_from(
        [Some(315), Some(434), Some(384), Some(11), Some(22), None],
        &[scene_1, scene_2],
        1,
        0,
        Some((1, 0)),
    );

    assert_eq!(party_ids, [Some(11), Some(434), Some(384)]);
}

#[test]
fn party_lineup_change_swaps_support_from_configured_back_slot() {
    let mut ids = [Some(8), Some(434), Some(384), Some(11), Some(22), Some(999)];
    let action = Action::Equipment {
        id: "a1".into(),
        skill: Some("skill_3".into()),
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
        order_change: Some(crate::OrderChangeSelection {
            front: Some("servant_2".into()),
            front_member_id: None,
            front_servant_id: None,
            front_is_support: false,
            back: Some("servant_6".into()),
            back_member_id: None,
            back_servant_id: None,
            back_is_support: false,
        }),
    };

    apply_party_lineup_change(&mut ids, &action);

    assert_eq!(
        ids,
        [Some(8), Some(999), Some(384), Some(11), Some(22), Some(434)]
    );
}

#[test]
fn party_lineup_change_does_not_apply_end_of_turn_skill_by_default() {
    let mut ids = [Some(388), Some(434), Some(384), Some(11), Some(22), None];
    let action = Action::Servant {
        id: "a1".into(),
        servant: Some("servant_1".into()),
        servant_member_id: None,
        servant_id: None,
        servant_is_support: false,
        skill: Some("skill_2".into()),
        skill_form_id: None,
        skill_selection: None,
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
    };

    apply_party_lineup_change(&mut ids, &action);

    assert_eq!(
        ids,
        [Some(388), Some(434), Some(384), Some(11), Some(22), None]
    );
}

#[test]
fn party_lineup_change_applies_end_of_turn_servant_skill_withdraw_rule() {
    let mut ids = [Some(388), Some(434), Some(384), Some(11), Some(22), None];
    let action = Action::Servant {
        id: "a1".into(),
        servant: Some("servant_1".into()),
        servant_member_id: None,
        servant_id: None,
        servant_is_support: false,
        skill: Some("skill_2".into()),
        skill_form_id: None,
        skill_selection: None,
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
    };

    apply_party_lineup_change_at(&mut ids, &action, ChangeOrderTiming::EndOfTurn);

    assert_eq!(
        ids,
        [Some(11), Some(434), Some(384), Some(22), Some(388), None]
    );
}

#[test]
fn miss_crane_np_moves_to_reserve_tail_and_preserves_member_identity() {
    let original = [
        frontline_member("merlin", 0, 150, false),
        frontline_member("crane-support", 1, 307, true),
        frontline_member("waver", 2, 37, false),
        frontline_member("crane-owned", 3, 307, false),
        frontline_member("mash", 4, 1, false),
        frontline_member("altria", 5, 2, false),
    ];
    let mut members = original.clone();
    let mut counts = HashMap::new();
    let card: AttackCard = serde_json::from_value(serde_json::json!({
        "id": "crane-np", "card": "servant_2_np"
    }))
    .unwrap();
    apply_attack_card_member_lineup_change(&mut members, &card, &mut counts);
    assert_eq!(
        members,
        [
            original[0].clone(),
            original[3].clone(),
            original[2].clone(),
            original[4].clone(),
            original[5].clone(),
            original[1].clone(),
        ]
    );
    assert_eq!(counts.get(original[1].as_ref().unwrap()), Some(&1));
    assert!(!counts.contains_key(original[3].as_ref().unwrap()));
}

#[test]
fn miss_crane_np_retreat_handles_partial_reserves_and_frontline_restrictions() {
    for (initial, expected) in [
        (
            [Some(307), Some(150), Some(37), None, Some(1), Some(2)],
            [Some(1), Some(150), Some(37), Some(2), Some(307), None],
        ),
        (
            [Some(307), Some(150), Some(37), None, None, Some(1)],
            [Some(1), Some(150), Some(37), Some(307), None, None],
        ),
        (
            [Some(307), Some(150), Some(37), None, None, None],
            [Some(307), Some(150), Some(37), None, None, None],
        ),
        (
            [Some(307), None, None, Some(1), Some(2), None],
            [Some(307), None, None, Some(1), Some(2), None],
        ),
    ] {
        let mut members = std::array::from_fn(|i| {
            initial[i].map(|id| runtime_member(&format!("slot-{i}"), i, id, false))
        });
        let card: AttackCard = serde_json::from_value(serde_json::json!({
            "id": "crane-np", "card": "servant_1_np"
        }))
        .unwrap();
        apply_attack_card_member_lineup_change(&mut members, &card, &mut HashMap::new());
        assert_eq!(party_member_ids(&members), expected);
    }
}

#[test]
fn party_lineup_change_removes_habetrot_at_end_of_turn_after_third_skill() {
    let mut ids = [Some(315), Some(434), Some(384), Some(11), Some(22), None];
    let action = Action::Servant {
        id: "a1".into(),
        servant: Some("servant_1".into()),
        servant_member_id: None,
        servant_id: None,
        servant_is_support: false,
        skill: Some("skill_3".into()),
        skill_form_id: None,
        skill_selection: None,
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
    };

    apply_party_lineup_change_at(&mut ids, &action, ChangeOrderTiming::EndOfTurn);

    assert_eq!(ids, [Some(11), Some(434), Some(384), Some(22), None, None]);
}

#[test]
fn party_lineup_change_removes_ultimate_elisabeth_at_end_of_turn_after_third_skill() {
    let mut ids = [Some(8), Some(458), Some(384), Some(11), Some(22), None];
    let action = Action::Servant {
        id: "a1".into(),
        servant: Some("servant_2".into()),
        servant_member_id: None,
        servant_id: None,
        servant_is_support: false,
        skill: Some("skill_3".into()),
        skill_form_id: None,
        skill_selection: None,
        target: None,
        target_member_id: None,
        target_servant_id: None,
        target_is_support: false,
    };

    apply_party_lineup_change_at(&mut ids, &action, ChangeOrderTiming::EndOfTurn);

    assert_eq!(ids, [Some(8), Some(11), Some(384), Some(22), None, None]);
}

#[test]
fn action_frontline_available_rejects_source_out_of_frontline() {
    let ids = [Some(8), Some(434), Some(384), Some(11), Some(22), None];
    let action = Action::Servant {
        id: "a1".into(),
        servant: Some("servant_4".into()),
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

    assert!(!action_frontline_available(&ids, &action));
}

#[test]
fn action_frontline_available_rejects_missing_frontline_target() {
    let ids = [Some(8), None, Some(384), Some(11), Some(22), None];
    let action = Action::Servant {
        id: "a1".into(),
        servant: Some("servant_1".into()),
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

    assert!(!action_frontline_available(&ids, &action));
}

#[test]
fn an_np_is_pressed_where_its_member_stands_after_an_order_change() {
    // Written as A, B, C with D joining for A. The first two seats were swapped
    // afterwards, so D now joins in the second.
    let members: [Option<PartyMemberRuntime>; 6] =
        [("b", 2), ("a", 1), ("c", 3), ("d", 4), ("e", 5), ("support", 1)]
            .map(|(id, servant)| (id, servant, id == "support"))
            .map(|(id, servant, is_support)| {
                Some(PartyMemberRuntime {
                    member_id: Some(id.into()),
                    slot_index: 0,
                    servant_id: Some(servant),
                    is_support,
                })
            });
    let scenes: Vec<BattleScene> = serde_json::from_value(serde_json::json!([{
        "id": "wave", "turns": [{"id": "swap", "preparationActions": [{
            "type": "equipment", "id": "swap", "skill": "skill_3", "orderChange": {
                "front": "servant_2", "frontMemberId": "a", "back": "servant_4", "backMemberId": "d"}
        }]}]
    }]))
    .unwrap();
    let now = normal_current_party_members_from(members, &scenes, 0, 0, Some((0, 0)), &FoughtTurns::default());
    let pressed = |card: Option<&str>, member: Option<&str>| {
        let card: AttackCard =
            serde_json::from_value(serde_json::json!({"id": "x", "card": card, "memberId": member}))
                .unwrap();
        attack_card_for_members(&card, &now).card
    };
    assert_eq!(pressed(Some("servant_1_np"), Some("d")).as_deref(), Some("servant_2_np"));
    assert_eq!(pressed(Some("servant_1_buster"), Some("b")).as_deref(), Some("servant_1_buster"));
    // Off the field, or written before members had ids: the position decides.
    assert_eq!(pressed(Some("servant_2_np"), Some("a")).as_deref(), Some("servant_2_np"));
    assert_eq!(pressed(Some("servant_3_np"), None).as_deref(), Some("servant_3_np"));
    assert_eq!(pressed(None, Some("d")), None);
}

fn replay_member(id: &str, servant: u32, slot_index: usize) -> Option<PartyMemberRuntime> {
    Some(PartyMemberRuntime {
        member_id: Some(id.into()),
        slot_index,
        servant_id: Some(servant),
        is_support: false,
    })
}

/// Who stands where before every turn, for teams and commands made at random. The
/// command editor shows the same (`partyLineupSamples.test.ts` reads this file).
/// After a wanted change: `WRITE_LINEUP_SAMPLES=1 cargo test lineup_samples`.
#[test]
fn lineup_samples_match_what_the_editor_shows() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Member {
        member_id: String,
        servant_id: Option<u32>,
        is_support: bool,
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/runner/tests/lineup_samples.json");
    let mut cases: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for (number, case) in cases.iter_mut().enumerate() {
        let members: Vec<Option<Member>> =
            serde_json::from_value(case["members"].clone()).unwrap();
        let members: [Option<PartyMemberRuntime>; 6] = std::array::from_fn(|slot_index| {
            members[slot_index].as_ref().map(|m| PartyMemberRuntime {
                member_id: Some(m.member_id.clone()),
                slot_index,
                servant_id: m.servant_id,
                is_support: m.is_support,
            })
        });
        let scenes: Vec<BattleScene> = serde_json::from_value(case["scenes"].clone()).unwrap();
        let mut lineups = Vec::new();
        for (scene, turns) in scenes.iter().map(|s| s.turns.len()).enumerate() {
            for turn in 0..turns {
                let now = normal_current_party_members_from(
                    members.clone(),
                    &scenes,
                    scene,
                    turn,
                    None,
                    &FoughtTurns::default(),
                );
                lineups.push(now.map(|m| m.and_then(|m| m.member_id).unwrap_or_default()).join(","));
            }
        }
        let lineups = serde_json::json!(lineups);
        if case["lineups"] != lineups {
            wrong.push(number);
            case["lineups"] = lineups;
        }
    }
    if std::env::var_os("WRITE_LINEUP_SAMPLES").is_some() {
        let lines: Vec<_> = cases.iter().map(ToString::to_string).collect();
        std::fs::write(path, format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
    } else {
        assert!(wrong.is_empty(), "samples {wrong:?} no longer match");
    }
}

/// Arash leaves after his noble phantasm. The settings say turn 1, but only what was
/// really pressed decides who stands there next.
#[test]
fn only_a_noble_phantasm_that_was_pressed_sends_its_servant_away() {
    let members = [
        replay_member("arash", 16, 0),
        replay_member("b", 1, 1),
        replay_member("c", 2, 2),
        replay_member("d", 434, 3),
        None,
        None,
    ];
    let scenes: Vec<BattleScene> = serde_json::from_value(serde_json::json!([{
        "id": "wave", "turns": [
            {"id": "one", "attackPriority": [{"id": "np", "card": "servant_1_np", "memberId": "arash"}]},
            {"id": "two"}, {"id": "three", "attackMode": "advanced"}
        ]
    }]))
    .unwrap();
    let first = |turn: usize, pressed: &[(usize, &[usize])]| {
        let mut fought = FoughtTurns::default();
        pressed.iter().for_each(|(turn, np)| fought.press((0, *turn), np.to_vec()));
        let now =
            normal_current_party_members_from(members.clone(), &scenes, 0, turn, None, &fought);
        now[0].as_ref().and_then(|m| m.member_id.clone()).unwrap()
    };
    // Nothing recorded, as after taking over a battle: the settings are all there is.
    assert_eq!(first(1, &[]), "d");
    // It was not ready on turn 1, was filled in later, and went off then.
    assert_eq!(first(1, &[(0, &[])]), "arash");
    assert_eq!(first(2, &[(0, &[]), (1, &[0])]), "d");
    // Pressed by another card strategy, or in a turn beyond the configured ones.
    assert_eq!(first(4, &[(0, &[]), (1, &[]), (2, &[0])]), "d");
    assert_eq!(first(4, &[(0, &[]), (1, &[]), (2, &[]), (3, &[0])]), "d");
    assert_eq!(first(3, &[(0, &[]), (1, &[]), (2, &[]), (3, &[0])]), "arash");
}

/// Chen Gong sacrifices the first ally. The ally's own card, pressed on the same
/// screen, must not count for whoever takes the place.
#[test]
fn pressed_positions_follow_the_member_within_one_turn() {
    let members = [
        replay_member("ally", 16, 0),
        replay_member("chen", 258, 1),
        replay_member("c", 2, 2),
        replay_member("arash2", 16, 3),
        replay_member("e", 434, 4),
        None,
    ];
    let scenes: Vec<BattleScene> =
        serde_json::from_value(serde_json::json!([{"id": "wave", "turns": [{"id": "one"}]}]))
            .unwrap();
    let mut pressed = FoughtTurns::default();
    pressed.press((0, 0), vec![1, 0]);
    let now = normal_current_party_members_from(members, &scenes, 0, 1, None, &pressed);
    let ids = now.map(|m| m.and_then(|m| m.member_id).unwrap_or_default());
    assert_eq!(ids, ["arash2", "chen", "c", "e", "", ""]);
}

/// Turn 1 clears the wave, so the order change and the sacrifice of turn 2 never
/// happen. Taking the battle over in wave 2 still has to go by the settings.
#[test]
fn turns_of_a_wave_that_ended_early_are_not_replayed() {
    let members = [
        replay_member("a", 1, 0),
        replay_member("chen", 258, 1),
        replay_member("c", 2, 2),
        replay_member("d", 434, 3),
        replay_member("e", 284, 4),
        None,
    ];
    let np = serde_json::json!([{"id": "np", "card": "servant_2_np", "memberId": "chen"}]);
    let scenes: Vec<BattleScene> = serde_json::from_value(serde_json::json!([
        {"id": "w1", "turns": [
            {"id": "one", "attackMode": "advanced", "attackPriority": []},
            {"id": "two", "attackPriority": np, "preparationActions": [{
                "type": "equipment", "id": "swap", "skill": "skill_3", "orderChange": {
                    "front": "servant_3", "frontMemberId": "c",
                    "back": "servant_5", "backMemberId": "e"}
            }]}
        ]},
        {"id": "w2", "turns": [{"id": "three"}]}
    ]))
    .unwrap();
    let ids = |fought: &FoughtTurns| {
        normal_current_party_members_from(members.clone(), &scenes, 1, 0, None, fought)
            .map(|m| m.and_then(|m| m.member_id).unwrap_or_default())
    };
    let mut fought = FoughtTurns::default();
    fought.begin((0, 0));
    fought.press((0, 0), vec![1]);
    assert_eq!(ids(&fought), ["d", "chen", "c", "e", "", ""]);
    // Skills of turn 2 were used here, its cards were picked by hand.
    fought.begin((0, 1));
    assert_eq!(ids(&fought), ["c", "chen", "e", "", "", ""]);

    let mut taken_over = FoughtTurns::default();
    assert_eq!(ids(&taken_over), ["d", "chen", "e", "c", "", ""]);
    taken_over.begin((1, 0));
    assert_eq!(ids(&taken_over), ["d", "chen", "e", "c", "", ""]);
}
