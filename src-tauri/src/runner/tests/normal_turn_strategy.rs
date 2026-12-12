// Normal turn strategy: kept in the parent test module to preserve test names and access.

#[test]
fn normal_attack_priority_is_used_even_when_scene_was_not_reexecuted() {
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

    let scenes = [scene];
    let priority = attack_priority_for_current_scene(false, false, &scenes, 0, 0).unwrap();

    assert_eq!(priority[0].card.as_deref(), Some("servant_1_all"));
}

#[test]
fn normal_attack_priority_reuses_last_turn_after_configured_turns() {
    let scene = normal_scene(
        "scene_1",
        vec![
            normal_turn(
                vec![],
                vec![AttackCard {
                    id: "turn_1_attack".into(),
                    card: Some("servant_1_buster".into()),
                    member_id: None,
                    servant_id: None,
                    is_support: false,
                }],
            ),
            normal_turn(
                vec![],
                vec![AttackCard {
                    id: "turn_2_attack".into(),
                    card: Some("servant_2_arts".into()),
                    member_id: None,
                    servant_id: None,
                    is_support: false,
                }],
            ),
        ],
    );

    let scenes = [scene];
    let priority = attack_priority_for_current_scene(false, false, &scenes, 0, 2).unwrap();

    assert_eq!(priority[0].card.as_deref(), Some("servant_2_arts"));
}

#[test]
fn normal_scenes_skip_command_card_recognition_when_no_regular_cards_are_configured() {
    let scenes = [
        normal_scene(
            "scene_1",
            vec![normal_turn(
                vec![],
                vec![AttackCard {
                    id: "np_1".into(),
                    card: Some("servant_1_np".into()),
                    member_id: None,
                    servant_id: None,
                    is_support: false,
                }],
            )],
        ),
        normal_scene("scene_2", vec![normal_turn(vec![], vec![])]),
    ];

    assert!(!normal_scenes_need_command_card_recognition(&scenes));
}

#[test]
fn normal_scenes_need_command_card_recognition_when_regular_card_is_configured() {
    let scenes = [normal_scene(
        "scene_1",
        vec![normal_turn(
            vec![],
            vec![AttackCard {
                id: "card_1".into(),
                card: Some("servant_1_all".into()),
                member_id: None,
                servant_id: None,
                is_support: false,
            }],
        )],
    )];

    assert!(normal_scenes_need_command_card_recognition(&scenes));
}

#[test]
fn normal_turn_for_current_state_marks_over_configured_turns() {
    let mut first = normal_turn(vec![], vec![]);
    first.id = "turn_1".into();
    let mut second = normal_turn(vec![], vec![]);
    second.id = "turn_2".into();
    let scene = normal_scene("scene_1", vec![first, second]);

    let (turn, over_configured_turns) = normal_turn_for_current_state(&[scene], 0, 2).unwrap();

    assert_eq!(turn.id, "turn_2");
    assert!(over_configured_turns);
}
