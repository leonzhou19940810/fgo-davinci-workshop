use super::*;
use crate::models::BondRotationSlot;
use serde_json::json;
fn project() -> Project {
    serde_json::from_value(json!({"id":"rotation-test","name":"test","slots":[
        {"id":"a","type":"servant","servantId":1,"craftEssenceId":88},
        {"id":"b","type":"servant","servantId":2},
        {"id":"support","type":"support"},
        {"id":"d","type":"servant","servantId":3},
        {"id":"e","type":"servant","servantId":4},
        {"id":"f","type":"servant","servantId":5}],"supportServantId":6}))
    .unwrap()
}
fn settings() -> BondRotationSettings {
    BondRotationSettings {
        target_bond_level: None,
        enabled: true,
        slots: vec![BondRotationSlot {
            slot_id: "a".into(),
            candidates: vec![6, 7],
        }],
        ..Default::default()
    }
}
fn gauges(values: &[(u32, u32, u32)]) -> BTreeMap<u32, BondGauge> {
    values
        .iter()
        .map(|(id, l, c)| (*id, BondGauge { level: *l, cap: *c }))
        .collect()
}
fn plan() -> RotationPlan {
    plan_rotations(
        &project(),
        &settings(),
        &BTreeSet::new(),
        &gauges(&[(1, 10, 10), (6, 10, 11)]),
    )
    .unwrap()
    .remove(0)
}
#[test]
fn only_current_cap_triggers_rotation() {
    for (level, cap, expected) in [
        (10, 10, 1),
        (10, 11, 0),
        (11, 11, 1),
        (11, 12, 0),
        (9, 9, 1),
        (16, 17, 0),
    ] {
        assert_eq!(
            plan_rotations(
                &project(),
                &settings(),
                &BTreeSet::new(),
                &gauges(&[(1, level, cap), (6, 9, 10)])
            )
            .unwrap()
            .len(),
            expected
        );
    }
}
#[test]
fn invalid_or_unknown_gauge_is_never_zero() {
    assert!(BondGauge { level: 10, cap: 0 }.at_cap().is_err());
    assert!(BondGauge { level: 11, cap: 10 }.at_cap().is_err());
    assert!(plan_rotations(
        &project(),
        &settings(),
        &BTreeSet::new(),
        &gauges(&[(6, 9, 10)])
    )
    .is_err());
    assert!(plan_rotations(
        &project(),
        &settings(),
        &BTreeSet::new(),
        &gauges(&[(1, 10, 10)])
    )
    .is_err());
}
#[test]
fn ordered_candidates_skip_full_or_occupied_owned_but_not_same_id_support() {
    let mut s = settings();
    s.slots[0].candidates = vec![2, 7, 7, 6];
    assert_eq!(
        plan_rotations(
            &project(),
            &s,
            &BTreeSet::new(),
            &gauges(&[(1, 10, 10), (2, 9, 10), (7, 11, 11), (6, 10, 11)])
        )
        .unwrap()[0]
            .new_servant_id,
        6
    );
}
#[test]
fn support_reference_does_not_protect_same_id_owned() {
    let p = project();
    for v in [
        json!({"servantId":1,"servantIsSupport":true}),
        json!({"servantId":1,"isSupport":true}),
        json!({"servantId":1,"servantMemberId":"support"}),
    ] {
        assert!(referenced_slots(&p, &v).is_empty(), "{v}");
    }
}
#[test]
fn all_action_reference_shapes_lock_only_intended_slots() {
    let p = project();
    for v in [
        json!({"servant":"servant_1"}),
        json!({"card":"np_1"}),
        json!({"targetMemberId":"a"}),
        json!({"backServantId":1}),
        json!({"memberId":"a"}),
        json!({"slotIndex":0}),
    ] {
        assert_eq!(
            referenced_slots(&p, &v),
            BTreeSet::from(["a".into()]),
            "{v}"
        );
    }
    assert!(validate_settings(&p, &settings(), &BTreeSet::from(["a".into()])).is_err());
}
#[test]
fn only_servant_changes_ce_support_and_settings_are_unchanged() {
    let p = project();
    let q = apply_plan(&p, &plan()).unwrap();
    assert_eq!(q.slots[0].servant_id, Some(6));
    assert_eq!(q.slots[0].craft_essence_id, Some(88));
    let mut expected = serde_json::to_value(&p).unwrap();
    expected["slots"][0]["servantId"] = json!(6);
    assert_eq!(serde_json::to_value(&q).unwrap(), expected);
    assert!(apply_plan(&q, &plan()).is_err());
}
#[test]
fn multiple_slots_do_not_take_same_candidate() {
    let mut s = settings();
    s.slots.push(BondRotationSlot {
        slot_id: "b".into(),
        candidates: vec![6, 7],
    });
    let plans = plan_rotations(
        &project(),
        &s,
        &BTreeSet::new(),
        &gauges(&[(1, 10, 10), (2, 11, 11), (6, 9, 10), (7, 10, 11)]),
    )
    .unwrap();
    assert_eq!(
        plans.iter().map(|p| p.new_servant_id).collect::<Vec<_>>(),
        vec![6, 7]
    );
}
struct Fake {
    replaced: bool,
    clicks: u32,
    uncertain: bool,
}
impl RotationGame for Fake {
    fn position(&mut self, _: &RotationPlan) -> Result<RotationPosition, String> {
        Ok(if self.replaced {
            RotationPosition::Replaced
        } else {
            RotationPosition::Original
        })
    }
    fn select(&mut self, _: &RotationPlan) -> Result<(), String> {
        self.clicks += 1;
        self.replaced = true;
        if self.uncertain {
            Err("interrupted".into())
        } else {
            Ok(())
        }
    }
    fn verify(&mut self, _: &RotationPlan) -> Result<(), String> {
        if self.replaced {
            Ok(())
        } else {
            Err("not replaced".into())
        }
    }
}
#[test]
fn interrupted_selection_readback_never_repeats_click() {
    let mut r = RotationRecord {
        plan: plan(),
        phase: RotationPhase::Planned,
        before_signatures: vec![],
    };
    let mut f = Fake {
        replaced: false,
        clicks: 0,
        uncertain: true,
    };
    let mut saved = Vec::new();
    assert!(execute_rotation(&mut f, &mut r, &mut |r| {
        saved.push(r.clone());
        Ok(())
    })
    .is_err());
    assert_eq!(saved[0].phase, RotationPhase::Selecting);
    execute_rotation(&mut f, &mut r, &mut |_| Ok(())).unwrap();
    assert_eq!(f.clicks, 1);
    assert_eq!(r.phase, RotationPhase::Verified);
}
#[test]
fn interrupted_but_original_team_requires_manual_check() {
    let mut r = RotationRecord {
        plan: plan(),
        phase: RotationPhase::Selecting,
        before_signatures: vec![],
    };
    let mut f = Fake {
        replaced: false,
        clicks: 0,
        uncertain: false,
    };
    assert!(execute_rotation(&mut f, &mut r, &mut |_| Ok(())).is_err());
    assert_eq!(f.clicks, 0);
}
#[test]
fn persistence_failure_prevents_game_mutation() {
    let mut r = RotationRecord {
        plan: plan(),
        phase: RotationPhase::Planned,
        before_signatures: vec![],
    };
    let mut f = Fake {
        replaced: false,
        clicks: 0,
        uncertain: false,
    };
    assert!(execute_rotation(&mut f, &mut r, &mut |_| Err("disk".into())).is_err());
    assert_eq!(f.clicks, 0);
}
#[test]
fn ocr_ratio_requires_bond_label_and_valid_cap() {
    for text in ["牵绊等级9/10", "羁绊等级 10 / 11"] {
        assert!(game::parse_gauge(text).is_some());
    }
    for text in [
        "等级90/90",
        "总消耗值115/116",
        "牵绊等级11/10",
        "牵绊等级?/10",
    ] {
        assert!(game::parse_gauge(text).is_none());
    }
}
#[test]
fn support_and_every_ce_are_preserved_during_readback() {
    let a = vec![vec![50; 432]; 12];
    let mut b = a.clone();
    b[0] = vec![190; 432];
    assert!(game::unchanged(&a, &b, 0));
    b[2] = vec![190; 432];
    assert!(!game::unchanged(&a, &b, 0));
    b = a.clone();
    b[6] = vec![190; 432];
    assert!(!game::unchanged(&a, &b, 0));
}

