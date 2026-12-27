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
fn normal_turn_leaves_czqxdf_slots_three_through_six_available() {
    let mut p = project();
    p.slots.swap(0, 2);
    p.support_servant_id = Some(143); // 恩奇都
    p.slots[1].owned_grand_mode = true;
    let members: Vec<_> = p
        .slots
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            json!({
                "slotIndex": index, "memberId": slot.id, "isSupport": index == 0,
                "servantId": slot.servant_id.or(p.support_servant_id)
            })
        })
        .collect();
    // Exercise the same serialized defaults as protected_slots.
    let scenes: Vec<crate::models::BattleScene> = serde_json::from_value(json!([{
        "id":"scene", "turns":[{
            "id":"turn", "attackMode":"normal",
            "attackPriority":[{"id":"np","card":"servant_1_np","isSupport":true}],
            "criticalStrategy":{"memberPriority":members},
            "advancedCardStrategy":{"customRules":[
                {"id":"one","slots":members[2..5]}, {"id":"two","slots":members[5..]}
            ]}
        }]
    }]))
    .unwrap();
    let protected = referenced_slots(&p, &serde_json::to_value(scenes).unwrap());
    assert!(protected.is_empty(), "{protected:?}");
    assert!(slot_lock_reason(&p, 0, &protected)
        .unwrap()
        .contains("助战"));
    assert!(slot_lock_reason(&p, 1, &protected)
        .unwrap()
        .contains("冠位"));
    for index in 2..6 {
        assert_eq!(slot_lock_reason(&p, index, &protected), None);
    }
}

#[test]
fn only_active_attack_strategy_and_all_preparation_actions_lock_slots() {
    let p = project();
    let mut turn = json!({
        "preparationActions":[{"servant":"servant_1"}],
        "attackPriority":[{"card":"servant_2_np"}],
        "criticalStrategy":{"memberPriority":[{"slotIndex":3}]},
        "advancedCardStrategy":{"customRules":[{"slots":[{"memberId":"e"}]}]}
    });
    assert_eq!(
        referenced_slots(&p, &turn),
        BTreeSet::from(["a".into(), "b".into()])
    );
    for (mode, slot) in [("normal", "b"), ("critical", "d"), ("advanced", "e")] {
        turn["attackMode"] = json!(mode);
        assert_eq!(
            referenced_slots(&p, &turn),
            BTreeSet::from(["a".into(), slot.into()]),
            "{mode}"
        );
    }
    let legacy = json!({
        "attackMode":"critical",
        "preparationActions":[{"servantMemberId":"a"}],
        "servantActions":[{"servant":"servant_2"}],
        "equipmentActions":[{"orderChange":{"back":"servant_4"}}],
        "commandSpellActions":[{"targetMemberId":"e"}]
    });
    assert_eq!(
        referenced_slots(&p, &legacy),
        BTreeSet::from(["a".into(), "b".into(), "d".into(), "e".into()])
    );
}

#[test]
fn critical_priority_locks_only_the_prefix_ahead_of_default_slot_order() {
    let mut p = project();
    p.slots.swap(2, 5);
    for (order, locked) in [
        (vec![], vec![]),
        (vec![0, 1, 2], vec![]),
        (vec![0, 1, 2, 3, 4, 5], vec![]),
        (vec![1, 0, 2, 3, 4, 5], vec![1]),
        (vec![4, 0, 1, 2, 3, 5], vec![4]),
        (vec![2], vec![2]),
        (vec![0, 2], vec![0, 2]),
        (vec![4, 2, 0, 1], vec![4, 2]),
        (vec![5, 0, 1], vec![]),
    ] {
        let items: Vec<_> = order.iter().map(|i| json!({"slotIndex":i})).collect();
        let turn = json!({"attackMode":"critical","criticalStrategy":{"memberPriority":items}});
        let expected = locked
            .into_iter()
            .map(|i: usize| p.slots[i].id.clone())
            .collect();
        assert_eq!(referenced_slots(&p, &turn), expected, "{order:?}");
    }
    let by_identity = json!({"attackMode":"critical","criticalStrategy":{"memberPriority":[
        {"memberId":"e","slotIndex":0}, {"memberId":"a","slotIndex":4}
    ]}});
    assert_eq!(
        referenced_slots(&p, &by_identity),
        BTreeSet::from(["e".into()])
    );
    p.support_servant_id = Some(4);
    let by_card_owner = json!({"attackMode":"critical","criticalStrategy":{"memberPriority":[
        {"slotIndex":5,"servantId":4,"isSupport":true},
        {"slotIndex":0,"servantId":4,"isSupport":false}
    ]}});
    assert_eq!(
        referenced_slots(&p, &by_card_owner),
        BTreeSet::from(["e".into()])
    );
}

