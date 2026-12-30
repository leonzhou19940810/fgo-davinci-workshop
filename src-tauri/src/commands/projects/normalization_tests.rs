use super::*;
use serde_json::{json, Value};

fn caster_project() -> Project {
    let mut project = new_project("编队关联测试".into(), true, GrandClass::Caster);
    project.slots[0].servant_id = Some(385);
    project.slots[0].servant_variant_key = Some("385:3".into());
    project.slots[0].craft_essence_id = Some(123);
    project.slots[0].owned_grand_mode = true;
    project.slots[0].owned_grand_bond_craft_essence_id = Some(200);
    project.slots[0].owned_grand_craft_essence_id = Some(456);
    project.support_servant_id = Some(385);
    project.support_grand_mode = true;
    project
}

fn role_config(project: &Project, index: usize, role: &str, linked: bool) -> GrandServantConfig {
    let slot = &project.slots[index];
    let (member_id, servant_id, is_support) =
        slot_member_metadata(slot, project.support_servant_id);
    serde_json::from_value(json!({
        "memberId": member_id, "slotIndex": index, "servantId": servant_id,
        "isSupport": is_support, "role": role, "formationLinked": linked,
        "npCard": "arts", "priority": "np"
    }))
    .unwrap()
}

fn json_roles(project: &Project) -> Value {
    serde_json::to_value(&project.grand_servants).unwrap()
}

#[test]
fn legacy_caster_owned_grand_loads_as_main_and_saves_without_losing_configuration() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("projects.json");
    let project = caster_project();
    assert!(project.grand_servants.is_empty());
    write_projects_to_path(&path, &[project.clone()]).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&before).unwrap()[0]["grandServants"],
        json!([])
    );
    let loaded = read_projects_from_path(&path).unwrap();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "loading must not rewrite the account file"
    );
    assert_eq!(loaded[0].grand_servants.len(), 1);
    assert_eq!(
        json_roles(&loaded[0]),
        json!([{
            "memberId": project.slots[0].id, "slotIndex": 0,
            "servantId": 385, "isSupport": false, "role": "main",
            "formationLinked": true, "npCard": "auto", "priority": "damage"
        }])
    );
    assert!(grand_strategy(GrandClass::Caster)
        .validate_servants(&loaded[0].grand_servants)
        .is_ok());
    assert_eq!(loaded[0].slots[0].craft_essence_id, Some(123));
    assert!(loaded[0].slots[0].owned_grand_mode);
    assert_eq!(loaded[0].slots[0].owned_grand_craft_essence_id, Some(456));
    assert_eq!(loaded[0].support_servant_id, Some(385));
    assert!(loaded[0].support_grand_mode);
    write_projects_to_path(&path, &loaded).unwrap();
    let reopened = read_projects_from_path(&path).unwrap();
    assert_eq!(
        serde_json::to_value(&reopened).unwrap(),
        serde_json::to_value(&loaded).unwrap()
    );
}

#[test]
fn formation_linked_wire_flag_preserves_true_and_defaults_legacy_configs_to_false() {
    let legacy = json!({"slotIndex": 0, "role": "main"});
    for flag in [None, Some(false), Some(true)] {
        let mut input = legacy.clone();
        if let Some(flag) = flag {
            input["formationLinked"] = json!(flag);
        }
        let config: GrandServantConfig = serde_json::from_value(input).unwrap();
        assert_eq!(config.formation_linked, flag.unwrap_or(false));
        let output = serde_json::to_value(config).unwrap();
        if flag == Some(true) {
            assert_eq!(output["formationLinked"], json!(true));
        } else {
            assert!(output.get("formationLinked").is_none());
        }
    }
}

#[test]
fn main_role_defaults_cover_compatible_classes_but_not_normal_or_lancer() {
    for definition in grand_class_definitions() {
        let mut project = caster_project();
        project.grand_class = definition.id;
        let normalized = normalize_project(project);
        if definition.roles.iter().any(|role| role.role == "main") {
            assert_eq!(normalized.grand_servants.len(), 1, "{:?}", definition.id);
            assert_eq!(normalized.grand_servants[0].role.as_deref(), Some("main"));
        } else {
            assert!(
                normalized.grand_servants.is_empty(),
                "must not guess single/aoe"
            );
        }
    }
    let mut project = caster_project();
    project.advanced_mode = false;
    assert!(normalize_project(project).grand_servants.is_empty());
}

#[test]
fn explicit_support_main_and_its_settings_win_over_owned_default() {
    let mut project = caster_project();
    let support_index = project
        .slots
        .iter()
        .position(|slot| slot.kind == "support")
        .unwrap();
    project.grand_servants = vec![role_config(&project, support_index, "main", false)];
    let expected = json_roles(&project);
    let normalized = normalize_project(project);
    assert_eq!(json_roles(&normalized), expected);
    assert!(normalized.grand_servants[0].is_support);
    assert_ne!(
        normalized.grand_servants[0].member_id.as_deref(),
        Some(normalized.slots[0].id.as_str())
    );
    assert!(json_roles(&normalized)[0].get("formationLinked").is_none());
}