#[test]
fn actual_cn_selector_ocr_reads_source_and_candidate_without_snapshot() {
    let rows: Vec<crate::screen::OcrFragment> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/cn_bond_rotation_selector.json"
    ))
    .unwrap();
    let cards = game::cards(&rows);
    assert_eq!(cards.len(), 2);
    assert_eq!(cards.iter().filter(|c| c.selected).count(), 1);
    assert!(cards
        .iter()
        .all(|c| c.bond == BondGauge { level: 9, cap: 10 }));
    assert!(cards.iter().all(|c| c.bond.at_cap() == Ok(false)));
}

#[test]
fn advanced_legacy_conditions_and_main_output_keep_their_servants_locked() {
    let p = project();
    for v in [
        json!({"servant":"servant_1","memberId":null,"servantId":null,"isSupport":false,"ready":true}),
        json!({"servant":"servant_1","memberId":null,"isSupport":false,"outputType":"np"}),
    ] {
        assert_eq!(
            referenced_slots(&p, &v),
            BTreeSet::from(["a".into()]),
            "{v}"
        );
    }
}
#[test]
fn crown_support_and_empty_slots_cannot_rotate() {
    let mut p = project();
    p.slots[0].owned_grand_mode = true;
    assert!(validate_settings(&p, &settings(), &BTreeSet::new()).is_err());
    assert!(slot_lock_reason(&p, 2, &BTreeSet::new())
        .unwrap()
        .contains("助战"));
    p.slots[4].servant_id = None;
    assert!(slot_lock_reason(&p, 4, &BTreeSet::new()).is_some());
}

