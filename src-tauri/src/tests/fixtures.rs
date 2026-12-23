// Fixtures: kept in the parent test module to preserve test names and access.

fn assert_battle_close_button_element(element: &serde_json::Value, x: f64, y: f64, w: f64, h: f64) {
    assert_eq!(
        element["template"].as_str(),
        Some("shared/battle/battle_close_button")
    );
    assert_close(element["region"]["x"].as_f64().unwrap(), x);
    assert_close(element["region"]["y"].as_f64().unwrap(), y);
    assert_close(element["region"]["w"].as_f64().unwrap(), w);
    assert_close(element["region"]["h"].as_f64().unwrap(), h);
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

fn test_project(id: &str, name: &str, advanced_mode: bool) -> Project {
    Project {
        id: id.into(),
        name: name.into(),
        advanced_mode,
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
        repeat_mission: false,
        repeat_mode: Some(ProjectRepeatMode::Single),
        repeat_count: None,
        ap_recovery_items: Vec::new(),
        ap_recovery_order: Default::default(),
        ap_recovery_limits: Default::default(),
    }
}

fn test_battle_scene(id: &str) -> BattleScene {
    BattleScene {
        id: id.into(),
        turns: Vec::new(),
        preparation_actions: Vec::new(),
        servant_actions: Vec::new(),
        equipment_actions: Vec::new(),
        command_spell_actions: Vec::new(),
        enemy_target: None,
        attack_priority: Vec::new(),
    }
}

fn test_advanced_scene(id: &str) -> AdvancedBattleScene {
    AdvancedBattleScene {
        id: id.into(),
        enemy_target: None,
        main_output: None,
        grand_auto_order_change: None,
        command_conditions: Vec::new(),
        control_actions: Vec::new(),
        turns: Vec::new(),
        startup_actions: Vec::new(),
        rules: Vec::new(),
    }
}

fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    build_zip_with_options(
        &entries
            .iter()
            .map(|(name, contents)| (*name, *contents, None))
            .collect::<Vec<_>>(),
    )
}

fn build_zip_with_options(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        for (name, contents, unix_permissions) in entries {
            if unix_permissions.is_some_and(|mode| (mode & 0o170000) == 0o120000) {
                writer
                    .add_symlink(
                        name,
                        String::from_utf8_lossy(contents),
                        SimpleFileOptions::default(),
                    )
                    .unwrap();
                continue;
            }
            let options = unix_permissions.map_or(SimpleFileOptions::default(), |mode| {
                SimpleFileOptions::default().unix_permissions(mode)
            });
            if name.ends_with('/') {
                writer.add_directory(*name, options).unwrap();
            } else {
                writer.start_file(name, options).unwrap();
                writer.write_all(contents).unwrap();
            }
        }
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

fn build_assets_app_manifest(version: u32) -> AssetsAppManifest {
    parse_assets_app_manifest(&format!(
        r#"{{
                "assetsVersion": {version},
                "latestUrl": "https://mash.xiaotongx.com/mash/assets/latest.json"
            }}"#
    ))
    .unwrap()
}

fn build_assets_remote_manifest(latest: u32, patches: &str) -> AssetsRemoteManifest {
    parse_assets_remote_manifest(&format!(
        r#"{{
                "latest": {latest},
                "latestBase": 1,
                "base": {{
                    "version": 1,
                    "packs": [
                        {{
                            "name": "assets-json",
                            "file": "base/v1/assets-json-v1.zip",
                            "sha256": "base-json-sha",
                            "size": 10
                        }},
                        {{
                            "name": "servant-images",
                            "file": "base/v1/servant-images-v1.zip",
                            "sha256": "base-servants-sha",
                            "size": 20
                        }}
                    ]
                }},
                "patches": {patches}
            }}"#
    ))
    .unwrap()
}

fn build_runtime_manifest(
    runtime_version: &str,
    platform: &str,
    runtime_sha256: &str,
) -> RuntimeManifest {
    parse_runtime_manifest(&format!(
        r#"{{
                "platforms": {{
                    "{platform}": {{
                        "runtimeVersion": "{runtime_version}",
                        "runtimeUrl": "https://cdn.example.com/runtime.zip",
                        "runtimeSha256": "{runtime_sha256}"
                    }}
                }}
            }}"#
    ))
    .unwrap()
}

fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[path = "../../build_support.rs"]
mod build_support;
