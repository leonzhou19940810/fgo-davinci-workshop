use super::*;
use crate::adb::BLUESTACKS_SERIAL;

#[test]
fn adb_selection_lifecycle_is_runtime_only() {
    let settings = AdbDeviceSettings {
        selected_adb_serial: Some("emulator-5554".into()),
        selection_revision: 42,
        selection_closing: true,
        ..Default::default()
    };
    let json = serde_json::to_value(&settings).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "selectedAdbSerial": "emulator-5554" })
    );
    let loaded: AdbDeviceSettings = serde_json::from_value(json).unwrap();
    assert_eq!(loaded.selection_revision, 0);
    assert!(!loaded.selection_closing);
    assert_eq!(loaded.selected_adb_serial, settings.selected_adb_serial);
}

#[test]
fn support_ce_threshold_accepts_configured_range() {
    assert_eq!(RecognitionSettings::default().support_ce_threshold, 0.70);
    assert_eq!(RecognitionSettings::default().support_ce_full_gate_threshold, 0.60);
    assert_eq!(normalize_support_ce_threshold(0.50).unwrap(), 0.50);
    assert_eq!(normalize_support_ce_threshold(0.55).unwrap(), 0.55);
    assert_eq!(normalize_support_ce_threshold(0.60).unwrap(), 0.60);
    assert_eq!(normalize_support_ce_threshold(0.70).unwrap(), 0.70);
    assert_eq!(normalize_support_ce_threshold(0.85).unwrap(), 0.85);
}

#[test]
fn support_ce_threshold_rejects_invalid_values() {
    assert!(normalize_support_ce_threshold(0.49).is_err());
    assert!(normalize_support_ce_threshold(0.86).is_err());
    assert!(normalize_support_ce_threshold(f64::NAN).is_err());
}

#[test]
fn support_icon_threshold_accepts_configured_range() {
    assert_eq!(
        normalize_support_icon_threshold(0.60, "满破图标阈值").unwrap(),
        0.60
    );
    assert_eq!(
        normalize_support_icon_threshold(0.70, "满破图标阈值").unwrap(),
        0.70
    );
    assert_eq!(
        normalize_support_icon_threshold(0.85, "满破图标阈值").unwrap(),
        0.85
    );
}

#[test]
fn support_icon_threshold_rejects_invalid_values() {
    assert!(normalize_support_icon_threshold(0.59, "牵绊图标阈值").is_err());
    assert!(normalize_support_icon_threshold(0.86, "牵绊图标阈值").is_err());
    assert!(normalize_support_icon_threshold(f64::NAN, "牵绊图标阈值").is_err());
}

#[test]
fn support_ce_full_gate_threshold_accepts_configured_range() {
    assert_eq!(
        normalize_support_ce_full_gate_threshold(0.40).unwrap(),
        0.40
    );
    assert_eq!(
        normalize_support_ce_full_gate_threshold(0.60).unwrap(),
        0.60
    );
    assert_eq!(
        normalize_support_ce_full_gate_threshold(0.70).unwrap(),
        0.70
    );
}

#[test]
fn support_ce_full_gate_threshold_rejects_invalid_values() {
    assert!(normalize_support_ce_full_gate_threshold(0.39).is_err());
    assert!(normalize_support_ce_full_gate_threshold(0.71).is_err());
    assert!(normalize_support_ce_full_gate_threshold(f64::NAN).is_err());
}

#[test]
fn recognition_settings_default_disables_bond_auto_stop() {
    let settings = RecognitionSettings::default();

    assert!(!settings.stop_on_bond_level_up);
    assert!(!settings.stop_on_bond_max_level);
    assert!(!settings.auto_capture_bond_level_up);
    assert!(!settings.verify_skill_activation);
    assert!(!settings.skip_team_verification);
    assert!(settings.enable_extra_class_filter);
    assert!(!settings.support_full_list_ocr_fallback);
    assert_eq!(
        settings.unknown_screen_timeout_count,
        UNKNOWN_SCREEN_TIMEOUT_COUNT_DEFAULT
    );
}

