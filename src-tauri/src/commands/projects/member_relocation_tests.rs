use super::*;
use serde_json::{json, Value};

/// 1 to 3 are the player's own; the support is a borrowed copy of servant 3.
fn team(order: &[&str]) -> Project {
    let slots: Vec<_> = order
        .iter()
        .map(|id| match *id {
            "support" => json!({"id": id, "type": "support"}),
            "a" => json!({"id": id, "type": "servant", "servantId": 1}),
            "b" => json!({"id": id, "type": "servant", "servantId": 2}),
            "c" => json!({"id": id, "type": "servant", "servantId": 3}),
            "d" => json!({"id": id, "type": "servant", "servantId": 4}),
            _ => json!({"id": id, "type": "servant", "servantId": null}),
        })
        .collect();
    serde_json::from_value(json!({
        "id": "p", "name": "队", "supportServantId": 3, "slots": slots
    }))
    .unwrap()
}

fn battle(moved: &MemberMove, turn: Value) -> Value {
    let mut turn = turn;
    turn["id"] = json!("t");
    let mut scene: BattleScene =
        serde_json::from_value(json!({"id": "s", "turns": [turn]})).unwrap();
    moved.battle_scene(&mut scene);
    json!(scene)["turns"][0].take()
}

fn advanced(moved: &MemberMove, mut scene: Value) -> Value {
    scene["id"] = json!("s");
    let mut scene: AdvancedBattleScene = serde_json::from_value(scene).unwrap();
    moved.advanced_scene(&mut scene);
    json!(scene)
}

/// Every expected field must be there; others are not looked at.
#[track_caller]
fn assert_has(actual: &Value, expected: Value) {
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(&actual[key], value, "{key} in {actual}");
    }
}

#[test]
fn an_owned_servant_and_the_borrowed_copy_are_never_mixed_up() {
    let moved = MemberMove::new(
        &team(&["c", "b", "support", "a", "d", "e"]),
        &team(&["b", "support", "c", "a", "d", "e"]),
    );
    // By member id, by servant and support flag, and by the bare position.
    for (own, support) in [
        (json!({"memberId": "c"}), json!({"memberId": "support"})),
        (
            json!({"servantId": 3, "isSupport": false}),
            json!({"servantId": 3, "isSupport": true}),
        ),
        (json!({"servantId": 3}), json!({"servantId": 3})),
        (json!({}), json!({})),
    ] {
        let card = |mut stored: Value, card: &str| {
            stored["id"] = json!(card);
            stored["card"] = json!(card);
            stored
        };
        let turn = battle(
            &moved,
            json!({"attackPriority": [card(own, "servant_1_np"), card(support, "servant_3_buster")]}),
        );
        assert_has(
            &turn["attackPriority"][0],
            json!({"card": "servant_3_np", "memberId": "c", "servantId": 3, "isSupport": false}),
        );
        assert_has(
            &turn["attackPriority"][1],
            json!({"card": "servant_2_buster", "memberId": "support", "servantId": 3, "isSupport": true}),
        );
    }
}

#[test]
fn a_command_marked_as_borrowed_stays_with_the_support() {
    // Written for the support after an order change had put it on the first seat.
    let moved = MemberMove::new(
        &team(&["c", "a", "b", "support", "d", "e"]),
        &team(&["c", "b", "a", "support", "d", "e"]),
    );
    let turn = battle(
        &moved,
        json!({"preparationActions": [{"type": "servant", "id": "1", "servant": "servant_1",
            "servantId": 3, "servantIsSupport": true, "skill": "skill_1", "target": null}]}),
    );
    assert_has(
        &turn["preparationActions"][0],
        json!({"servantMemberId": "support", "servantIsSupport": true}),
    );
}

