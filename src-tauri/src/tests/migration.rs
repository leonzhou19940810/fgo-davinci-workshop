// Migration: kept in the parent test module to preserve test names and access.

// --- app data identifier migration --------------------------------

#[test]
fn migrate_legacy_app_data_copies_old_identifier_when_current_is_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let legacy = tmp.path().join("com.mash.app");
    let current = tmp.path().join("com.xiaotongx.mash");
    fs::create_dir_all(legacy.join("runtime/mash-cv/code/code-v1")).unwrap();
    fs::write(legacy.join("projects.json"), b"[]").unwrap();
    fs::write(
        legacy.join("runtime/mash-cv/code/code-v1/code-version.json"),
        br#"{"version":"code-v1","platform":"darwin-aarch64"}"#,
    )
    .unwrap();

    let migrated = migrate_legacy_app_data_dir(&current, &[legacy.clone()]).unwrap();

    assert_eq!(migrated.as_deref(), Some(legacy.as_path()));
    assert!(current.join("projects.json").is_file());
    assert!(current
        .join("runtime/mash-cv/code/code-v1/code-version.json")
        .is_file());
    assert!(current.join("identifier-migration.json").is_file());
}

#[test]
fn migrate_legacy_app_data_skips_when_current_has_data() {
    let tmp = tempfile::tempdir().unwrap();
    let legacy = tmp.path().join("com.mash.app");
    let current = tmp.path().join("com.xiaotongx.mash");
    fs::create_dir_all(&legacy).unwrap();
    fs::create_dir_all(&current).unwrap();
    fs::write(legacy.join("projects.json"), b"[]").unwrap();
    fs::write(current.join("projects.json"), br#"[{"id":"new"}]"#).unwrap();

    let migrated = migrate_legacy_app_data_dir(&current, &[legacy]).unwrap();

    assert_eq!(migrated, None);
    assert_eq!(
        fs::read_to_string(current.join("projects.json")).unwrap(),
        r#"[{"id":"new"}]"#
    );
    assert!(!current.join("identifier-migration.json").exists());
}

#[test]
fn migrate_legacy_app_data_allows_empty_current_scaffolding() {
    let tmp = tempfile::tempdir().unwrap();
    let legacy = tmp.path().join("com.mash.app");
    let current = tmp.path().join("com.xiaotongx.mash");
    fs::create_dir_all(&current).unwrap();
    fs::create_dir_all(current.join("assets")).unwrap();
    let _startup_lock =
        crate::storage::open_lock_file(&current.join(crate::profiles::STARTUP_LOCK_FILE)).unwrap();
    let _instance_lock = crate::storage::open_lock_file(
        &current
            .join(crate::profiles::instance::APPLICATION_INSTANCE_DIR)
            .join("instance.lock"),
    )
    .unwrap();
    fs::create_dir_all(legacy.join("runtime")).unwrap();
    fs::write(legacy.join("projects.json"), b"[]").unwrap();

    let migrated = migrate_legacy_app_data_dir(&current, &[legacy.clone()]).unwrap();

    assert_eq!(migrated.as_deref(), Some(legacy.as_path()));
    assert!(current.join("assets").is_dir());
    assert!(current.join("projects.json").is_file());
}

#[cfg(unix)]
#[test]
fn migrate_legacy_app_data_preserves_symlinks() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let legacy = tmp.path().join("com.mash.app");
    let current = tmp.path().join("com.xiaotongx.mash");
    fs::create_dir_all(legacy.join("runtime/mash-cv/runtime/runtime-v1/lib")).unwrap();
    fs::write(
        legacy.join("runtime/mash-cv/runtime/runtime-v1/lib/real.dylib"),
        b"lib",
    )
    .unwrap();
    symlink(
        "real.dylib",
        legacy.join("runtime/mash-cv/runtime/runtime-v1/lib/link.dylib"),
    )
    .unwrap();

    migrate_legacy_app_data_dir(&current, &[legacy]).unwrap();

    let migrated_link = current.join("runtime/mash-cv/runtime/runtime-v1/lib/link.dylib");
    assert!(fs::symlink_metadata(&migrated_link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_link(migrated_link).unwrap(),
        PathBuf::from("real.dylib")
    );
}

#[test]
fn legacy_candidates_migrate_from_xiaotongx_mash_to_davinci_identifier() {
    let tmp = tempfile::tempdir().unwrap();
    let legacy_mash = tmp.path().join("com.xiaotongx.mash");
    let davinci = tmp.path().join("com.leonzhou.davinci");
    fs::create_dir_all(&legacy_mash).unwrap();
    fs::write(legacy_mash.join("projects.json"), br#"[{"id":"p1"}]"#).unwrap();

    let candidates = crate::paths::legacy_app_data_candidates(&davinci);
    assert_eq!(candidates.first(), Some(&legacy_mash));
    let migrated = migrate_legacy_app_data_dir(&davinci, &candidates).unwrap();
    assert_eq!(migrated.as_deref(), Some(legacy_mash.as_path()));
    assert_eq!(
        fs::read_to_string(davinci.join("projects.json")).unwrap(),
        r#"[{"id":"p1"}]"#
    );
    // Original Mash data directory stays untouched.
    assert!(legacy_mash.join("projects.json").is_file());
}

#[test]
fn qa_identifiers_never_import_production_mash_data() {
    let tmp = tempfile::tempdir().unwrap();
    let prod_mash = tmp.path().join("com.xiaotongx.mash");
    fs::create_dir_all(prod_mash.join("packet-capture")).unwrap();
    fs::write(prod_mash.join("projects.json"), br#"[{"id":"prod"}]"#).unwrap();
    fs::write(
        prod_mash.join("packet-capture/api-keys.json"),
        br#"{"secret":"do-not-leak"}"#,
    )
    .unwrap();

    for qa_id in [
        "com.xiaotongx.mash.chaldea-qa",
        "com.leonzhou.davinci.qa",
        "com.example.isolated",
    ] {
        let qa_dir = tmp.path().join(qa_id);
        assert!(
            crate::paths::legacy_app_data_candidates(&qa_dir).is_empty(),
            "{qa_id} must stay isolated from production data directories"
        );
        let status = crate::paths::migrate_legacy_app_data(&qa_dir).unwrap();
        assert!(!status.migrated);
        assert!(!qa_dir.join("projects.json").exists());
        assert!(!qa_dir.join("packet-capture/api-keys.json").exists());
    }
}

#[test]
fn interrupted_migration_recovers_after_partial_commit_and_stale_staging() {
    let tmp = tempfile::tempdir().unwrap();
    let legacy = tmp.path().join("com.xiaotongx.mash");
    let current = tmp.path().join("com.leonzhou.davinci");
    fs::create_dir_all(legacy.join("nested")).unwrap();
    fs::write(legacy.join("projects.json"), br#"[{"id":"full"}]"#).unwrap();
    fs::write(legacy.join("nested/state.json"), br#"{"ok":true}"#).unwrap();

    // Simulate a crash mid-commit: target already has a truncated/partial file,
    // a stale staging directory, and the in-progress marker.
    fs::create_dir_all(current.join(".identifier-migration-staging")).unwrap();
    fs::write(
        current.join(".identifier-migration-staging/junk.tmp"),
        b"stale",
    )
    .unwrap();
    fs::write(current.join("projects.json"), b"partial").unwrap();
    fs::write(
        current.join(".identifier-migration-in-progress.json"),
        serde_json::json!({
            "from": legacy.to_string_lossy(),
            "to": current.to_string_lossy(),
        })
        .to_string(),
    )
    .unwrap();

    let migrated = migrate_legacy_app_data_dir(&current, &[legacy.clone()]).unwrap();
    assert_eq!(migrated.as_deref(), Some(legacy.as_path()));
    assert_eq!(
        fs::read_to_string(current.join("projects.json")).unwrap(),
        r#"[{"id":"full"}]"#
    );
    assert_eq!(
        fs::read_to_string(current.join("nested/state.json")).unwrap(),
        r#"{"ok":true}"#
    );
    assert!(current.join("identifier-migration.json").is_file());
    assert!(!current.join(".identifier-migration-in-progress.json").exists());
    assert!(!current.join(".identifier-migration-staging").exists());
}

#[test]
fn interrupted_migration_refuses_to_switch_to_different_legacy_source_when_original_disappears() {
    let tmp = tempfile::tempdir().unwrap();
    let original_legacy = tmp.path().join("com.xiaotongx.mash");
    let older_legacy = tmp.path().join("com.mash.app");
    let current = tmp.path().join("com.leonzhou.davinci");

    fs::create_dir_all(&older_legacy).unwrap();
    fs::write(older_legacy.join("projects.json"), br#"[{"id":"older-account"}]"#).unwrap();

    // Simulate a partial commit from com.xiaotongx.mash followed by com.xiaotongx.mash
    // being moved/unmounted before restart. Migration MUST fail closed rather than mixing
    // older_legacy (com.mash.app) files into current.
    fs::create_dir_all(&current).unwrap();
    fs::write(current.join("profiles.json"), br#"{"from":"xiaotongx"}"#).unwrap();
    fs::write(
        current.join(".identifier-migration-in-progress.json"),
        serde_json::json!({
            "from": original_legacy.to_string_lossy(),
            "to": current.to_string_lossy(),
        })
        .to_string(),
    )
    .unwrap();

    let candidates = crate::paths::legacy_app_data_candidates(&current);
    let err = migrate_legacy_app_data_dir(&current, &candidates)
        .err()
        .expect("must refuse to switch to an older legacy directory");
    assert!(err.contains("原目录不可用"), "unexpected error: {err}");
    assert!(!current.join("projects.json").exists());
    assert!(!current.join("identifier-migration.json").exists());
    assert!(current.join(".identifier-migration-in-progress.json").is_file());
}