#[test]
fn legacy_normal_np_and_card_priority_are_not_missed() {
    let p = project();
    for card in [
        "servant_1_np",
        "servant_1_buster",
        "servant_1_arts",
        "servant_1_quick",
    ] {
        let value = json!({"card":card,"memberId":null,"servantId":null,"isSupport":false});
        assert_eq!(
            referenced_slots(&p, &value),
            BTreeSet::from(["a".into()]),
            "{value}"
        );
    }
}

fn hint_snapshot(server: crate::Server) -> crate::chaldea_account::AccountSnapshot {
    use crate::chaldea_account::*;
    let dir = tempfile::tempdir().unwrap();
    let catalog = AccountCatalog {
        cards: [(
            100100,
            CardCatalogEntry {
                kind: CardKind::Servant,
                name: "合成从者".into(),
                collection_no: Some(1),
            },
        )]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    AccountStore::new(dir.path().into()).import_snapshot(&json!({"cache":{"replaced":{
 "userGame":[{"userId":"900001"}],"userSvt":[{"id":"900002","svtId":100100,"lv":80}],"userSvtStorage":[],"userSvtCollection":[{"svtId":100100,"friendshipRank":11}]
 }}}).to_string(),server,ImportMetadata{capture_id:"test-capture".into(),captured_at:10},&catalog).unwrap()
}
#[test]
fn candidate_hints_ignore_other_server_and_always_explain_freshness() {
    let s = hint_snapshot(crate::Server::Jp);
    assert_eq!(
        snapshot_candidate_hint(Some(&s), crate::Server::Cn, 100100),
        (None, None)
    );
    assert!(snapshot_warning(Some(&s), crate::Server::Cn).contains("服务器不同"));
    let s = hint_snapshot(crate::Server::Cn);
    assert_eq!(
        snapshot_candidate_hint(Some(&s), crate::Server::Cn, 100100),
        (Some(true), Some(11))
    );
    assert!(snapshot_warning(Some(&s), crate::Server::Cn).contains("上次同步"));
    assert!(snapshot_warning(Some(&s), crate::Server::Cn).contains("游戏内核对"));
}
#[test]
fn missing_snapshot_tables_never_turn_unknown_into_not_owned_or_old_bond() {
    let mut s = hint_snapshot(crate::Server::Cn);
    assert_eq!(
        snapshot_candidate_hint(Some(&s), crate::Server::Cn, 200200),
        (Some(false), None)
    );
    s.sections.retain(|t| t.name != "userSvtStorage");
    assert_eq!(
        snapshot_candidate_hint(Some(&s), crate::Server::Cn, 200200),
        (None, None)
    );
    // Even residual records are not used when their source section is missing.
    s.sections
        .retain(|t| t.name != "userSvt" && t.name != "userSvtCollection");
    assert_eq!(
        snapshot_candidate_hint(Some(&s), crate::Server::Cn, 100100),
        (None, None)
    );
    assert_eq!(
        snapshot_candidate_hint(None, crate::Server::Cn, 100100),
        (None, None)
    );
}
#[test]
fn partial_snapshot_positive_rows_are_hints_but_absence_is_unknown() {
    let mut s = hint_snapshot(crate::Server::Cn);
    for section in &mut s.sections {
        section.complete = false;
    }
    assert_eq!(
        snapshot_candidate_hint(Some(&s), crate::Server::Cn, 100100),
        (Some(true), Some(11))
    );
    assert_eq!(
        snapshot_candidate_hint(Some(&s), crate::Server::Cn, 200200),
        (None, None)
    );
    // Owned storage copies are still owned, though actual selection is live-only.
    s.cards[0].in_storage = true;
    assert_eq!(
        snapshot_candidate_hint(Some(&s), crate::Server::Cn, 100100).0,
        Some(true)
    );
}

#[test]
fn nine_bond_rotates_early_and_never_selects_an_already_nine_bond_candidate() {
    let p = project();
    let mut s = settings();
    s.target_bond_level = Some(9);
    let live = gauges(&[(1, 9, 10), (6, 9, 12), (7, 8, 10)]);
    let mut plan = plan_rotations(&p, &s, &BTreeSet::new(), &live)
        .unwrap()
        .remove(0);
    assert_eq!(plan.new_servant_id, 7);
    assert_eq!(apply_plan(&p, &plan).unwrap().slots[0].servant_id, Some(7));
    plan = serde_json::from_slice(&serde_json::to_vec(&plan).unwrap()).unwrap();
    plan.candidate_bond.level = 9;
    assert!(apply_plan(&p, &plan).is_err());
    s.slots[0].candidates = vec![6];
    assert!(plan_rotations(&p, &s, &BTreeSet::new(), &live).is_err());
}

#[test]
fn custom_levels_keep_live_caps_and_reject_invalid_targets() {
    for level in [4, 5, 9, 14, 15] {
        let mut s = settings();
        s.target_bond_level = Some(level);
        assert_eq!(
            validate_settings(&project(), &s, &BTreeSet::new()).is_ok(),
            (5..=14).contains(&level)
        );
    }
    let capped = BondGauge { level: 10, cap: 10 };
    assert!(capped.needs_rotation(Some(14)).unwrap());
    assert!(!capped.candidate_eligible(Some(14)).unwrap());
    let invalid = BondGauge { level: 10, cap: 0 };
    assert!(invalid.needs_rotation(Some(9)).is_err());
    assert!(invalid.candidate_eligible(Some(9)).is_err());
    let mut legacy = serde_json::to_value(plan()).unwrap();
    legacy.as_object_mut().unwrap().remove("targetBondLevel");
    assert!(serde_json::from_value::<RotationPlan>(legacy)
        .unwrap()
        .target_bond_level
        .is_none());
}

#[test]
fn observation_routes_ten_to_live_cap_check_even_with_a_higher_target() {
    let p = project();
    let mut s = settings();
    let catalog = servants_data().unwrap();
    let name = &catalog.iter().find(|v| v.id == 1).unwrap().name_cn;
    for target in 11..=14 {
        s.target_bond_level = Some(target);
        assert!(!eligible_slot_for_observation(
            &p,
            &s,
            &BTreeSet::new(),
            name,
            9
        ));
        assert!(eligible_slot_for_observation(
            &p,
            &s,
            &BTreeSet::new(),
            name,
            10
        ));
        for (cap, expected) in [(10, 1), (11, 0)] {
            let live = gauges(&[(1, 10, cap), (6, 8, 10)]);
            assert_eq!(
                plan_rotations(&p, &s, &BTreeSet::new(), &live)
                    .unwrap()
                    .len(),
                expected
            );
        }
    }
    s.target_bond_level = Some(9);
    assert!(eligible_slot_for_observation(
        &p,
        &s,
        &BTreeSet::new(),
        name,
        9
    ));
}

#[test]
fn autofill_only_opens_unprotected_due_slots_and_keeps_legacy_defaults() {
    let p = project();
    let mut s: BondRotationSettings =
        serde_json::from_value(json!({"enabled":true,"slots":[]})).unwrap();
    assert!(!s.auto_fill);
    s.auto_fill = true;
    s.target_bond_level = Some(9);
    let protected = BTreeSet::from(["d".to_owned()]);
    let gauge = BondGauge { level: 9, cap: 10 };
    let pick = |i, settings: &BondRotationSettings| {
        selection_for_slot(&p, i, settings, None, &protected, Some(&gauge)).unwrap()
    };
    assert_eq!(pick(1, &s), Some(Selection::Autofill));
    assert_eq!(pick(2, &s), None);
    assert_eq!(pick(3, &s), None);
    s.fixed_slot_ids.push("b".into());
    assert_eq!(pick(1, &s), None);
    s.fixed_slot_ids.clear();
    s.target_bond_level = Some(12);
    assert_eq!(pick(1, &s), None);
}

#[test]
fn only_an_authorized_fifteen_cap_can_hand_off_a_fixed_seat() {
    let p = project();
    let s = BondRotationSettings {
        enabled: true,
        auto_fill: true,
        fixed_slot_ids: vec!["b".into()],
        ..Default::default()
    };
    let mut policy = crate::models::AutoDreamfireSettings {
        enabled: true,
        whitelist_servant_ids: vec![2],
        ..Default::default()
    };
    let pick = |level,
                cap,
                policy: &crate::models::AutoDreamfireSettings,
                protected: &BTreeSet<String>| {
        selection_for_slot(
            &p,
            1,
            &s,
            Some(policy),
            protected,
            Some(&BondGauge { level, cap }),
        )
    };
    let empty = BTreeSet::new();
    assert!(pick(15, 15, &policy, &empty).unwrap_err().contains("候补"));
    policy.replacements = vec![1, 2, 16, 50];
    assert_eq!(pick(14, 15, &policy, &empty).unwrap(), None);
    assert_eq!(
        pick(15, 15, &policy, &empty).unwrap(),
        Some(Selection::Successor(vec![16, 50]))
    );
    assert!(pick(15, 15, &policy, &BTreeSet::from(["b".into()])).is_err());
    let cfg = BondRotationSettings {
        enabled: true,
        target_bond_level: Some(15),
        slots: vec![BondRotationSlot {
            slot_id: "b".into(),
            candidates: vec![6, 7],
        }],
        ..Default::default()
    };
    let live = gauges(&[(2, 15, 15), (6, 15, 15), (7, 12, 13)]);
    let mut plan = plan_rotations(&p, &cfg, &empty, &live).unwrap().remove(0);
    assert_eq!(plan.new_servant_id, 7);
    assert_eq!(plan.target_bond_level, Some(15));
    assert_eq!(apply_plan(&p, &plan).unwrap().slots[1].servant_id, Some(7));
    plan.source_bond = BondGauge { level: 14, cap: 14 };
    assert!(apply_plan(&p, &plan).is_err());
    assert!(pick(15, 14, &policy, &empty).is_err());
    assert_eq!(
        pick(15, 16, &policy, &empty).unwrap(),
        Some(Selection::Successor(vec![16, 50]))
    );
    assert!(validate_settings(&p, &cfg, &empty).is_err());
    assert!(plan_rotations(
        &p,
        &cfg,
        &empty,
        &gauges(&[(2, 15, 15), (6, 15, 15), (7, 15, 15)])
    )
    .is_err());
    policy.enabled = false;
    assert_eq!(pick(15, 15, &policy, &empty).unwrap(), None);
}
