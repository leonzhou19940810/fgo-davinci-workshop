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
