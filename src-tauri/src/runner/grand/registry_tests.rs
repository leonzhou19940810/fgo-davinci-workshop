use super::*;

#[test]
fn every_grand_class_has_one_definition_with_unique_roles() {
    let definitions = grand_class_definitions();
    assert_eq!(definitions.len(), GrandClass::ALL.len());
    let ids: HashSet<_> = definitions.iter().map(|definition| definition.id).collect();
    assert_eq!(ids.len(), definitions.len());
    assert!(ids.contains(&GrandClass::Saber));
    for definition in definitions {
        let roles: HashSet<_> = definition.roles.iter().map(|role| &role.role).collect();
        assert_eq!(roles.len(), definition.roles.len());
        assert!(!definition.roles.is_empty());
    }
}

#[test]
fn strategy_validation_rejects_duplicate_slots_and_missing_required_roles() {
    let servant = |slot_index, role: &str| GrandServantConfig {
        member_id: None,
        slot_index,
        servant_id: Some(slot_index + 1),
        is_support: false,
        np_card: "auto".into(),
        priority: "damage".into(),
        role: Some(role.into()),
        formation_linked: false,
        lancer_role: None,
    };
    assert!(grand_strategy(GrandClass::Saber)
        .validate_servants(&[servant(0, "main")])
        .is_ok());
    assert!(grand_strategy(GrandClass::Saber)
        .validate_servants(&[servant(0, "main"), servant(0, "deputy")])
        .is_err());
    assert!(grand_strategy(GrandClass::Lancer)
        .validate_servants(&[servant(0, "single")])
        .is_err());
    assert!(grand_strategy(GrandClass::Rider)
        .validate_servants(&[servant(0, "main")])
        .is_ok());
    let assassin = grand_strategy(GrandClass::Assassin);
    assert!(assassin.validate_servants(&[servant(0, "main")]).is_ok());
    assert!(assassin
        .validate_servants(&[servant(0, "main"), servant(1, "deputy")])
        .is_ok());
    assert!(assassin.validate_servants(&[]).is_err());
    assert!(assassin.validate_servants(&[servant(0, "deputy")]).is_err());
    for class in [GrandClass::Archer, GrandClass::Caster] {
        let strategy = grand_strategy(class);
        assert!(strategy.validate_servants(&[servant(0, "main")]).is_ok());
        assert!(strategy
            .validate_servants(&[servant(0, "main"), servant(1, "deputy")])
            .is_ok());
        assert!(strategy.validate_servants(&[]).is_err());
        assert!(strategy.validate_servants(&[servant(0, "deputy")]).is_err());
    }
    assert!(grand_strategy(GrandClass::Extra1Earth)
        .validate_servants(&[servant(0, "aoe")])
        .is_ok());
    assert!(grand_strategy(GrandClass::Extra1Earth)
        .validate_servants(&[servant(0, "single")])
        .is_err());
}

#[test]
fn archer_and_caster_definitions_drive_ui_roles_and_support_class() {
    let definitions = grand_class_definitions();
    for (class, label, servant_class) in [
        (GrandClass::Archer, "弓阶冠位", "Archer"),
        (GrandClass::Caster, "术阶冠位", "Caster"),
    ] {
        let definition = definitions
            .iter()
            .find(|definition| definition.id == class)
            .unwrap();
        assert_eq!(definition.label, label);
        assert_eq!(definition.servant_class, servant_class);
        assert!(definition.selection_group.is_none());
        assert!(!definition.card_priority_enabled);
        assert_eq!(definition.auto_order_change_roles, vec!["main"]);
        assert_eq!(definition.roles.len(), 2);
        assert_eq!(definition.roles[0].role, "main");
        assert!(definition.roles[0].required);
        assert_eq!(definition.roles[1].role, "deputy");
        assert!(!definition.roles[1].required);
    }
}

#[test]
fn rider_definition_uses_extra_like_default_rules() {
    let rider = grand_class_definitions()
        .into_iter()
        .find(|definition| definition.id == GrandClass::Rider)
        .expect("Rider definition");
    assert_eq!(rider.label, "骑阶冠位");
    assert_eq!(rider.servant_class, "Rider");
    assert!(rider.selection_group.is_none());
    assert!(!rider.card_priority_enabled);
    assert_eq!(rider.roles[0].role, "main");
    assert!(rider.roles[0].required);
    assert_eq!(rider.roles[1].role, "deputy");
    assert!(!rider.roles[1].required);
}

#[test]
fn assassin_definition_uses_fire_and_wind_roles() {
    let assassin = grand_strategy(GrandClass::Assassin).definition();
    assert_eq!(assassin.label, "杀阶冠位");
    assert_eq!(assassin.servant_class, "Assassin");
    assert!(assassin.selection_group.is_none());
    assert!(!assassin.card_priority_enabled);
    assert_eq!(assassin.auto_order_change_roles, vec!["main"]);
    for class in [GrandClass::Extra1Fire, GrandClass::Extra2Wind] {
        let extra = grand_strategy(class).definition();
        assert_eq!(assassin.roles.len(), extra.roles.len());
        for (actual, expected) in assassin.roles.iter().zip(extra.roles.iter()) {
            assert_eq!(actual.role, expected.role);
            assert_eq!(actual.label, expected.label);
            assert_eq!(actual.required, expected.required);
        }
    }
}

#[test]
fn extra_definitions_group_stage_options_and_keep_single_optional() {
    let definitions = grand_class_definitions();
    let earth = definitions
        .iter()
        .find(|definition| definition.id == GrandClass::Extra1Earth)
        .expect("Extra1 earth definition");
    assert_eq!(earth.selection_group.as_deref(), Some("extra1"));
    assert_eq!(
        earth.selection_group_label.as_deref(),
        Some("额外职阶 Ⅰ 冠位")
    );
    assert_eq!(earth.selection_option_label.as_deref(), Some("地"));
    assert_eq!(earth.servant_class, "Extra1");
    assert_eq!(earth.roles[0].role, "aoe");
    assert!(earth.roles[0].required);
    assert_eq!(earth.roles[1].role, "single");
    assert!(!earth.roles[1].required);
}