#[test]
fn skills_targets_and_order_changes_follow_their_members_through_the_whole_party() {
    let moved = MemberMove::new(
        &team(&["a", "b", "support", "c", "d", "e"]),
        &team(&["d", "a", "support", "b", "c", "e"]),
    );
    let actions = json!([
        {"type": "servant", "id": "1", "servant": "servant_1", "skill": "skill_1", "target": "servant_2"},
        {"type": "equipment", "id": "2", "skill": "skill_3", "target": null,
            "orderChange": {"front": "servant_2", "back": "servant_4"}},
        {"type": "commandSpell", "id": "3", "spell": "restore", "target": "servant_3"},
        {"type": "enemyTarget", "id": "4", "target": "enemy_1"},
    ]);
    let normal = battle(&moved, json!({"preparationActions": actions}));
    let grand = advanced(
        &moved,
        json!({"startupActions": actions, "controlActions": actions,
            "turns": [{"id": "t", "actions": actions}],
            "rules": [{"id": "r", "actions": actions}]}),
    );
    for list in [
        &normal["preparationActions"],
        &grand["startupActions"],
        &grand["controlActions"],
        &grand["turns"][0]["actions"],
        &grand["rules"][0]["actions"],
    ] {
        assert_has(
            &list[0],
            json!({"servant": "servant_2", "servantMemberId": "a", "servantId": 1,
                "target": "servant_4", "targetMemberId": "b", "targetServantId": 2}),
        );
        assert_has(&list[1], json!({"target": null, "targetMemberId": null}));
        assert_has(
            &list[1]["orderChange"],
            json!({"front": "servant_4", "frontMemberId": "b",
                "back": "servant_5", "backMemberId": "c", "backServantId": 3, "backIsSupport": false}),
        );
        assert_has(
            &list[2],
            json!({"target": "servant_3", "targetMemberId": "support", "targetIsSupport": true}),
        );
        assert_eq!(list[3], json!({"type": "enemyTarget", "id": "4", "target": "enemy_1"}));
    }
}

#[test]
fn a_replaced_servant_hands_its_commands_to_the_next_one_in_the_seat() {
    let before = team(&["a", "b", "support", "c", "d", "e"]);
    let mut after = before.clone();
    after.slots[1].servant_id = Some(9);
    let turn = battle(
        &MemberMove::new(&before, &after),
        json!({"preparationActions": [
            {"type": "servant", "id": "1", "servant": "servant_2", "servantId": 2, "skill": "skill_1", "target": "servant_1"},
        ], "attackPriority": [{"id": "c", "card": "servant_2_np", "memberId": "b", "servantId": 2}]}),
    );
    assert_has(
        &turn["preparationActions"][0],
        json!({"servant": "servant_2", "servantMemberId": "b", "servantId": 9, "targetServantId": 1}),
    );
    assert_has(&turn["attackPriority"][0], json!({"card": "servant_2_np", "servantId": 9}));
}

#[test]
fn a_saved_servant_wins_over_a_position_that_names_someone_else() {
    let moved = MemberMove::new(
        &team(&["a", "b", "c", "support", "d", "e"]),
        &team(&["b", "c", "a", "support", "d", "e"]),
    );
    let turn = battle(
        &moved,
        json!({"attackPriority": [{"id": "1", "card": "servant_1_np", "servantId": 2}]}),
    );
    assert_has(&turn["attackPriority"][0], json!({"card": "servant_1_np", "memberId": "b"}));
}

#[test]
fn critical_order_keeps_the_players_ranking_and_adds_only_new_front_members() {
    let before = team(&["a", "b", "c", "d", "support", "e"]);
    let moved = MemberMove::new(&before, &team(&["b", "support", "a", "d", "c", "e"]));
    for (stored, expected) in [
        (vec![], vec![]),
        (vec![0], vec![("a", 2), ("b", 0), ("support", 1)]),
        (vec![2], vec![("c", 4), ("b", 0), ("support", 1), ("a", 2)]),
        // An empty seat has nobody to rank.
        (vec![5], vec![("b", 0), ("support", 1), ("a", 2)]),
    ] {
        let priority: Vec<_> = stored.iter().map(|i| json!({"slotIndex": i})).collect();
        let turn = battle(
            &moved,
            json!({"criticalStrategy": {"memberPriority": priority}}),
        );
        let result: Vec<_> = turn["criticalStrategy"]["memberPriority"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| (i["memberId"].as_str().unwrap(), i["slotIndex"].as_u64().unwrap()))
            .collect();
        assert_eq!(result, expected);
    }
}