#[test]
fn empty_attack_cards_ignore_leftover_identities() {
    let turn = json!({"attackPriority":[
        {"card":null,"memberId":"a","servantId":1},
        {"card":"","memberId":"b","slotIndex":1},
        {"card":"servant_4_np","memberId":"d"}
    ]});
    assert_eq!(
        referenced_slots(&project(), &turn),
        BTreeSet::from(["d".into()])
    );
}

#[test]
fn advanced_startup_actions_only_supply_a_missing_first_turn() {
    let p = project();
    let mut scene = json!({
        "turns":[], "startupActions":[{"servantMemberId":"a"}],
        "controlActions":[{"targetMemberId":"d"}], "mainOutput":{"memberId":"e"}
    });
    assert_eq!(
        referenced_slots(&p, &scene),
        BTreeSet::from(["a".into(), "d".into(), "e".into()])
    );
    scene["turns"] = json!([{"actions":[{"servantMemberId":"b"}]}]);
    assert_eq!(
        referenced_slots(&p, &scene),
        BTreeSet::from(["b".into(), "d".into(), "e".into()])
    );
}

fn project_with_grand_rule() -> Project {
    let mut p = project();
    p.advanced_mode = true;
    p.grand_card_strategy = serde_json::from_value(json!({"customRules":[{
        "id":"project", "slots":[
            {"memberId":"a","servantId":1,"kind":"np"},
            {"kind":"any","color":"any"}, {"kind":"any","color":"any"}
        ]
    }]}))
    .unwrap();
    p
}

#[test]
fn inherited_grand_rules_protect_members_even_with_other_turn_overrides() {
    let p = project_with_grand_rule();
    for scenes in [
        json!([{"id":"wave","turns":[{"id":"one","grandCardStrategy":{}},{"id":"two"}]}]),
        json!([{"id":"wave","turns":[{"id":"one","grandCardStrategy":null}]}]),
        json!([{"id":"first","turns":[{"id":"one","grandCardStrategy":{}}]},
               {"id":"legacy","turns":[]}]),
    ] {
        let scenes: Vec<crate::models::AdvancedBattleScene> =
            serde_json::from_value(scenes).unwrap();
        let protected = referenced_slots(&p, &serde_json::to_value(scenes).unwrap());
        assert_eq!(protected, BTreeSet::from(["a".into()]));
        assert!(validate_settings(&p, &settings(), &protected).is_err());
    }
}

#[test]
fn explicit_grand_strategies_on_every_turn_replace_project_rules() {
    let p = project_with_grand_rule();
    let scenes = json!([{"id":"wave","turns":[
        {"id":"one","grandCardStrategy":{}},
        {"id":"two","grandCardStrategy":{"customRules":[{"id":"turn","slots":[
            {"memberId":"b","servantId":2,"kind":"np"},
            {"kind":"any","color":"any"}, {"kind":"any","color":"any"}
        ]}]}}
    ]}]);
    assert_eq!(referenced_slots(&p, &scenes), BTreeSet::from(["b".into()]));
}

