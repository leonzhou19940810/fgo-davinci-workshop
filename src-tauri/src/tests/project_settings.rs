// Project settings: kept in the parent test module to preserve test names and access.

// --- app UI settings ----------------------------------------------

#[test]
fn app_ui_settings_persist_active_project_id() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("app_ui_settings.json");

    let initial = read_app_ui_settings_from_path(&path).unwrap();
    assert!(initial.active_project_id.is_none());
    assert_eq!(initial.battle_start_panel, BattleStartPanel::OperationLog);

    write_app_ui_settings_to_path(
        &path,
        &AppUiSettings {
            active_project_id: Some("project-2".into()),
            theme: Some("system".into()),
            ..Default::default()
        },
    )
    .unwrap();

    let saved = read_app_ui_settings_from_path(&path).unwrap();
    assert_eq!(saved.active_project_id.as_deref(), Some("project-2"));
    assert_eq!(saved.theme.as_deref(), Some("system"));
    assert_eq!(saved.battle_start_panel, BattleStartPanel::OperationLog);
}

#[test]
fn app_ui_settings_round_trip_battle_start_panel() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("app_ui_settings.json");
    let settings = AppUiSettings {
        battle_start_panel: BattleStartPanel::RunStatus,
        ..Default::default()
    };

    write_app_ui_settings_to_path(&path, &settings).unwrap();

    let saved = read_app_ui_settings_from_path(&path).unwrap();
    assert_eq!(saved.battle_start_panel, BattleStartPanel::RunStatus);
}

#[test]
fn app_color_theme_preserves_legacy_preferences_and_defaults_to_blue() {
    let settings: AppUiSettings = serde_json::from_str(
        r#"{"activeProjectId":"existing-project","theme":"dark","battleStartPanel":"runStatus"}"#,
    )
    .unwrap();
    assert_eq!(settings.color_theme, crate::paths::AppColorTheme::Blue);
    assert!(settings.show_workshop_companion);
    assert_eq!(
        settings.active_project_id.as_deref(),
        Some("existing-project")
    );
    assert_eq!(settings.theme.as_deref(), Some("dark"));
    assert_eq!(settings.battle_start_panel, BattleStartPanel::RunStatus);
}

#[test]
fn project_settings_home_onboarding_is_visible_for_new_and_legacy_profiles() {
    assert!(!AppUiSettings::default().home_onboarding_dismissed);
    let legacy: AppUiSettings =
        serde_json::from_str(r#"{"theme":"dark","showWorkshopCompanion":false}"#).unwrap();
    assert!(!legacy.home_onboarding_dismissed);
    assert!(!legacy.show_workshop_companion);
    assert_eq!(legacy.theme.as_deref(), Some("dark"));
}

#[test]
fn project_settings_home_onboarding_dismissal_round_trips_per_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("first.json");
    let second = tmp.path().join("second.json");
    write_app_ui_settings_to_path(&second, &AppUiSettings::default()).unwrap();
    for dismissed in [true, false] {
        let mut settings = read_app_ui_settings_from_path(&first).unwrap();
        settings.home_onboarding_dismissed = dismissed;
        write_app_ui_settings_to_path(&first, &settings).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&first).unwrap()).unwrap();
        assert_eq!(json["homeOnboardingDismissed"], dismissed);
        let saved = read_app_ui_settings_from_path(&first).unwrap();
        assert_eq!(saved.home_onboarding_dismissed, dismissed);
        let other = read_app_ui_settings_from_path(&second).unwrap();
        assert!(!other.home_onboarding_dismissed);
    }
}

#[test]
fn welcome_guide_is_independent_of_home_onboarding_and_round_trips_per_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("first.json");
    fs::write(&path, r#"{"theme":"dark","homeOnboardingDismissed":true}"#).unwrap();
    let mut settings = read_app_ui_settings_from_path(&path).unwrap();
    assert!(!settings.welcome_guide_dismissed);
    for value in [true, false] {
        settings.welcome_guide_dismissed = value;
        write_app_ui_settings_to_path(&path, &settings).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(wire["welcomeGuideDismissed"], value);
        let saved = read_app_ui_settings_from_path(&path).unwrap();
        assert_eq!(saved.welcome_guide_dismissed, value);
        assert!(saved.home_onboarding_dismissed);
        assert_eq!(saved.theme.as_deref(), Some("dark"));
        let other = read_app_ui_settings_from_path(&tmp.path().join("second.json")).unwrap();
        assert!(!other.welcome_guide_dismissed);
    }
}