#[test]
fn recognition_settings_deserializes_legacy_json_with_bond_auto_stop_defaults() {
    let settings: RecognitionSettings = serde_json::from_value(serde_json::json!({
        "noblePhantasmDetectionMode": "card",
        "supportCeThreshold": 0.7,
        "supportCeFullGateThreshold": 0.6,
        "supportMlbIconThreshold": 0.7,
        "supportBondIconThreshold": 0.7
    }))
    .unwrap();

    assert!(!settings.stop_on_bond_level_up);
    assert!(!settings.stop_on_bond_max_level);
    assert!(!settings.auto_capture_bond_level_up);
    assert!(!settings.verify_skill_activation);
    assert!(!settings.skip_team_verification);
    assert!(settings.enable_extra_class_filter);
    assert!(!settings.support_full_list_ocr_fallback);
    assert_eq!(
        settings.unknown_screen_timeout_count,
        UNKNOWN_SCREEN_TIMEOUT_COUNT_DEFAULT
    );
}

#[test]
fn recognition_settings_loads_explicit_team_verification_preference() {
    let root = tempfile::tempdir().unwrap();
    for skip in [true, false] {
        let settings = RecognitionSettings {
            skip_team_verification: skip,
            ..Default::default()
        };
        let json = serde_json::to_value(settings).unwrap();
        assert_eq!(json["skipTeamVerification"], skip);
        std::fs::write(
            root.path().join("recognition_settings.json"),
            serde_json::to_vec(&json).unwrap(),
        )
        .unwrap();
        let loaded = load_recognition_settings(root.path()).unwrap();
        assert_eq!(loaded.skip_team_verification, skip);
        assert!(!loaded.verify_skill_activation);
    }
}

#[test]
fn recognition_settings_round_trips_disabled_extra_class_filter() {
    let settings = RecognitionSettings {
        enable_extra_class_filter: false,
        ..RecognitionSettings::default()
    };

    let serialized = serde_json::to_value(settings).unwrap();
    assert_eq!(
        serialized["enableExtraClassFilter"],
        serde_json::json!(false)
    );

    let restored: RecognitionSettings = serde_json::from_value(serialized).unwrap();
    assert!(!restored.enable_extra_class_filter);
}

#[test]
fn recognition_settings_round_trips_full_list_support_ocr_fallback() {
    let settings = RecognitionSettings {
        support_full_list_ocr_fallback: true,
        ..RecognitionSettings::default()
    };

    let serialized = serde_json::to_value(settings).unwrap();
    assert_eq!(
        serialized["supportFullListOcrFallback"],
        serde_json::json!(true)
    );

    let restored: RecognitionSettings = serde_json::from_value(serialized).unwrap();
    assert!(restored.support_full_list_ocr_fallback);
}

#[test]
fn unknown_screen_timeout_count_accepts_configured_range() {
    assert_eq!(
        normalize_unknown_screen_timeout_count(UNKNOWN_SCREEN_TIMEOUT_COUNT_MIN, "识别超时次数")
            .unwrap(),
        UNKNOWN_SCREEN_TIMEOUT_COUNT_MIN
    );
    assert_eq!(
        normalize_unknown_screen_timeout_count(UNKNOWN_SCREEN_TIMEOUT_COUNT_MAX, "识别超时次数")
            .unwrap(),
        UNKNOWN_SCREEN_TIMEOUT_COUNT_MAX
    );
    assert_eq!(
        normalize_unknown_screen_timeout_count(
            UNKNOWN_SCREEN_TIMEOUT_COUNT_UNLIMITED,
            "识别超时次数"
        )
        .unwrap(),
        UNKNOWN_SCREEN_TIMEOUT_COUNT_UNLIMITED
    );
}

#[test]
fn unknown_screen_timeout_count_rejects_values_outside_range() {
    assert!(normalize_unknown_screen_timeout_count(0, "识别超时次数").is_err());
    assert!(normalize_unknown_screen_timeout_count(
        UNKNOWN_SCREEN_TIMEOUT_COUNT_MAX + 1,
        "识别超时次数"
    )
    .is_err());
}

#[test]
fn generic_timeout_update_keeps_state_unchanged_when_persistence_fails() {
    let state = Mutex::new(RecognitionSettings::default());

    let result = update_persisted_state(
        &state,
        |settings| settings.unknown_screen_timeout_count = 200,
        |_| Err("write failed".to_string()),
    );

    assert_eq!(result.unwrap_err(), "write failed");
    assert_eq!(
        state.lock().unwrap().unknown_screen_timeout_count,
        UNKNOWN_SCREEN_TIMEOUT_COUNT_DEFAULT
    );
}