#[test]
fn conditions_outputs_and_card_rules_follow_too() {
    let moved = MemberMove::new(
        &team(&["c", "b", "support", "a", "d", "e"]),
        &team(&["support", "c", "a", "b", "d", "e"]),
    );
    let rule = |slots: Value| json!([{"id": "r", "name": "规则", "slots": slots}]);
    let slots = json!([
        {"slotIndex": 0, "servantId": 3, "isSupport": false},
        {"slotIndex": 2, "servantId": 3, "isSupport": true},
        {"slotIndex": 0, "grandServant": true},
        {"kind": "any", "color": "any"},
        {"slotIndex": 0},
    ]);
    let scene = advanced(
        &moved,
        json!({
            "mainOutput": {"servant": "servant_1", "outputType": "np"},
            "commandConditions": [
                {"slot": 0, "servant": "servant_3", "suit": "buster"},
                {"slot": 1, "servant": "any", "suit": "arts"},
            ],
            "turns": [{"id": "t", "grandCardStrategy": {"customRules": rule(slots.clone())}}],
            "rules": [{"id": "r",
                "npConditionGroups": [{"id": "n", "slots": [{"servant": "servant_2", "ready": true}]}],
                "commandConditionGroups": [{"id": "g", "cards": [{"slot": 0, "servant": "servant_1", "suit": "any"}]}],
                "actions": [{"type": "attack", "id": "x", "card": "servant_3_np"}]}],
        }),
    );
    assert_has(&scene["mainOutput"], json!({"servant": "servant_2", "memberId": "c"}));
    assert_has(
        &scene["commandConditions"][0],
        json!({"servant": "servant_1", "memberId": "support", "isSupport": true}),
    );
    assert_has(&scene["commandConditions"][1], json!({"servant": "any", "memberId": null}));
    let rules = &scene["rules"][0];
    // Out of the front row the old position stays, held by the member id.
    assert_has(
        &rules["npConditionGroups"][0]["slots"][0],
        json!({"servant": "servant_2", "memberId": "b", "servantId": 2}),
    );
    assert_has(
        &rules["commandConditionGroups"][0]["cards"][0],
        json!({"servant": "servant_2", "memberId": "c"}),
    );
    assert_has(&rules["actions"][0], json!({"card": "servant_1_np", "memberId": "support"}));

    let turn = battle(
        &moved,
        json!({"advancedCardStrategy": {"avoidAdjacentSameServant": true, "customRules": rule(slots)}}),
    );
    assert_has(&turn["advancedCardStrategy"], json!({"avoidAdjacentSameServant": true}));
    for (rules, bare) in [
        (&scene["turns"][0]["grandCardStrategy"], json!({"slotIndex": 0, "memberId": null})),
        (&turn["advancedCardStrategy"], json!({"slotIndex": 1, "memberId": "c"})),
    ] {
        let slots = &rules["customRules"][0]["slots"];
        assert_has(&slots[0], json!({"slotIndex": 1, "memberId": "c", "isSupport": false}));
        assert_has(&slots[1], json!({"slotIndex": 0, "memberId": "support", "isSupport": true}));
        assert_has(&slots[2], json!({"slotIndex": 0, "memberId": null}));
        assert_has(&slots[3], json!({"slotIndex": null, "memberId": null}));
        assert_has(&slots[4], bare);
    }
}

#[test]
fn unreadable_positions_and_unknown_members_are_left_alone() {
    let moved = MemberMove::new(
        &team(&["a", "b", "c", "support", "d", "e"]),
        &team(&["b", "a", "c", "support", "d", "e"]),
    );
    let cards = json!([
        {"id": "1", "card": null, "memberId": null, "servantId": null, "isSupport": false},
        {"id": "2", "card": "servant_7_np", "memberId": null, "servantId": null, "isSupport": false},
        {"id": "3", "card": "servant_1_np", "memberId": "gone", "servantId": 8, "isSupport": false},
    ]);
    assert_eq!(battle(&moved, json!({"attackPriority": cards}))["attackPriority"], cards);
}