#[test]
fn workshop_companion_defaults_on_and_preserves_explicit_preferences() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("app_ui_settings.json");
    let mut settings = read_app_ui_settings_from_path(&path).unwrap();
    assert!(settings.show_workshop_companion);
    assert_eq!(settings.color_theme, crate::paths::AppColorTheme::Blue);
    settings.color_theme = crate::paths::AppColorTheme::Violet;
    for visible in [false, true] {
        settings.show_workshop_companion = visible;
        write_app_ui_settings_to_path(&path, &settings).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["showWorkshopCompanion"], visible);
        let saved = read_app_ui_settings_from_path(&path).unwrap();
        assert_eq!(saved.show_workshop_companion, visible);
        assert_eq!(saved.color_theme, crate::paths::AppColorTheme::Violet);
    }
}

#[test]
fn app_color_themes_round_trip_on_disk_with_camel_case_wire_name() {
    use crate::paths::AppColorTheme;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("app_ui_settings.json");
    for (color_theme, wire_value) in [
        (AppColorTheme::Blue, "blue"),
        (AppColorTheme::Violet, "violet"),
        (AppColorTheme::Gold, "gold"),
    ] {
        let settings = AppUiSettings {
            color_theme,
            theme: Some("dark".into()),
            active_project_id: Some("existing-project".into()),
            ..Default::default()
        };
        write_app_ui_settings_to_path(&path, &settings).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["colorTheme"], wire_value);
        let saved = read_app_ui_settings_from_path(&path).unwrap();
        assert_eq!(saved.color_theme, color_theme);
        assert_eq!(saved.theme.as_deref(), Some("dark"));
        assert_eq!(saved.active_project_id.as_deref(), Some("existing-project"));
    }
    assert!(serde_json::from_str::<AppColorTheme>(r#""neon""#).is_err());
}

#[test]
fn app_ui_settings_round_trip_home_master_figure_id() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("app_ui_settings.json");
    let initial = read_app_ui_settings_from_path(&path).unwrap();
    assert_eq!(initial.home_master_figure_id, None);

    let settings = AppUiSettings {
        home_master_figure_id: Some(470),
        ..Default::default()
    };
    write_app_ui_settings_to_path(&path, &settings).unwrap();

    let saved = read_app_ui_settings_from_path(&path).unwrap();
    assert_eq!(saved.home_master_figure_id, Some(470));
}

#[test]
fn malformed_projects_file_is_reported_without_overwriting_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("projects.json");
    fs::write(&path, "{broken").unwrap();

    let error = read_projects_from_path(&path).unwrap_err();

    assert!(error.contains("项目配置格式错误"));
    assert_eq!(fs::read_to_string(path).unwrap(), "{broken");
}

#[test]
fn teams_copied_from_the_original_mash_are_readable() {
    // The original saves every apple in order, or null. Both made the whole file
    // unreadable: `expected value at line 123 column 24` (2026-12-27).
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("projects.json");
    let mut row = serde_json::to_value(test_project("p", "原版队伍", false)).unwrap();
    for (saved, expected) in [
        (serde_json::json!(["gold", "silver", "bronze", "copper", "rainbow"]), "largeFirst"),
        (serde_json::json!(["copper", "bronze", "silver", "gold", "rainbow"]), "smallFirst"),
        (serde_json::json!(["silver", "gold", "bronze", "copper", "rainbow"]), "smallFirst"),
        (serde_json::json!(["rainbow", "gold", "silver", "bronze", "copper"]), "largeFirst"),
        (serde_json::json!([]), "largeFirst"),
        (serde_json::Value::Null, "largeFirst"),
        (serde_json::json!("smallFirst"), "smallFirst"),
        (serde_json::json!("largeFirst"), "largeFirst"),
    ] {
        row["apRecoveryOrder"] = saved.clone();
        fs::write(&path, serde_json::to_string_pretty(&[&row]).unwrap()).unwrap();
        let projects = read_projects_from_path(&path).unwrap();
        assert_eq!(projects[0].name, "原版队伍");
        let written = serde_json::to_value(&projects[0]).unwrap();
        assert_eq!(written["apRecoveryOrder"], expected, "{saved}");
    }
}