#[test]
fn generic_setting_update_publishes_persisted_state() {
    let state = Mutex::new(RecognitionSettings::default());

    let result = update_persisted_state(
        &state,
        |settings| settings.unknown_screen_timeout_count = 200,
        |_| Ok(()),
    )
    .unwrap();

    assert_eq!(result.unknown_screen_timeout_count, 200);
    assert_eq!(state.lock().unwrap().unknown_screen_timeout_count, 200);
}

#[test]
fn generic_setting_update_keeps_memory_unchanged_when_persistence_fails() {
    let state = Mutex::new(RecognitionSettings::default());

    let result = update_persisted_state(
        &state,
        |settings| settings.verify_skill_activation = true,
        |_| Err("write failed".to_string()),
    );

    assert_eq!(result.unwrap_err(), "write failed");
    assert!(!state.lock().unwrap().verify_skill_activation);
}

#[test]
fn adb_device_settings_migrates_legacy_bluestack_setting() {
    let settings = adb_device_settings_from_value(&serde_json::json!({
        "useBluestack": true,
    }));

    assert_eq!(
        settings.selected_adb_serial.as_deref(),
        Some(BLUESTACKS_SERIAL)
    );
}

#[test]
fn adb_device_settings_prefers_selected_serial_over_legacy_flag() {
    let settings = adb_device_settings_from_value(&serde_json::json!({
        "useBluestack": true,
        "selectedAdbSerial": " emulator-5554 ",
    }));

    assert_eq!(
        settings.selected_adb_serial.as_deref(),
        Some("emulator-5554")
    );
}

#[test]
fn enabling_bond_max_auto_stop_disables_level_up_auto_stop() {
    let mut settings = RecognitionSettings {
        stop_on_bond_level_up: true,
        ..RecognitionSettings::default()
    };

    apply_stop_on_bond_max_level(&mut settings, true);

    assert!(!settings.stop_on_bond_level_up);
    assert!(settings.stop_on_bond_max_level);
}

#[test]
fn disabling_bond_level_up_auto_stop_does_not_affect_max_auto_stop() {
    let mut settings = RecognitionSettings {
        stop_on_bond_level_up: true,
        stop_on_bond_max_level: true,
        ..RecognitionSettings::default()
    };

    apply_stop_on_bond_level_up(&mut settings, false);

    assert!(!settings.stop_on_bond_level_up);
    assert!(settings.stop_on_bond_max_level);
}

#[test]
fn loading_normalizes_bond_max_auto_stop_to_disable_level_up() {
    let settings = RecognitionSettings {
        stop_on_bond_level_up: true,
        stop_on_bond_max_level: true,
        ..RecognitionSettings::default()
    };
    let normalized = RecognitionSettings {
        stop_on_bond_level_up: settings.stop_on_bond_level_up && !settings.stop_on_bond_max_level,
        ..settings
    };

    assert!(!normalized.stop_on_bond_level_up);
    assert!(normalized.stop_on_bond_max_level);
}

#[test]
fn ap_recovery_wait_defaults_for_legacy_settings_and_round_trips_milliseconds() {
    let legacy: RecognitionSettings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(legacy.ap_recovery_confirm_wait_ms, 1_000);
    assert_eq!(
        RecognitionSettings::default().ap_recovery_confirm_wait_ms,
        1_000
    );
    let settings = RecognitionSettings {
        ap_recovery_confirm_wait_ms: 1_750,
        ..legacy
    };
    let json = serde_json::to_value(settings).unwrap();
    assert_eq!(json["apRecoveryConfirmWaitMs"], 1_750);
    let restored: RecognitionSettings = serde_json::from_value(json).unwrap();
    assert_eq!(restored.ap_recovery_confirm_wait_ms, 1_750);
}

#[test]
fn ap_recovery_wait_requires_at_least_500_ms_and_rejects_excessive_waits() {
    for value in [500, 1_000, 1_750, AP_RECOVERY_CONFIRM_WAIT_MS_MAX] {
        assert_eq!(normalize_ap_recovery_confirm_wait_ms(value).unwrap(), value);
    }
    for value in [0, 1, 499] {
        assert!(normalize_ap_recovery_confirm_wait_ms(value).is_err());
    }
    assert!(normalize_ap_recovery_confirm_wait_ms(AP_RECOVERY_CONFIRM_WAIT_MS_MAX + 1).is_err());
    for value in [serde_json::json!(-1), serde_json::json!(1.5)] {
        assert!(
            serde_json::from_value::<RecognitionSettings>(serde_json::json!({
                "apRecoveryConfirmWaitMs": value
            }))
            .is_err()
        );
    }
}