#[test]
fn linked_main_follows_owned_member_moves_and_replacement_without_touching_explicit_deputy() {
    let mut project = caster_project();
    project.slots[1].servant_id = Some(192);
    project.grand_servants = vec![role_config(&project, 1, "deputy", false)];
    let deputy = json_roles(&project)[0].clone();
    let mut normalized = normalize_project(project);
    assert_eq!(normalized.grand_servants.len(), 2);
    assert_eq!(json_roles(&normalized)[1], deputy);
    normalized.slots.swap(0, 4);
    let mut moved = normalize_project(normalized);
    assert_eq!(moved.grand_servants[0].slot_index, 4);
    assert_eq!(moved.grand_servants[0].servant_id, Some(385));
    assert_eq!(json_roles(&moved)[1], deputy);
    moved.slots[4].servant_id = Some(331);
    let replaced = normalize_project(moved);
    assert_eq!(replaced.grand_servants[0].servant_id, Some(331));
    assert_eq!(replaced.grand_servants[0].np_card, "auto");
    assert_eq!(json_roles(&replaced)[1], deputy);
}

#[test]
fn cancelled_invalid_and_incompatible_owned_grand_remove_only_linked_roles() {
    for state in [
        "cancelled",
        "member_removed",
        "member_replaced",
        "normal",
        "lancer",
    ] {
        let mut project = caster_project();
        project.grand_servants = vec![role_config(&project, 0, "main", true)];
        match state {
            "cancelled" => project.slots[0].owned_grand_mode = false,
            "member_removed" => project.slots[0].servant_id = None,
            "member_replaced" => {
                project.slots[0].servant_id = Some(192);
                project.slots[0].clear_owned_grand();
            }
            "normal" => project.advanced_mode = false,
            "lancer" => project.grand_class = GrandClass::Lancer,
            _ => unreachable!(),
        }
        assert!(
            normalize_project(project).grand_servants.is_empty(),
            "{state}"
        );
    }
    let mut project = caster_project();
    project.slots[1].servant_id = Some(192);
    project.grand_servants = vec![
        role_config(&project, 0, "main", true),
        role_config(&project, 1, "deputy", false),
    ];
    let deputy = json_roles(&project)[1].clone();
    project.slots[0].owned_grand_mode = false;
    assert_eq!(json_roles(&normalize_project(project)), json!([deputy]));
}

#[test]
fn legacy_project_owned_grand_migrates_one_way_into_slot_owned_grand_mode() {
    let mut project = new_project("旧冠位迁移".into(), true, GrandClass::Caster);
    project.slots[0].servant_id = Some(385);
    project.owned_grand = Some(OwnedGrand {
        slot_id: project.slots[0].id.clone(),
        servant_id: 385,
        equip_bond_ce: true,
        extra_ce_id: Some(456),
    });
    let normalized = normalize_project(project);
    assert!(normalized.owned_grand.is_none());
    assert!(normalized.slots[0].owned_grand_mode);
    assert_eq!(normalized.slots[0].owned_grand_craft_essence_id, Some(456));
    assert_eq!(normalized.grand_servants.len(), 1);
    assert_eq!(normalized.grand_servants[0].role.as_deref(), Some("main"));
    let serialized = serde_json::to_value(&normalized).unwrap();
    assert!(serialized.get("ownedGrand").is_none());
}

#[test]
fn explicit_owned_deputy_is_not_rebound_or_duplicated_into_main() {
    let mut project = caster_project();
    project.grand_servants = vec![role_config(&project, 0, "deputy", false)];
    let expected = json_roles(&project);
    let normalized = normalize_project(project);
    assert_eq!(json_roles(&normalized), expected);
    assert!(grand_strategy(GrandClass::Caster)
        .validate_servants(&normalized.grand_servants)
        .is_err());
}

#[test]
fn activity_target_persists_through_existing_project_storage_without_changing_commands() {
    let tmp=tempfile::tempdir().unwrap(); let file=tmp.path().join("projects.json");
    let mut project=caster_project();
    project.activity_quest=Some(crate::models::ActivityQuestTarget {quest_id:700,ap:40,storm_pods:1,free_quest:true});
    write_projects_to_path(&file,&[project.clone()]).unwrap();
    let reopened=read_projects_from_path(&file).unwrap();
    assert_eq!(reopened[0].activity_quest, project.activity_quest);
    assert_eq!(reopened[0].slots[0].craft_essence_id, project.slots[0].craft_essence_id);
    let config=crate::runner::RunConfig::from_project(&reopened[0]);
    assert_eq!(config.activity_quest,project.activity_quest);
    project.activity_quest=None; write_projects_to_path(&file,&[project]).unwrap();
    assert!(read_projects_from_path(&file).unwrap()[0].activity_quest.is_none());
}