#[test]
fn project_ap_recovery_limits_round_trip_with_unlimited_items() {
    let mut project = test_project("project-ap-limits", "苹果上限", false);
    project.ap_recovery_items = vec![ApRecoveryItem::Gold, ApRecoveryItem::Silver];
    project.ap_recovery_limits = ApRecoveryLimits {
        gold: Some(5),
        silver: None,
        ..Default::default()
    };

    let json = serde_json::to_value(&project).unwrap();
    assert_eq!(json["apRecoveryLimits"]["gold"], serde_json::json!(5));
    assert_eq!(json["apRecoveryLimits"]["silver"], serde_json::Value::Null);

    let restored: Project = serde_json::from_value(json).unwrap();
    assert_eq!(restored.ap_recovery_limits.gold, Some(5));
    assert_eq!(restored.ap_recovery_limits.silver, None);
}

#[test]
fn project_higher_critical_chance_preference_round_trips_as_camel_case() {
    let mut project = test_project("project-crit-preference", "暴击率优先", false);
    project.prefer_higher_critical_chance = true;

    let serialized = serde_json::to_value(&project).unwrap();
    assert_eq!(serialized["preferHigherCriticalChance"], true);

    let deserialized: Project = serde_json::from_value(serialized).unwrap();
    assert!(deserialized.prefer_higher_critical_chance);
}

#[test]
fn project_extra_class_filter_round_trips_disabled() {
    let mut project = test_project("project-1", "Extra filter", false);
    project.recognition_settings = Some(ProjectRecognitionSettings {
        enable_extra_class_filter: Some(false),
        ..ProjectRecognitionSettings::default()
    });

    let serialized = serde_json::to_value(&project).unwrap();
    assert_eq!(
        serialized["recognitionSettings"]["enableExtraClassFilter"],
        serde_json::json!(false)
    );

    let restored: Project = serde_json::from_value(serialized).unwrap();
    assert_eq!(
        restored
            .recognition_settings
            .unwrap()
            .enable_extra_class_filter,
        Some(false)
    );
}

#[test]
fn project_recognition_settings_round_trip_as_camel_case() {
    let json = serde_json::json!({
        "id": "abc",
        "name": "Project Settings",
        "recognitionSettings": {
            "supportCeThreshold": 0.66,
            "supportCeFullGateThreshold": 0.56,
            "supportMlbIconThreshold": 0.77,
            "supportBondIconThreshold": 0.78,
            "skipTeamVerification": false,
        },
    });
    let project: Project = serde_json::from_value(json).unwrap();
    let settings = project.recognition_settings.unwrap();
    assert_eq!(settings.support_ce_threshold, Some(0.66));
    assert_eq!(settings.support_ce_full_gate_threshold, Some(0.56));
    assert_eq!(settings.support_mlb_icon_threshold, Some(0.77));
    assert_eq!(settings.support_bond_icon_threshold, Some(0.78));
    assert_eq!(settings.skip_team_verification, Some(false));

    let serialized = serde_json::to_value(&project).unwrap();
    assert_eq!(serialized["recognitionSettings"]["skipTeamVerification"], false);
    assert_eq!(
        serialized["recognitionSettings"]["supportCeThreshold"],
        serde_json::json!(0.66)
    );
    assert_eq!(
        serialized["recognitionSettings"]["supportCeFullGateThreshold"],
        serde_json::json!(0.56)
    );
}