#[test]
fn update_notes_show_only_versions_after_the_installed_version_through_the_target() {
    let history = serde_json::json!({
        "0.35.0": "未来版本",
        "0.34.0": "目标版本的重复记录",
        "0.33.0": "较新的中间版本",
        "0.32.0": "较旧的中间版本",
        "0.31.0": "当前版本",
        "0.30.0": "更早版本"
    });

    assert_eq!(
        update_notes::format_update_notes("0.31.0", "0.34.0", Some("目标版本"), &history)
            .as_deref(),
        Some("v0.34.0\n\n目标版本\n\nv0.33.0\n\n较新的中间版本\n\nv0.32.0\n\n较旧的中间版本")
    );
    assert_eq!(
        update_notes::format_update_notes("0.33.0", "0.34.0", Some("目标版本"), &history)
            .as_deref(),
        Some("目标版本")
    );
}

#[test]
fn update_notes_keep_valid_history_and_fall_back_for_older_feeds() {
    let history = serde_json::json!({
        "0.34.0-beta.2": "之前的 Beta",
        "0.34.0-beta.10": "中间 Beta",
        "0.34.0-beta.11": false,
        "0.34.0": "未来正式版",
        "unknown": "无效版本"
    });

    assert_eq!(
        update_notes::format_update_notes(
            "0.34.0-beta.2",
            "0.34.0-beta.12",
            Some("Mash 0.34.0-beta.12"),
            &history,
        )
        .as_deref(),
        Some("v0.34.0-beta.10\n\n中间 Beta")
    );
    assert_eq!(
        update_notes::format_update_notes(
            "0.35.0",
            "0.36.0",
            Some("DaVinci 0.36.0"),
            &serde_json::Value::Null,
        )
        .as_deref(),
        None
    );
    assert_eq!(
        update_notes::format_update_notes(
            "0.35.0",
            "0.36.0",
            Some("达·芬奇工房 0.36.0"),
            &serde_json::Value::Null,
        )
        .as_deref(),
        None
    );
    assert_eq!(
        update_notes::format_update_notes(
            "0.31.0",
            "0.34.0",
            Some("旧清单中的目标版本"),
            &serde_json::Value::Null,
        )
        .as_deref(),
        Some("旧清单中的目标版本")
    );
}

#[test]
fn update_preferences_migrate_dates_and_merge_independent_changes() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let path = dir.path().join("update_check_settings.json");
    let defaults = UpdateCheckPreferences::default();
    assert!(defaults.auto_check_on_startup);
    assert_eq!(store.load().unwrap(), defaults);
    fs::write(&path, r#""2026-12-15""#).unwrap();
    assert_eq!(store.load().unwrap(), defaults);
    assert!(store.complete_check(Some(false), 100));
    let migrated = store.load().unwrap();
    assert!(migrated.auto_check_on_startup);
    assert_eq!(migrated.last_checked_at_ms, Some(100));
    store
        .update(|prefs| prefs.auto_check_on_startup = false)
        .unwrap();
    store
        .update(|prefs| prefs.dismissed_version = Some("2.0.0".into()))
        .unwrap();
    assert!(!store.complete_check(Some(false), 101));
    assert_eq!(store.load().unwrap().last_checked_at_ms, Some(100));
    assert!(store.complete_check(Some(true), 123));
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::json!({
            "autoCheckOnStartup": false, "dismissedVersion": "2.0.0", "lastCheckedAtMs": 123,
        })
    );
    store
        .update(|prefs| prefs.dismissed_version = None)
        .unwrap();
    let reloaded = UpdatePreferencesStore::new(dir.path()).load().unwrap();
    assert_eq!(reloaded.dismissed_version, None);
    assert_eq!(reloaded.last_checked_at_ms, Some(123));
    assert!(!reloaded.auto_check_on_startup);
}

