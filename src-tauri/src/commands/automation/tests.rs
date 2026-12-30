use super::*;

#[test]
fn selects_available_outfit_icons_for_both_genders_of_the_configured_mystic_code() {
    let assets = tempfile::tempdir().unwrap();
    let selected = assets.path().join("10");
    let other = assets.path().join("20");
    std::fs::create_dir(&selected).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("item-female.png"), []).unwrap();
    assert!(mystic_code_item_templates(assets.path(), 10).is_empty());

    let male = selected.join("item-male.png");
    let female = selected.join("item-female.png");
    std::fs::write(&male, []).unwrap();
    assert_eq!(
        mystic_code_item_templates(assets.path(), 10),
        vec![male.clone()]
    );

    std::fs::write(&female, []).unwrap();
    assert_eq!(
        mystic_code_item_templates(assets.path(), 10),
        vec![female, male]
    );
}

#[test]
fn input_size_for_taps_uses_stream_when_adb_size_missing() {
    assert_eq!(input_size_for_taps(None, (1920, 1080)), (1920, 1080));
}

#[test]
fn input_size_for_taps_prefers_adb_size_with_matching_orientation() {
    assert_eq!(
        input_size_for_taps(Some((2560, 1440)), (1920, 1080)),
        (2560, 1440)
    );
}

#[test]
fn input_size_for_taps_swaps_adb_size_to_match_stream_orientation() {
    assert_eq!(
        input_size_for_taps(Some((1080, 1920)), (1920, 1080)),
        (1920, 1080)
    );
}

#[test]
fn stream_mapping_debug_message_reports_mismatched_dimensions() {
    assert_eq!(
        stream_mapping_debug_message("runner", (2560, 1440), (1920, 1080)),
        Some("[runner] using adb input size 2560x1440 with stream frame 1920x1080".to_string())
    );
    assert_eq!(
        stream_mapping_debug_message("runner", (1920, 1080), (1920, 1080)),
        None
    );
}

#[test]
fn scrcpy_stream_start_user_message_recommends_adb_reset_for_offline_device() {
    let error = concat!(
        "start_stream failed: failed to start stream: adb -s 127.0.0.1:5555 push ",
        "/tmp/scrcpy-server.jar /data/local/tmp/scrcpy-server.jar failed (1): ",
        "adb: error: failed to get feature set: device offline"
    );

    assert_eq!(
        scrcpy_stream_start_user_message(error),
        Some(ADB_RESET_USER_MESSAGE)
    );
    assert_eq!(scrcpy_stream_start_user_message("decoder stopped"), None);
}

#[test]
fn effective_recognition_settings_skip_team_verification_only_when_opted_in() {
    for skip in [false, true] {
        let global = RecognitionSettings {
            skip_team_verification: skip,
            ..Default::default()
        };
        for value in [None, Some(false), Some(true)] {
            let project = ProjectRecognitionSettings {
                skip_team_verification: value,
                ..Default::default()
            };
            let effective = effective_recognition_settings(global, Some(project));
            assert_eq!(effective.skip_team_verification, value.unwrap_or(skip));
            assert!(!effective.verify_skill_activation);
        }
    }
}

#[test]
fn battle_team_verification_honors_opt_in_and_preserves_inherited_chapter_skip() {
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    for inherited in [false, true] {
        let mut config = RunConfig::from_project(&project);
        config.chapter_clear = inherited;
        config.skip_team_verification = inherited;
        for preference in [true, false] {
            let settings = RecognitionSettings {
                skip_team_verification: preference,
                ..Default::default()
            };
            battle::apply_team_verification_setting(&mut config, &settings);
            assert_eq!(config.skip_static_team_verification, preference);
            assert_eq!(config.skip_team_verification, inherited);
        }
    }
}

#[test]
fn battle_setting_skips_static_verification_for_owned_grand_teams_too() {
    let mut project =
        crate::commands::projects::new_project("test".into(), false, Default::default());
    let settings = RecognitionSettings {
        skip_team_verification: true,
        ..Default::default()
    };
    for (normal, bond, extra) in [
        (Some(1), None, None),
        (None, Some(2), None),
        (None, None, Some(3)),
    ] {
        let slot = &mut project.slots[0];
        slot.servant_id = Some(1);
        slot.owned_grand_mode = true;
        slot.craft_essence_id = normal;
        slot.owned_grand_bond_craft_essence_id = bond;
        slot.owned_grand_craft_essence_id = extra;
        let mut config = RunConfig::from_project(&project);
        battle::apply_team_verification_setting(&mut config, &settings);
        assert!(config.skip_static_team_verification);
        assert!(!config.skip_team_verification);
    }
}