#[test]
fn only_advanced_mode_with_active_grand_inherits_project_rules_on_missing_waves() {
    let mut p = project_with_grand_rule();
    // Without active grand servants, missing waves fall back to ordinary card
    // order (never project.grand_card_strategy).
    assert!(referenced_slots(&p, &json!([])).is_empty());

    // With an active grand servant, Wave 1 (empty scenes) AND overflow waves
    // beyond configured scenes (e.g. Wave 2 when only Wave 1 is configured with
    // explicit turn overrides) fall back to project.grand_card_strategy.
    p.grand_servants = serde_json::from_value(json!([
        {"memberId":"b","slotIndex":1,"servantId":2}
    ]))
    .unwrap();
    assert_eq!(
        referenced_slots(&p, &json!([])),
        BTreeSet::from(["a".into()])
    );
    let one_wave_overridden = json!([{"id":"wave-1","turns":[
        {"id":"one","grandCardStrategy":{}}
    ]}]);
    assert_eq!(
        referenced_slots(&p, &one_wave_overridden),
        BTreeSet::from(["a".into()])
    );

    // Ordinary mode ignores both grand_servants and project.grand_card_strategy.
    p.advanced_mode = false;
    assert!(referenced_slots(&p, &json!([])).is_empty());
    assert!(referenced_slots(&p, &json!([{"turns":[{"attackMode":"normal"}]}])).is_empty());
}

#[test]
fn legacy_rules_only_advanced_scene_does_not_lock_project_grand_strategy() {
    let p = project_with_grand_rule();
    let legacy_rules_only = json!([{
        "id": "wave-1",
        "turns": [],
        "rules": [{
            "id": "legacy-rule",
            "npConditionGroups": [],
            "commandConditionGroups": [],
            "actions": [{
                "type": "attack",
                "id": "atk-1",
                "card": "servant_2_np",
                "memberId": "b",
                "servantId": 2,
                "isSupport": false
            }]
        }]
    }]);
    let scenes: Vec<crate::models::AdvancedBattleScene> =
        serde_json::from_value(legacy_rules_only).unwrap();
    // Only the legacy rule's member ("b") is locked; project-level rule ("a")
    // is NOT executed on a legacy rules-only scene without active grand fallback.
    assert_eq!(
        referenced_slots(&p, &serde_json::to_value(scenes).unwrap()),
        BTreeSet::from(["b".into()])
    );
}