#[test]
fn github_fallback_preserves_a_successful_check_and_never_grants_install_access() {
    use SignedFeed::*;
    let current = semver::Version::new(1, 0, 0);
    for feed in [Disabled, Current, Failed("超时".into())] {
        let release = github_release::Release {
            version: semver::Version::new(2, 0, 0),
            body: Some("- 支持更新".into()),
            release_url: github_release::canonical_url(&semver::Version::new(2, 0, 0)),
        };
        let update = github_fallback(&current, feed, Ok(Update(release))).unwrap();
        let json = serde_json::to_value(update).unwrap();
        assert_eq!(json["status"], "update");
        assert_eq!(json["source"], "github");
        assert_eq!(json["canInstall"], false);
        assert!(json["rid"].is_null());
        assert_eq!(json["rawJson"], serde_json::json!({}));
        assert_eq!(json["currentVersion"], "1.0.0");
        assert_eq!(json["body"], "- 支持更新");
    }
    let current_result = github_fallback(&current, Current, Err("超时".into())).unwrap();
    assert_eq!(
        serde_json::to_value(current_result).unwrap(),
        serde_json::json!({"status":"upToDate"})
    );
    assert!(matches!(
        github_fallback(&current, Failed("签名源错误".into()), Ok(UpToDate)),
        Ok(UpToDate)
    ));
    for feed in [Disabled, Current, Failed("超时".into())] {
        let result = github_fallback(&current, feed, Ok(Cancelled)).unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::json!({"status":"cancelled"})
        );
    }
    let error = github_fallback(
        &current,
        Failed("签名源错误".into()),
        Err("HTTP 500".into()),
    )
    .unwrap_err();
    for message in ["签名源错误", "HTTP 500", "只读镜像"] {
        assert!(error.contains(message));
    }
    assert!(github_fallback(&current, Disabled, Err("超时".into())).is_err());
}

#[tokio::test]
async fn signed_updates_only_supplement_missing_notes_for_the_exact_target_version() {
    use std::future::ready;
    let current = semver::Version::new(1, 0, 0);
    let target = semver::Version::new(2, 0, 0);
    let placeholder = "详细变更请见 GitHub Release 页面。";
    let details = |major| github_release::Release {
        version: semver::Version::new(major, 0, 0),
        release_url: format!(
            "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/tag/V{major}.0.0"
        ),
        body: Some("- 来自发布页的更新说明".into()),
    };
    let history = serde_json::json!({ "1.5.0": "中间版本" });
    let release = signed_release_details(
        &current,
        &target,
        Some(placeholder),
        &history,
        ready(Ok(Some(details(2)))),
    )
    .await;
    assert_eq!(
        release.body.as_deref(),
        Some("v2.0.0\n\n- 来自发布页的更新说明\n\nv1.5.0\n\n中间版本")
    );
    assert!(release.release_url.ends_with("/V2.0.0"));
    let release = signed_release_details(&current, &target, Some("- 有效内容"), &history, async {
        panic!("unexpected GitHub request")
    })
    .await;
    assert!(release.body.unwrap().contains("- 有效内容"));
    for response in [Ok(Some(details(3))), Err("超时".into()), Ok(None)] {
        let release = signed_release_details(
            &current,
            &target,
            None,
            &serde_json::Value::Null,
            ready(response),
        )
        .await;
        let metadata =
            ApplicationUpdateMetadata::new(&current, release, serde_json::json!({}), Some(42));
        assert_eq!(metadata.version, "2.0.0");
        assert_eq!(metadata.release_url, github_release::canonical_url(&target));
        assert_eq!(metadata.body, None);
        assert_eq!(metadata.source, "updater");
        assert!(metadata.can_install);
        assert_eq!(metadata.rid, Some(42));
    }
}