#[test]
fn effective_recognition_settings_inherit_global_skill_activation_verification() {
    let global = RecognitionSettings {
        verify_skill_activation: true,
        ..RecognitionSettings::default()
    };

    let effective = effective_recognition_settings(global, None);

    assert!(effective.verify_skill_activation);
}

#[test]
fn effective_recognition_settings_project_overrides_skill_activation_verification() {
    let global = RecognitionSettings {
        verify_skill_activation: true,
        ..RecognitionSettings::default()
    };
    let project = ProjectRecognitionSettings {
        verify_skill_activation: Some(false),
        ..ProjectRecognitionSettings::default()
    };

    let effective = effective_recognition_settings(global, Some(project));

    assert!(!effective.verify_skill_activation);
}

fn requested_team() -> crate::models::Project {
    use crate::runner::ApRecoveryItem::{Gold, Rainbow};
    let mut project =
        crate::commands::projects::new_project("周回".into(), false, Default::default());
    project.repeat_mode = Some(crate::ProjectRepeatMode::Infinite);
    project.ap_recovery_items = vec![Gold, Rainbow];
    project.use_teapot = true;
    project.use_storm_pod = true;
    project.activity_quest = Some(crate::models::ActivityQuestTarget {
        quest_id: 9001,
        ap: 40,
        storm_pods: 1,
        free_quest: false,
    });
    project.bond_rotation = Some(crate::BondRotationSettings {
        enabled: true,
        ..Default::default()
    });
    project.inventory_enhance = Some(crate::models::InventoryEnhanceSettings {
        enabled: true,
        ..Default::default()
    });
    crate::commands::projects::normalize_project(project)
}

fn run_request(value: serde_json::Value) -> RunRequest {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_start_page_names_the_team_and_cannot_send_run_settings() {
    assert!(serde_json::from_value::<RunRequest>(serde_json::json!({
        "projectId": "p", "apRecoveryItems": ["rainbow"]
    }))
    .is_err());
    assert!(serde_json::from_value::<RunRequest>(serde_json::json!({})).is_err());
}

#[test]
fn quartz_is_only_spent_on_a_run_the_player_confirmed_it_for() {
    use crate::runner::ApRecoveryItem::{Gold, Rainbow};
    let project = requested_team();
    for (confirmed, expected) in [(false, vec![Gold]), (true, vec![Gold, Rainbow])] {
        let request = run_request(serde_json::json!({
            "projectId": project.id, "quartzConfirmed": confirmed
        }));
        assert_eq!(request.battle(&project, Server::Cn).ap_recovery_items, expected);
        assert_eq!(request.quest_list(&project).ap_recovery_items, expected);
    }
}

#[test]
fn the_battle_page_runs_the_saved_team_as_it_is() {
    let project = requested_team();
    let request = run_request(serde_json::json!({ "projectId": project.id }));
    let config = request.battle(&project, Server::Cn);
    assert!(config.repeat_mission && config.use_teapot && config.use_storm_pod);
    assert!(config.activity_quest.is_some() && config.rotates_bond_slots());
    assert!(config.inventory_enhance);
    // The full-inventory strengthening page exists on the CN server only.
    assert!(!request.battle(&project, Server::Jp).inventory_enhance);
    assert!(!request.quest_list(&project).inventory_enhance);
}

#[test]
fn quest_lists_ignore_the_repeat_setting_of_the_team() {
    let mut project = requested_team();
    let request = run_request(serde_json::json!({ "projectId": project.id }));
    for (mode, count) in [
        (crate::ProjectRepeatMode::Infinite, None),
        (crate::ProjectRepeatMode::Count, Some(7)),
    ] {
        project.repeat_mode = Some(mode);
        project.repeat_count = count;
        let config = request.quest_list(&project);
        assert!(!config.repeat_mission && config.max_mission_runs.is_none());
    }
}

#[test]
fn farming_a_located_quest_spends_no_items_and_drops_the_saved_quest() {
    let project = requested_team();
    let request = run_request(serde_json::json!({
        "projectId": project.id, "quartzConfirmed": true, "farmRuns": 5
    }));
    let config = request.battle(&project, Server::Cn);
    assert_eq!(config.max_mission_runs, Some(5));
    assert!(!config.repeat_mission && config.ap_recovery_items.is_empty());
    assert!(!config.use_teapot && !config.use_storm_pod && !config.inventory_enhance);
    // The route found just before is the quest, not the one saved with the team.
    assert!(config.activity_quest.is_none() && !config.rotates_bond_slots());
}