#[test]
fn project_recognition_settings_allows_partial_overrides() {
    let json = serde_json::json!({
        "id": "abc",
        "name": "Partial Project Settings",
        "recognitionSettings": {
            "supportCeThreshold": 0.66,
        },
    });
    let project: Project = serde_json::from_value(json).unwrap();
    let settings = project.recognition_settings.unwrap();
    assert_eq!(settings.support_ce_threshold, Some(0.66));
    assert_eq!(settings.support_ce_full_gate_threshold, None);
    assert_eq!(settings.support_mlb_icon_threshold, None);
    assert_eq!(settings.support_bond_icon_threshold, None);
    assert_eq!(settings.skip_team_verification, None);

    let serialized = serde_json::to_value(&project).unwrap();
    assert!(serialized["recognitionSettings"]
        .get("skipTeamVerification")
        .is_none());
    assert_eq!(
        serialized["recognitionSettings"]["supportCeThreshold"],
        serde_json::json!(0.66)
    );
    assert!(serialized["recognitionSettings"]
        .get("supportCeFullGateThreshold")
        .is_none());
}

#[test]
fn project_recognition_settings_allows_five_star_ce_drop_stop() {
    let json = serde_json::json!({
        "id": "abc",
        "name": "Drop Stop Project",
        "recognitionSettings": {
            "stopOnFiveStarCeDrop": true,
            "fiveStarCeDropTargetCount": 3,
        },
    });
    let project: Project = serde_json::from_value(json).unwrap();
    let settings = project.recognition_settings.unwrap();

    assert_eq!(settings.stop_on_five_star_ce_drop, Some(true));
    assert_eq!(settings.five_star_ce_drop_target_count, Some(3));

    let serialized = serde_json::to_value(&project).unwrap();
    assert_eq!(
        serialized["recognitionSettings"]["stopOnFiveStarCeDrop"],
        serde_json::json!(true)
    );
    assert_eq!(
        serialized["recognitionSettings"]["fiveStarCeDropTargetCount"],
        serde_json::json!(3)
    );
}

#[test]
fn normalize_project_defaults_enabled_five_star_ce_drop_target_to_one() {
    let mut project = new_project("Drop Stop".into(), false, GrandClass::Saber);
    project.recognition_settings = Some(ProjectRecognitionSettings {
        stop_on_five_star_ce_drop: Some(true),
        five_star_ce_drop_target_count: Some(0),
        ..ProjectRecognitionSettings::default()
    });

    let project = normalize_project(project);

    assert_eq!(
        project
            .recognition_settings
            .unwrap()
            .five_star_ce_drop_target_count,
        Some(1)
    );
}

#[test]
fn effective_recognition_settings_inherit_global_without_project_override() {
    let global = RecognitionSettings {
        noble_phantasm_detection_mode: commands::settings::NoblePhantasmDetectionMode::Card,
        support_ce_threshold: 0.61,
        support_ce_full_gate_threshold: 0.41,
        support_mlb_icon_threshold: 0.62,
        support_bond_icon_threshold: 0.63,
        stop_on_bond_level_up: true,
        stop_on_bond_max_level: false,
        auto_capture_bond_level_up: true,
        verify_skill_activation: true,
        skip_team_verification: true,
        enable_extra_class_filter: false,
        support_full_list_ocr_fallback: true,
        unknown_screen_timeout_count: 120,
        ap_recovery_confirm_wait_ms: 1_500,
        auto_friend_request: false,
    };

    let effective = commands::automation::effective_recognition_settings(global, None);

    assert_eq!(effective.support_ce_threshold, 0.61);
    assert_eq!(effective.support_ce_full_gate_threshold, 0.41);
    assert_eq!(effective.support_mlb_icon_threshold, 0.62);
    assert_eq!(effective.support_bond_icon_threshold, 0.63);
    assert!(effective.stop_on_bond_level_up);
    assert!(!effective.stop_on_bond_max_level);
    assert!(effective.auto_capture_bond_level_up);
    assert!(effective.verify_skill_activation);
    assert!(effective.skip_team_verification);
    assert!(!effective.enable_extra_class_filter);
    assert!(effective.support_full_list_ocr_fallback);
    assert_eq!(effective.unknown_screen_timeout_count, 120);
    assert_eq!(effective.ap_recovery_confirm_wait_ms, 1_500);
    assert_eq!(
        effective.noble_phantasm_detection_mode,
        commands::settings::NoblePhantasmDetectionMode::Card
    );
}