#[test]
fn damaged_update_settings_keep_valid_fields_and_only_explicit_changes_repair_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let path = dir.path().join("update_check_settings.json");
    for (contents, enabled, dismissed, last) in [
        (
            r#"{"autoCheckOnStartup":false,"dismissedVersion":"2.0.0","lastCheckedAtMs":"bad"}"#,
            false,
            Some("2.0.0"),
            None,
        ),
        (
            r#"{"autoCheckOnStartup":true,"dismissedVersion":42,"lastCheckedAtMs":456}"#,
            true,
            None,
            Some(456),
        ),
        (
            r#"{"autoCheckOnStartup":"true","dismissedVersion":"1.3.0","lastCheckedAtMs":789}"#,
            false,
            Some("1.3.0"),
            Some(789),
        ),
        (
            r#"{"dismissedVersion":"1.3.0","lastCheckedAtMs":false}"#,
            false,
            Some("1.3.0"),
            None,
        ),
        (
            r#"{"dismissedVersion":"1.3.0"}"#,
            false,
            Some("1.3.0"),
            None,
        ),
        ("{}", false, None, None),
        ("{broken", false, None, None),
        ("null", false, None, None),
        ("[]", false, None, None),
        ("true", false, None, None),
        (r#""2026-02-30""#, false, None, None),
        (r#""invalid""#, false, None, None),
    ] {
        fs::write(&path, contents).unwrap();
        let prefs = store.load().unwrap();
        assert_eq!(prefs.auto_check_on_startup, enabled, "{contents}");
        assert_eq!(prefs.dismissed_version.as_deref(), dismissed);
        assert_eq!(prefs.last_checked_at_ms, last);
        assert!(store.complete_check(Some(true), 999));
        assert_eq!(fs::read(&path).unwrap(), contents.as_bytes());
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn explicit_repairs_preserve_every_damaged_original_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let path = dir.path().join("update_check_settings.json");
    let backups = || {
        fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("update_check_settings.corrupt-")
            })
            .collect::<Vec<_>>()
    };
    let first = b"\xff\x00{not json\r\n";
    fs::write(&path, first).unwrap();
    store
        .update(|prefs| prefs.auto_check_on_startup = true)
        .unwrap();
    assert!(store.load().unwrap().auto_check_on_startup);
    assert_eq!(backups().len(), 1);
    let original = backups().pop().unwrap();
    assert_eq!(fs::read(&original).unwrap(), first);

    let second = br#"{"autoCheckOnStartup":false, "lastCheckedAtMs":"bad"}"#;
    fs::write(&path, second).unwrap();
    store
        .update(|prefs| prefs.dismissed_version = Some("3.0.0".into()))
        .unwrap();
    assert_eq!(backups().len(), 2);
    assert_eq!(fs::read(&original).unwrap(), first);
    let other = backups()
        .into_iter()
        .find(|file| file != &original)
        .unwrap();
    assert_eq!(fs::read(other).unwrap(), second);
    assert!(store.complete_check(Some(true), 999));
    let saved = store.load().unwrap();
    assert!(!saved.auto_check_on_startup);
    assert_eq!(saved.dismissed_version.as_deref(), Some("3.0.0"));
    assert_eq!(saved.last_checked_at_ms, Some(999));
    assert_eq!(backups().len(), 2);
}

#[test]
fn backup_name_collision_never_truncates_and_backup_failure_aborts_repair() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("update_check_settings.json");
    let store = UpdatePreferencesStore::new(dir.path());
    for bytes in [b"one", b"two"] {
        persistence::backup_damaged_preferences(&path, bytes, 123).unwrap();
    }
    for (suffix, expected) in [("", b"one"), ("-1", b"two")] {
        let name = format!("update_check_settings.corrupt-123{suffix}.json");
        assert_eq!(fs::read(dir.path().join(name)).unwrap(), expected);
    }
    fs::write(&path, b"{bad json").unwrap();
    let error = store
        .update_with_backup(
            |prefs| prefs.auto_check_on_startup = true,
            |_, bytes| {
                assert_eq!(bytes, b"{bad json");
                Err(std::io::Error::other("disk full"))
            },
        )
        .unwrap_err();
    assert!(error.contains("备份") && error.contains("disk full"));
    assert_eq!(fs::read(path).unwrap(), b"{bad json");
}