#[test]
fn only_advanced_mode_uses_grand_roles_but_owned_grand_is_always_locked() {
    let mut p = project();
    p.slots[1].owned_grand_mode = true;
    p.grand_servants = serde_json::from_value(json!([
        {"memberId":"a","slotIndex":0,"servantId":1},
        {"slotIndex":3,"servantId":3}
    ]))
    .unwrap();
    let protected = BTreeSet::new();
    for advanced in [false, true] {
        p.advanced_mode = advanced;
        assert!(slot_lock_reason(&p, 1, &protected)
            .unwrap()
            .contains("冠位"));
        for index in [0, 3] {
            assert_eq!(slot_lock_reason(&p, index, &protected).is_some(), advanced);
        }
    }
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
fn ordinary_receipt_requires_a_candidate_allowed_by_both_task_and_saved_project() {
    let mut saved = project();
    saved.bond_rotation = Some(settings());
    let task = crate::runner::RunConfig::from_project(&saved);
    let validate = |saved: &Project| {
        validate_planned_replacement(&project(), &plan(), &task, saved, &BTreeSet::new(), |_| {
            panic!("listed candidates never use autofill")
        })
    };
    validate(&saved).unwrap();
    saved.bond_rotation.as_mut().unwrap().slots[0].candidates = vec![7];
    assert!(validate(&saved).is_err());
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
    assert!(game::unchanged(&a, &b, &[0]));
    b[2] = vec![190; 432];
    assert!(!game::unchanged(&a, &b, &[0]));
    b = a.clone();
    b[6] = vec![190; 432];
    assert!(!game::unchanged(&a, &b, &[0]));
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
fn ordinary_candidates_still_rotate_a_whitelisted_seat_below_fifteen() {
    let p = project();
    let settings = BondRotationSettings {
        enabled: true,
        slots: vec![BondRotationSlot {
            slot_id: "b".into(),
            candidates: vec![6, 7],
        }],
        ..Default::default()
    };
    let policy = crate::models::AutoDreamfireSettings {
        enabled: true,
        whitelist_servant_ids: vec![2],
        ..Default::default()
    };
    let pick = |gauge: Option<&BondGauge>| {
        selection_for_slot(&p, 1, &settings, Some(&policy), &BTreeSet::new(), gauge)
    };
    for gauge in [None, Some(&BondGauge { level: 10, cap: 10 })] {
        assert_eq!(pick(gauge).unwrap(), Some(Selection::Listed(vec![6, 7])));
    }
    assert!(pick(Some(&BondGauge { level: 15, cap: 15 }))
        .unwrap_err()
        .contains("15 绊候补"));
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
    let probe = |policy: &crate::models::AutoDreamfireSettings, protected: &BTreeSet<String>| {
        selection_for_slot(&p, 1, &s, Some(policy), protected, None).unwrap()
    };
    let locked = BTreeSet::from(["b".to_owned()]);
    assert_eq!(probe(&policy, &empty), None);
    assert!(pick(15, 15, &policy, &empty).unwrap_err().contains("候补"));
    policy.replacements = vec![1, 2, 16, 50];
    assert_eq!(probe(&policy, &locked), None);
    assert_eq!(probe(&policy, &empty), Some(Selection::Successor(vec![])));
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

#[test]
fn a_substitute_of_equal_cost_goes_first_and_a_dearer_one_never_fits() {
    // The team of 2026-12-26: seats of cost 4, 16 and 3 shared one list.
    let costs = BTreeMap::from([
        (294, 3),
        (367, 12),
        (320, 12),
        (158, 12),
        (76, 16),
        (32, 7),
    ]);
    let cost = |id: u32| costs.get(&id).copied();
    let list = || vec![367, 320, 158, 76, 32];
    let seat = |servant, spare| {
        Some(SeatCost {
            servant,
            spare,
            essence: 0,
        })
    };
    assert_eq!(by_cost(seat(3, 2), list(), cost), (vec![], list()));
    assert_eq!(
        by_cost(seat(16, 0), list(), cost),
        (vec![76, 367, 320, 158, 32], vec![])
    );
    // Room in the party counts, but only after what costs nothing extra.
    assert_eq!(
        by_cost(seat(7, 5), vec![367, 294, 76, 32], cost),
        (vec![32, 294, 367], vec![76])
    );
    // An unknown cost is left to the game, after everything that surely fits.
    assert_eq!(
        by_cost(seat(7, 0), vec![999, 294, 76], cost),
        (vec![294, 999], vec![76])
    );
    assert_eq!(by_cost(None, list(), cost), (list(), vec![]));

    // Seat 6 printed 3+12 in a party of 115/117. Without its essence there is
    // room for 17, and what needs no removal still goes first.
    let seat = SeatCost {
        servant: 3,
        spare: 2,
        essence: 12,
    };
    let fits: Vec<_> = [3, 1, 5, 12, 17, 18, 28].map(|c| seat.fit(c)).into();
    use CostFit::*;
    assert_eq!(
        fits,
        [Equal, Cheaper, Spare, WithoutEssence, WithoutEssence, Over, Over]
    );
    assert_eq!(by_cost(Some(seat), list(), cost), (list(), vec![]));
}

#[test]
fn the_selector_prints_the_cost_including_an_essence_the_servant_brings() {
    let page: Value = serde_json::from_str(include_str!("fixtures/party-edit-cn.json")).unwrap();
    let rows = |key: &str| -> Vec<crate::screen::OcrFragment> {
        serde_json::from_value(page[key].clone()).unwrap()
    };
    let cards = game::cards(&rows("cards"));
    // The digit of the last card was not read, so the catalog has to answer.
    let mut costs: Vec<_> = cards.iter().map(|c| c.cost).collect();
    assert_eq!(costs.pop(), Some(None));
    assert_eq!(
        costs,
        [28, 28, 28, 28, 28, 28, 28, 28, 28, 3, 12].map(Some)
    );
    // The edit page after the essence of seat 6 came off.
    assert!(game::has_title(&rows("editTitle"), "队伍编制"));
    assert_eq!(
        game::seat_cost(&rows("total"), &rows("band"), 5),
        Some(SeatCost {
            servant: 3,
            spare: 14,
            essence: 0
        })
    );
}

#[test]
fn a_swap_that_gives_up_the_essence_changes_only_that_seat() {
    let mut p = project();
    let mut plan = plan();
    let index = plan.slot_index as usize;
    p.slots[index].craft_essence_id = Some(2020);
    p.slots[index].craft_essence_ids = vec![2020];
    let kept = apply_plan(&p, &plan).unwrap();
    assert_eq!(kept.slots[index].craft_essence_id, Some(2020));
    plan.drop_essence = true;
    let next = apply_plan(&p, &plan).unwrap();
    assert_eq!(next.slots[index].servant_id, Some(plan.new_servant_id));
    assert_eq!(next.slots[index].craft_essence_id, None);
    assert!(next.slots[index].craft_essence_ids.is_empty());
    for (i, slot) in next.slots.iter().enumerate().filter(|(i, _)| *i != index) {
        assert_eq!(
            serde_json::to_value(slot).unwrap(),
            serde_json::to_value(&p.slots[i]).unwrap()
        );
    }
    // Records written before this field still load.
    let mut old = serde_json::to_value(&plan).unwrap();
    old.as_object_mut().unwrap().remove("dropEssence");
    assert!(!serde_json::from_value::<RotationPlan>(old).unwrap().drop_essence);
}

#[test]
fn the_party_page_gives_the_cost_of_a_seat_and_what_is_left() {
    // Read from the page where the swap stopped on 2026-12-26 23:45.
    let page: Value = serde_json::from_str(include_str!("fixtures/party-cost-cn.json")).unwrap();
    let rows = |key: &str| -> Vec<crate::screen::OcrFragment> {
        serde_json::from_value(page[key].clone()).unwrap()
    };
    let (mut total, band) = (rows("total"), rows("band"));
    let costs: Vec<_> = (0..6)
        .map(|i| game::seat_cost(&total, &band, i).unwrap())
        .collect();
    assert!(costs.iter().all(|c| c.spare == 2));
    assert_eq!(
        costs.iter().map(|c| c.servant).collect::<Vec<_>>(),
        [16, 16, 0, 4, 16, 3]
    );
    assert_eq!(
        costs.iter().map(|c| c.essence).collect::<Vec<_>>(),
        [12, 12, 0, 12, 12, 12]
    );
    let number = total.iter_mut().find(|r| r.text.contains('/')).unwrap();
    for unclear in ["115", "120/117", "115/"] {
        number.text = unclear.into();
        let total = std::slice::from_ref(&*number);
        assert_eq!(game::seat_cost(total, &band, 5), None, "{unclear}");
    }
    assert_eq!(game::seat_cost(&rows("total"), &[], 5), None);
}

#[test]
fn essences_shown_in_turn_do_not_count_as_a_changed_party() {
    let mut p = project();
    p.slots = (0..6)
        .map(|i| {
            serde_json::from_value(serde_json::json!({"id":format!("s{i}"), "servantId":i + 2,
                "type":if i == 2 { "support" } else { "servant" }, "ownedGrandMode":i == 0}))
            .unwrap()
        })
        .collect();
    let skip = game::cycling_strips(&p);
    assert_eq!(skip, [6, 8]);
    let before = vec![vec![50; 432]; 12];
    for index in 0..12 {
        let mut after = before.clone();
        after[index] = vec![190; 432];
        assert_eq!(game::unchanged(&before, &after, &skip), skip.contains(&index));
    }
}

#[test]
fn the_printed_cost_decides_whether_an_essence_has_to_go() {
    let bond = || BondGauge { level: 5, cap: 10 };
    let catalog = |id: u32| BTreeMap::from([(1, 16), (2, 12), (3, 12), (4, 28)]).get(&id).copied();
    let run = |seat, ids: &[u32], printed: &[(u32, u32)]| {
        let mut looked = Vec::new();
        let picked = game::pick(
            Some(seat),
            ids.iter().map(|id| (*id, None)),
            catalog,
            |id| {
                looked.push(id);
                let cost = printed.iter().find(|(i, _)| *i == id).map(|(_, c)| *c);
                Ok(Some((bond(), cost)))
            },
        )
        .unwrap();
        (picked.0.map(|p| (p.id, p.drop_essence)), picked.1, looked)
    };
    let seat = SeatCost {
        servant: 16,
        spare: 2,
        essence: 12,
    };
    // The first brings its own essence. The second leaves the seat as it is.
    assert_eq!(
        run(seat, &[1, 2], &[(1, 28), (2, 12)]),
        (Some((2, false)), vec![], vec![1, 2])
    );
    assert_eq!(run(seat, &[1], &[(1, 28)]).0, Some((1, true)));
    // Seat 6 of 2026-12-26: the first of the list is enough, the list is not
    // searched again for others that need the same.
    let six = SeatCost {
        servant: 3,
        spare: 2,
        essence: 12,
    };
    assert_eq!(
        run(six, &[2, 3], &[(2, 12), (3, 12)]),
        (Some((2, true)), vec![], vec![2])
    );
    // With room to spare, a cheaper one still beats a servant whose own essence
    // uses that room up, and an unread card counts as the catalog says.
    let roomy = SeatCost {
        servant: 16,
        spare: 12,
        essence: 12,
    };
    assert_eq!(
        run(roomy, &[1, 2, 3], &[(1, 28), (2, 12)]),
        (Some((2, false)), vec![], vec![1, 2])
    );
    assert_eq!(run(roomy, &[1], &[(1, 28)]).0, Some((1, false)));
    assert_eq!(run(six, &[1], &[]).0, Some((1, true)));
    // A fixed essence leaves only the spare cost.
    let fixed = SeatCost { essence: 0, ..six };
    assert_eq!(
        run(fixed, &[2, 4], &[(2, 12)]),
        (None, vec![2, 4], vec![2, 4])
    );
}

#[test]
fn a_fixed_essence_also_holds_for_a_level_15_successor() {
    let p = project();
    let mut plan = plan();
    plan.drop_essence = true;
    let mut settings = settings();
    let config = |settings: &BondRotationSettings| {
        let mut config = crate::runner::RunConfig::from_project(&p);
        config.bond_rotation = Some(settings.clone());
        config
    };
    let check = |settings: &BondRotationSettings| {
        let mut saved = p.clone();
        saved.bond_rotation = Some(settings.clone());
        validate_planned_replacement(
            &p,
            &plan,
            &config(settings),
            &saved,
            &BTreeSet::new(),
            |_| Ok(true),
        )
    };
    settings.fixed_ce_slot_ids = vec![plan.slot_id.clone()];
    assert!(!keeps_essence(&settings, &plan.slot_id));
    assert_eq!(check(&settings), Ok(()));
    settings.auto_fill = true;
    assert!(keeps_essence(&settings, &plan.slot_id));
    assert!(check(&settings).unwrap_err().contains("礼装已固定"));
}
