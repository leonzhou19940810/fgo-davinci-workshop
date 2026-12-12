use super::*;

#[test]
fn slot_numbers_and_target_requirements_reject_confirmed_invalid_values() {
    assert_eq!(position(1, 3), Ok(0));
    assert!(position(0, 3).is_err());
    assert!(position(4, 3).is_err());
    assert!(validate_target(true, false).is_err());
    assert!(validate_target(false, true).is_err());
    assert!(validate_target(false, false).is_ok());
}

#[test]
fn unpinned_support_occupies_every_configurable_slot() {
    for slot in 1..=6 {
        let draft: FormationDraft = serde_json::from_value(serde_json::json!({
            "name": "编队", "support": { "slot": slot }, "waves": [[{}]]
        }))
        .unwrap();
        let project = build_lineup(&draft, crate::Server::Jp).unwrap();
        let party = DraftParty::new(&project);
        let member = party.member_at((slot - 1) as usize).unwrap();
        assert!(member.is_support());
        assert!(member.servant_id.is_none());
        for front in 1..=3 {
            assert!(party.skill_member(front).is_err());
        }
    }
}

#[test]
fn shared_lineup_replay_uses_the_reserve_after_miss_cranes_np() {
    let mut project = projects::new_project("退场".into(), false, Default::default());
    project.slots.swap(2, 5);
    project.slots[0].servant_id = Some(307);
    project.slots[1].servant_id = Some(16);
    project.slots[3].servant_id = Some(9);
    let mut party = DraftParty::new(&project);
    let mut turn: BattleTurn = serde_json::from_value(serde_json::json!({
        "id": "turn-1", "attackPriority": [], "preparationActions": []
    }))
    .unwrap();
    turn.attack_priority.push(
        party
            .attack_card(&DraftAttack {
                slot: 1,
                card: Card::Np,
            })
            .unwrap(),
    );
    party.finish_turn(&turn);

    let action = party.equipment_action(1, Some(1), None).unwrap();
    party.apply_action(&action).unwrap();
    assert!(matches!(action, Action::Equipment {
            target_member_id: Some(ref id),
            target_servant_id: Some(9),
            ..
        } if id == &project.slots[3].id));
}

#[test]
fn unpinned_support_can_swap_without_becoming_a_skill_target() {
    let mut project = projects::new_project("换人".into(), false, Default::default());
    project.slots.swap(2, 4);
    project.slots[0].servant_id = Some(16);
    let mut party = DraftParty::new(&project);
    let swap = party
        .equipment_action(
            3,
            None,
            Some(DraftOrderChange {
                front_slot: 1,
                back_slot: 5,
            }),
        )
        .unwrap();
    party.apply_action(&swap).unwrap();
    assert!(party.front_member(1).unwrap().is_support());
    assert!(party.equipment_action(1, Some(1), None).is_err());
}

#[test]
fn order_change_keeps_member_identity_for_subsequent_actions_and_attacks() {
    use catalog::MysticCodeSkillMode::OrderChange;
    let action: DraftAction = serde_json::from_value(serde_json::json!({
        "type": "mysticCodeSkill", "skill": 3,
        "orderChange": {"frontSlot": 1, "backSlot": 4}
    }))
    .unwrap();
    let DraftAction::MysticCodeSkill {
        skill,
        target_slot,
        order_change,
    } = action
    else {
        panic!("expected a mystic code skill");
    };
    assert_eq!(
        validate_mystic_code_target(OrderChange, target_slot.is_some(), order_change.is_some()),
        Ok(())
    );

    let mut project = projects::new_project("换人".into(), false, Default::default());
    project.slots.swap(0, 2);
    project.support_servant_id = Some(16);
    project.slots[3].servant_id = Some(16);
    let mut party = DraftParty::new(&project);

    let swap = party
        .equipment_action(skill, target_slot, order_change)
        .unwrap();
    party.apply_action(&swap).unwrap();
    let swap = serde_json::to_value(swap).unwrap();
    assert_eq!(swap["skill"], "skill_3");
    assert!(swap["target"].is_null());
    assert_eq!(swap["orderChange"]["front"], "servant_1");
    assert_eq!(swap["orderChange"]["frontMemberId"], project.slots[0].id);
    assert_eq!(swap["orderChange"]["frontIsSupport"], true);
    assert_eq!(swap["orderChange"]["back"], "servant_4");
    assert_eq!(swap["orderChange"]["backMemberId"], project.slots[3].id);
    assert_eq!(swap["orderChange"]["backIsSupport"], false);

    let buff = party.equipment_action(1, Some(1), None).unwrap();
    let buff = serde_json::to_value(buff).unwrap();
    assert_eq!(buff["targetMemberId"], project.slots[3].id);
    assert_eq!(buff["targetIsSupport"], false);

    let attack = party
        .attack_card(&DraftAttack {
            slot: 1,
            card: Card::Np,
        })
        .unwrap();
    assert_eq!(attack.card.as_deref(), Some("servant_1_np"));
    assert_eq!(
        attack.member_id.as_deref(),
        Some(project.slots[3].id.as_str())
    );
    assert!(!attack.is_support);
}

#[test]
fn order_change_requires_two_occupied_slots_in_the_correct_rows() {
    use catalog::MysticCodeSkillMode::{NoTarget, OrderChange};
    assert!(validate_mystic_code_target(OrderChange, false, false).is_err());
    assert!(validate_mystic_code_target(OrderChange, true, true).is_err());
    assert!(validate_mystic_code_target(NoTarget, false, true).is_err());

    let project = projects::new_project("换人".into(), false, Default::default());
    let party = DraftParty::new(&project);
    for (front_slot, back_slot) in [(0, 4), (4, 5), (1, 3), (3, 7), (3, 4)] {
        assert!(party
            .swap(DraftOrderChange {
                front_slot,
                back_slot
            })
            .is_err());
    }
}