#[tokio::test]
async fn automatic_checks_recheck_permission_on_disk_before_any_network_work() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let path = dir.path().join("update_check_settings.json");
    let current = semver::Version::new(1, 0, 0);
    assert!(store.load().unwrap().auto_check_on_startup);
    for data in [
        r#"{"autoCheckOnStartup":false}"#,
        r#"{"autoCheckOnStartup":false,"dismissedVersion":1}"#,
        r#"{"dismissedVersion":"1.3.0"}"#,
        "{broken",
        r#"{"autoCheckOnStartup":0}"#,
    ] {
        fs::write(&path, data).unwrap();
        let result = check_update_with(
            &store,
            Some(false),
            &current,
            |_| async { panic!("network check started with automatic checks disabled") },
            |_| panic!("unexpected update resource"),
        )
        .await
        .unwrap();
        assert!(matches!(result, Cancelled));
        assert_eq!(fs::read(&path).unwrap(), data.as_bytes());
    }
    for manual in [Some(true), None] {
        let mut checked = false;
        let before = fs::read(&path).unwrap();
        check_update_with(
            &store,
            manual,
            &current,
            |_| {
                checked = true;
                std::future::ready(Ok(UpToDate))
            },
            |_| unreachable!(),
        )
        .await
        .unwrap();
        assert!(checked);
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    store
        .update(|prefs| prefs.auto_check_on_startup = true)
        .unwrap();
    let result = check_update_with(
        &store,
        Some(false),
        &current,
        |_| async {
            fs::write(&path, "{damaged during request").unwrap();
            Ok(UpToDate)
        },
        |_| unreachable!(),
    )
    .await
    .unwrap();
    assert!(matches!(result, Cancelled));
    assert_eq!(fs::read(&path).unwrap(), b"{damaged during request");
}

#[tokio::test]
async fn pending_restart_suppresses_both_sources_for_manual_and_background_checks() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let process = semver::Version::new(1, 0, 0);
    let installed = semver::Version::new(2, 10, 0);
    assert_eq!(store.mark_installed("2.10.0").unwrap(), "2.10.0");
    assert_eq!(store.mark_installed("2.9.0").unwrap(), "2.10.0");
    assert_eq!(store.effective_current(&process), installed);
    assert_eq!(
        store.effective_current(&semver::Version::new(3, 0, 0)),
        semver::Version::new(3, 0, 0)
    );
    for manual in [true, false] {
        for rid in [None, Some(41)] {
            for (tag, expected) in [("2.9.0", false), ("2.10.0+rev.3", false), ("2.11.0", true)] {
                let version = semver::Version::parse(tag).unwrap();
                let mut closed = None;
                let result = check_update_with(
                    &store,
                    Some(manual),
                    &process,
                    |versions| async move {
                        assert_eq!(versions.baseline.to_string(), "2.10.0");
                        let release = github_release::Release {
                            release_url: github_release::canonical_url(&version),
                            version,
                            body: None,
                        };
                        Ok(Update(ApplicationUpdateMetadata::new(
                            &versions.process,
                            release,
                            serde_json::json!({}),
                            rid,
                        )))
                    },
                    |id| closed = Some(id),
                )
                .await
                .unwrap();
                match result {
                    Update(update) if expected => assert_eq!(update.current_version, "1.0.0"),
                    UpToDate if !expected => {}
                    other => panic!("unexpected result for {tag}: {other:?}"),
                }
                assert_eq!(closed, if expected { None } else { rid });
            }
        }
    }
    assert_eq!(
        UpdatePreferencesStore::new(dir.path()).effective_current(&process),
        process
    );
}

#[tokio::test]
async fn a_concurrent_install_retires_a_late_signed_check_and_its_resource() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let mut closed = None;
    let result = check_update_with(
        &store,
        Some(false),
        &semver::Version::new(1, 0, 0),
        |versions| {
            store.mark_installed("2.0.0").unwrap();
            let version = semver::Version::new(2, 0, 0);
            let release = github_release::Release {
                release_url: github_release::canonical_url(&version),
                version,
                body: None,
            };
            std::future::ready(Ok(Update(ApplicationUpdateMetadata::new(
                &versions.process,
                release,
                serde_json::json!({}),
                Some(42),
            ))))
        },
        |rid| closed = Some(rid),
    )
    .await
    .unwrap();
    assert!(matches!(result, UpToDate));
    assert_eq!(closed, Some(42));
}