#[test]
fn effective_recognition_settings_use_project_override() {
    let global = RecognitionSettings {
        noble_phantasm_detection_mode: commands::settings::NoblePhantasmDetectionMode::Gauge,
        support_ce_threshold: 0.61,
        support_ce_full_gate_threshold: 0.41,
        support_mlb_icon_threshold: 0.62,
        support_bond_icon_threshold: 0.63,
        stop_on_bond_level_up: false,
        stop_on_bond_max_level: true,
        auto_capture_bond_level_up: true,
        verify_skill_activation: true,
        skip_team_verification: true,
        enable_extra_class_filter: false,
        support_full_list_ocr_fallback: true,
        unknown_screen_timeout_count: 120,
        ap_recovery_confirm_wait_ms: 1_500,
        auto_friend_request: false,
    };
    let project = ProjectRecognitionSettings {
        support_ce_threshold: Some(0.66),
        support_ce_full_gate_threshold: None,
        support_mlb_icon_threshold: Some(0.77),
        support_bond_icon_threshold: None,
        verify_skill_activation: Some(false),
        skip_team_verification: Some(false),
        enable_extra_class_filter: Some(true),
        ..ProjectRecognitionSettings::default()
    };

    let effective = commands::automation::effective_recognition_settings(global, Some(project));

    assert_eq!(effective.support_ce_threshold, 0.66);
    assert_eq!(effective.support_ce_full_gate_threshold, 0.41);
    assert_eq!(effective.support_mlb_icon_threshold, 0.77);
    assert_eq!(effective.support_bond_icon_threshold, 0.63);
    assert!(!effective.stop_on_bond_level_up);
    assert!(effective.stop_on_bond_max_level);
    assert!(effective.auto_capture_bond_level_up);
    assert!(!effective.verify_skill_activation);
    assert!(!effective.skip_team_verification);
    assert!(effective.enable_extra_class_filter);
    assert!(effective.support_full_list_ocr_fallback);
    assert_eq!(effective.unknown_screen_timeout_count, 120);
    assert_eq!(effective.ap_recovery_confirm_wait_ms, 1_500);
    assert_eq!(
        effective.noble_phantasm_detection_mode,
        commands::settings::NoblePhantasmDetectionMode::Gauge
    );
}

#[test]
fn normalize_project_migrates_legacy_repeat_flag_to_infinite_mode() {
    let project = normalize_project(Project {
        id: "abc".into(),
        name: "Legacy".into(),
        advanced_mode: false,
        support_servant_id: None,
        support_servant_variant_key: None,
        support_class_filter: None,
        owned_grand: None,
        use_teapot: false,
        use_storm_pod: false,
        activity_quest: None,
        storm_pod_restock: None,
        bond_rotation: None,
        auto_dreamfire: None,
        inventory_enhance: None,
        support_grand_mode: false,
        support_grand_craft_essence_ids: default_support_grand_craft_essence_ids(),
        support_grand_craft_essence_id_lists: default_support_grand_craft_essence_id_lists(),
        support_grand_craft_essence_mlb_required: default_support_grand_craft_essence_mlb_required(
        ),
        support_grand_bond_ce_mode: SupportGrandBondCeMode::Any,
        grand_class: GrandClass::Saber,
        grand_servants: Vec::new(),
        grand_card_strategy: GrandCardStrategy::default(),
        support_servant_level_min: None,
        support_noble_phantasm_level_min: None,
        support_star_map_score_min: None,
        support_grand_star_map_score_min: None,
        support_skill_level_mins: default_support_skill_level_mins(),
        support_append_skill_level_mins: default_support_append_skill_level_mins(),
        recognition_settings: None,
        disable_auto_skill_target_recognition: false,
        mystic_code_id: None,
        prefer_higher_critical_chance: false,
        slots: default_project_slots(),
        repeat_mission: true,
        repeat_mode: None,
        repeat_count: Some(9),
        ap_recovery_items: Vec::new(),
        ap_recovery_order: Default::default(),
        ap_recovery_limits: Default::default(),
    });

    assert_eq!(project.repeat_mission, true);
    assert!(matches!(
        project.repeat_mode,
        Some(ProjectRepeatMode::Infinite)
    ));
    assert_eq!(project.repeat_count, None);
}