#[tokio::test]
async fn cancelled_checks_preserve_the_timestamp_until_a_real_manual_check_completes() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let process = semver::Version::new(0, 38, 0);
    assert!(store.complete_check(Some(false), 123));

    let cancelled =
        check_update_with(
            &store,
            Some(false),
            &process,
            |versions| async move {
                github_fallback(&versions.process, SignedFeed::Current, Ok(Cancelled))
            },
            |_| unreachable!(),
        )
        .await
        .unwrap();
    assert!(matches!(cancelled, Cancelled));
    assert_eq!(store.load().unwrap().last_checked_at_ms, Some(123));

    let mut closed = None;
    let cancelled = check_update_with(
        &store,
        Some(false),
        &process,
        |versions| {
            store
                .update(|prefs| prefs.auto_check_on_startup = false)
                .unwrap();
            let version = semver::Version::new(0, 38, 2);
            let release = github_release::Release {
                release_url: github_release::canonical_url(&version),
                version,
                body: None,
            };
            std::future::ready(Ok(Update(ApplicationUpdateMetadata::new(
                &versions.process,
                release,
                serde_json::json!({}),
                Some(71),
            ))))
        },
        |rid| closed = Some(rid),
    )
    .await
    .unwrap();
    assert!(matches!(cancelled, Cancelled));
    assert_eq!(closed, Some(71));
    assert_eq!(store.load().unwrap().last_checked_at_ms, Some(123));

    let manual = check_update_with(
        &store,
        Some(true),
        &process,
        |_| async { Ok(UpToDate) },
        |_| unreachable!(),
    )
    .await
    .unwrap();
    assert!(matches!(manual, UpToDate));
    let saved = store.load().unwrap();
    assert!(saved.last_checked_at_ms.unwrap() > 123);
    assert!(!saved.auto_check_on_startup);
}

#[tokio::test]
async fn a_failed_check_does_not_write_a_timestamp_and_an_opt_out_wins_over_a_late_error() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let process = semver::Version::new(0, 38, 0);
    for opt_out in [false, true] {
        let result = check_update_with(
            &store,
            Some(false),
            &process,
            |_| async {
                if opt_out {
                    store
                        .update(|prefs| prefs.auto_check_on_startup = false)
                        .unwrap();
                }
                Err("网络超时".into())
            },
            |_| unreachable!(),
        )
        .await;
        if opt_out {
            assert!(matches!(result, Ok(Cancelled)));
        } else {
            assert_eq!(result.unwrap_err(), "网络超时");
        }
        assert_eq!(store.load().unwrap().last_checked_at_ms, None);
    }
}

#[tokio::test]
async fn pending_version_is_only_a_comparison_baseline_for_metadata_and_release_history() {
    let dir = tempfile::tempdir().unwrap();
    let store = UpdatePreferencesStore::new(dir.path());
    let process = semver::Version::new(0, 38, 0);
    store.mark_installed("0.38.1").unwrap();
    assert!(store
        .is_version_superseded("0.38.1+build", &process)
        .unwrap());
    assert!(store
        .is_version_superseded("0.38.3-beta.1", &process)
        .unwrap());
    assert!(!store.is_version_superseded("0.38.2", &process).unwrap());
    assert!(store.is_version_superseded("bad", &process).is_err());
    for patch in [1, 2] {
        let result = check_update_with(
            &store,
            Some(false),
            &process,
            |versions| async move {
                assert_eq!(versions.baseline, semver::Version::new(0, 38, 1));
                let release = signed_release_details(
                    &versions.process,
                    &semver::Version::new(0, 38, patch),
                    Some("- 最新修复"),
                    &serde_json::json!({"0.38.1": "- 待重启版本修复"}),
                    async { panic!("unexpected notes request") },
                )
                .await;
                Ok(Update(ApplicationUpdateMetadata::new(
                    &versions.process,
                    release,
                    serde_json::json!({}),
                    Some(13),
                )))
            },
            |rid| assert_eq!(rid, 13),
        )
        .await
        .unwrap();
        match result {
            UpToDate if patch == 1 => {}
            Update(update) if patch == 2 => {
                assert_eq!(update.current_version, "0.38.0");
                assert_eq!(update.version, "0.38.2");
                assert!(update.body.unwrap().contains("待重启版本修复"));
            }
            other => panic!("unexpected check result: {other:?}"),
        }
        assert!(store.load().unwrap().last_checked_at_ms.is_some());
    }
}

#[test]
fn explicit_choice_and_legacy_settings_survive_automatic_detection() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("server_settings.json");
    assert!(!explicit_server(&path));
    save_server_choice(&path, Server::Cn, false).unwrap();
    assert!(!explicit_server(&path));
    assert_eq!(
        load_server_setting_from_root(root.path(), Server::Jp).unwrap(),
        Server::Cn
    );
    save_server_choice(&path, Server::Tw, true).unwrap();
    assert!(explicit_server(&path));
    for server in ["JP", "CN", "TW"] {
        std::fs::write(&path, format!(r#"{{"server":"{server}"}}"#)).unwrap();
        assert!(explicit_server(&path));
    }
}
