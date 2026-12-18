// Runtime installation: kept in the parent test module to preserve test names and access.

#[test]
fn runtime_manifest_selects_platform_artifact() {
    let manifest = build_runtime_manifest("2026.05.08-runtime1", "darwin-aarch64", "runtime-sha");
    let artifact = manifest.platforms.get("darwin-aarch64").unwrap();
    assert_eq!(artifact.runtime_version, "2026.05.08-runtime1");
    assert_eq!(artifact.runtime_url, "https://cdn.example.com/runtime.zip");
    assert_eq!(artifact.runtime_sha256, "runtime-sha");
    assert!(manifest.platforms.get("darwin-x86_64").is_none());
}

#[test]
fn runtime_platform_key_normalizes_macos_to_darwin() {
    assert_eq!(
        runtime_platform_key_from("macos", "aarch64"),
        "darwin-aarch64"
    );
    assert_eq!(
        runtime_platform_key_from("macos", "x86_64"),
        "darwin-x86_64"
    );
    assert_eq!(runtime_platform_key_from("linux", "x86_64"), "linux-x86_64");
    assert_eq!(
        runtime_platform_key_from("windows", "x86_64"),
        "windows-x86_64"
    );
    assert_eq!(
        runtime_platform_key_from("windows", "aarch64"),
        "windows-aarch64"
    );
}

#[test]
fn windows_runtime_manifest_and_installer_are_configured() {
    let manifest = parse_runtime_manifest(RUNTIME_MANIFEST_JSON).unwrap();
    let artifact = manifest.platforms.get("windows-x86_64").unwrap();
    assert!(artifact
        .runtime_url
        .starts_with("https://mash.xiaotongx.com/"));
    assert_eq!(artifact.runtime_sha256.len(), 64);
    assert!(artifact
        .runtime_sha256
        .chars()
        .all(|c| c.is_ascii_hexdigit()));
    assert_ne!(artifact.runtime_sha256, "0".repeat(64));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("tauri.windows.conf.json")).unwrap())
            .unwrap();
    assert_eq!(config["bundle"]["targets"], serde_json::json!(["nsis"]));
    assert_eq!(
        config["bundle"]["windows"]["nsis"]["installMode"],
        "currentUser"
    );
    let expected_endpoint =
        "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/download/app-latest/latest.json";
    assert_eq!(
        config["plugins"]["updater"]["endpoints"],
        serde_json::json!([expected_endpoint])
    );
    assert!(config["plugins"]["updater"]["pubkey"]
        .as_str()
        .is_some_and(|key| !key.is_empty()));
    for name in ["adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll"] {
        let contents = fs::read(root.join("resources/adb").join(name)).unwrap();
        assert!(
            contents.starts_with(b"MZ"),
            "invalid Windows binary: {name}"
        );
    }
}

#[test]
fn fork_build_never_points_updater_at_official_release_feed() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let expected_endpoint =
        "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/download/app-latest/latest.json";
    let mut pubkeys = Vec::new();
    for file in ["tauri.conf.json", "tauri.windows.conf.json"] {
        let config: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(file)).unwrap()).unwrap();
        let updater = config["plugins"].get("updater");
        assert!(
            crate::platform::updater_endpoints_enabled_from_json(updater),
            "{file} must enable independent signed HTTPS fork updater endpoints"
        );
        assert_eq!(
            config["plugins"]["updater"]["endpoints"],
            serde_json::json!([expected_endpoint]),
            "{file} updater endpoint must point to fgo-davinci-workshop app-latest"
        );
        let pubkey = config["plugins"]["updater"]["pubkey"]
            .as_str()
            .expect("updater pubkey must be set");
        assert!(!pubkey.is_empty());
        pubkeys.push(pubkey.to_string());
    }
    assert_eq!(
        pubkeys[0], pubkeys[1],
        "macOS and Windows configs must share the same DaVinci updater pubkey"
    );
    // Reject upstream official Mash endpoints (any case), upstream pubkeys (even re-encoded with
    // altered comment text), missing/invalid pubkeys, and non-HTTPS feeds.
    assert!(!crate::platform::updater_endpoints_enabled_from_json(Some(
        &serde_json::json!({
            "pubkey": pubkeys[0],
            "endpoints": ["https://MASH.XIAOTONGX.COM/mash/releases/stable/latest.json"]
        })
    )));
    assert!(!crate::platform::updater_endpoints_enabled_from_json(Some(
        &serde_json::json!({
            "pubkey": pubkeys[0],
            "endpoints": ["https://GitHub.com/ZAIZHETINGDUN/mash-app/releases/latest/download/latest.json"]
        })
    )));
    assert!(!crate::platform::updater_endpoints_enabled_from_json(Some(
        &serde_json::json!({
            "pubkey": pubkeys[0],
            "endpoints": ["http://example.invalid/insecure/latest.json"]
        })
    )));
    assert!(!crate::platform::updater_endpoints_enabled_from_json(Some(
        &serde_json::json!({
            "endpoints": [expected_endpoint]
        })
    )));
    // Same upstream Ed25519 key payload wrapped with a different comment line must still be rejected.
    let rewrapped_upstream = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        "untrusted comment: forged comment\nRWRENWlyNoGH71i5i9NpHABs+3yapdeNuTHKRK2O877hC9IcI6UE70gF\n",
    );
    assert!(!crate::platform::updater_endpoints_enabled_from_json(Some(
        &serde_json::json!({
            "pubkey": rewrapped_upstream,
            "endpoints": [expected_endpoint]
        })
    )));
    assert!(crate::platform::updater_endpoints_enabled_from_json(Some(
        &serde_json::json!({
            "pubkey": pubkeys[0],
            "endpoints": ["https://example.invalid/fork/releases/latest.json"]
        })
    )));
}

#[test]
fn runtime_manifest_never_contains_placeholder_urls_or_zero_hashes() {
    let manifest = parse_runtime_manifest(RUNTIME_MANIFEST_JSON).unwrap();
    assert!(
        !manifest.platforms.is_empty(),
        "runtime-manifest.json must declare at least one platform"
    );
    for (platform, artifact) in &manifest.platforms {
        assert!(
            !artifact.runtime_url.contains("example.com")
                && !artifact.runtime_url.contains("example.invalid")
                && artifact.runtime_url.starts_with("https://"),
            "runtime-manifest.json platform {platform} has invalid URL: {}",
            artifact.runtime_url
        );
        assert_eq!(
            artifact.runtime_sha256.len(),
            64,
            "runtime-manifest.json platform {platform} must have 64-char sha256"
        );
        assert!(
            artifact
                .runtime_sha256
                .chars()
                .all(|c| c.is_ascii_hexdigit()),
            "runtime-manifest.json platform {platform} sha256 must be hex"
        );
        assert_ne!(
            artifact.runtime_sha256,
            "0".repeat(64),
            "runtime-manifest.json platform {platform} must not contain zero placeholder sha256"
        );
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
#[ignore = "requires locally built native CV ZIPs; run explicitly in CV CI"]
fn locally_built_platform_bundles_install_and_report_ready() {
    let mut manifest = parse_runtime_manifest(RUNTIME_MANIFEST_JSON).unwrap();
    let dist = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sidecar/cv-runtime/dist");
    let platform = runtime_platform_key();
    let runtime = dist.join(format!(
        "mash-cv-runtime-{}-v{}.zip",
        platform, manifest.platforms[&platform].runtime_version
    ));
    assert!(runtime.is_file(), "missing runtime: {}", runtime.display());
    // Native runtime builds embed host-specific paths/timestamps. Validate a
    // fresh local build against its own artifact hashes, as release tooling
    // does, rather than requiring byte identity with the published build.
    let artifact = manifest.platforms.get_mut(&platform).unwrap();
    artifact.runtime_sha256 = sha256_file(&runtime).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("中文 runtime");
    import_runtime_bundle_from_zip_path(&runtime, &manifest, &root, &platform).unwrap();
    let resources = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/mash-cv-code");
    assert!(resources.join("mash_cv/__init__.py").is_file());
    let status = runtime_status_from_manifest(&manifest, &root, &platform);
    assert!(status.installed);
    assert!(status.executable_path.ends_with(runtime_exe_name()));
    assert!(runtime_models_path(&root, &manifest.platforms[&platform].runtime_version).is_dir());
}

#[test]
fn runtime_status_reports_missing_matching_and_stale_versions() {
    let tmp = tempfile::tempdir().unwrap();
    let platform = "darwin-aarch64";
    let manifest = build_runtime_manifest("runtime-v2", platform, "abc");

    let missing = runtime_status_from_manifest(&manifest, tmp.path(), platform);
    assert!(!missing.installed);
    assert!(!missing.runtime_installed);
    assert_eq!(missing.installed_runtime_version, None);

    fs::create_dir_all(runtime_version_path(tmp.path()).parent().unwrap()).unwrap();
    fs::write(
        runtime_version_path(tmp.path()),
        r#"{"version":"runtime-v1","platform":"darwin-aarch64"}"#,
    )
    .unwrap();
    let stale = runtime_status_from_manifest(&manifest, tmp.path(), platform);
    assert!(!stale.installed);
    assert_eq!(
        stale.installed_runtime_version.as_deref(),
        Some("runtime-v1")
    );

    let exe = runtime_executable_path(tmp.path(), "runtime-v2");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, b"exe").unwrap();
    fs::write(
        runtime_version_path(tmp.path()),
        r#"{"version":"runtime-v2","platform":"darwin-aarch64"}"#,
    )
    .unwrap();
    let matching = runtime_status_from_manifest(&manifest, tmp.path(), platform);
    assert!(matching.installed);
    assert_eq!(
        matching.installed_runtime_version.as_deref(),
        Some("runtime-v2")
    );
    assert!(matching.executable_path.ends_with(runtime_exe_name()));
}

#[test]
fn runtime_archive_extraction_detaches_preexisting_hard_links() {
    let tmp = tempfile::tempdir().unwrap();
    let bundle = tmp.path().join(runtime_bundle_root());
    fs::create_dir(&bundle).unwrap();
    let user = tmp.path().join("outside");
    fs::write(&user, b"untouched").unwrap();
    let target = bundle.join(runtime_exe_name());
    fs::hard_link(&user, &target).unwrap();
    let name = format!("{}/{}", runtime_bundle_root(), runtime_exe_name());
    let zip = tmp.path().join("runtime.zip");
    fs::write(&zip, build_zip(&[(&name, b"program")])).unwrap();
    extract_runtime_zip(fs::File::open(zip).unwrap(), tmp.path()).unwrap();
    assert_eq!(fs::read(user).unwrap(), b"untouched");
    assert_eq!(fs::read(target).unwrap(), b"program");
}

#[test]
fn external_runtime_requires_app_data_trust_for_status_and_spawn() {
    reject_unverified_runtime(true);
}

#[test]
fn default_runtime_requires_app_data_trust_for_status_and_spawn() {
    reject_unverified_runtime(false);
}

fn reject_unverified_runtime(external: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let default = tmp.path().join("app-data");
    let custom = if external {
        tmp.path().join("custom")
    } else {
        default.clone()
    };
    fs::create_dir_all(&default).unwrap();
    fs::create_dir_all(&custom).unwrap();
    if external {
        fs::write(
            custom.join(".davinci-resource-root.json"),
            r#"{"owner":"com.leonzhou.davinci","version":1}"#,
        )
        .unwrap();
    }
    let platform = "darwin-aarch64";
    let exe = format!("mash-cv-runtime/{}", runtime_exe_name());
    let bytes = build_zip(&[
        (exe.as_str(), b"verified"),
        ("mash-cv-runtime/core.dll", b"library"),
    ]);
    let manifest = build_runtime_manifest("v1", platform, &sha256_bytes(&bytes));
    let zip = tmp.path().join("trusted.zip");
    fs::write(&zip, bytes).unwrap();
    let runtime = runtime_dir_at(&custom);
    let check = |ready: bool| {
        let status = checked_runtime_status(&manifest, &custom, &default, platform);
        assert_eq!(status.needs_verification, !ready);
        assert_eq!((status.installed, status.runtime_installed), (ready, ready));
        assert_eq!(
            checked_runtime_paths(&manifest, &custom, &default, platform).is_ok(),
            ready
        );
        assert_eq!(
            migration_trust(&manifest, &custom, &default, platform).is_ok(),
            ready
        );
    };
    let exe = runtime_executable_path(&runtime, "v1");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, b"forged program").unwrap();
    fs::write(
        runtime_version_path(&runtime),
        r#"{"version":"v1","platform":"darwin-aarch64"}"#,
    )
    .unwrap();
    assert!(runtime_status_from_manifest(&manifest, &runtime, platform).installed);
    check(false);
    let installed =
        import_runtime_bundle_from_zip_path(&zip, &manifest, &runtime, platform).unwrap();
    if external {
        installed.trust.save(&custom).unwrap();
    }
    check(false); // A record in the user-selected folder has no authority.
    installed.trust.save(&default).unwrap();
    check(true);
    let injected = exe.with_file_name("injected.dll");
    fs::write(&injected, b"extra").unwrap();
    check(false);
    fs::remove_file(injected).unwrap();
    fs::write(exe.with_file_name("core.dll"), b"changed").unwrap();
    check(false);
    fs::write(exe.with_file_name("core.dll"), b"library").unwrap();
    check(true);
    fs::write(&exe, b"tampered").unwrap();
    check(false);
    fs::remove_file(&exe).unwrap();
    check(false);
}

#[test]
fn legacy_runtime_migration_authenticates_the_destination_before_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let default = tmp.path().join("default");
    let custom = tmp.path().join("portable");
    let platform = "darwin-aarch64";
    let exe = format!("mash-cv-runtime/{}", runtime_exe_name());
    let bytes = build_zip(&[(exe.as_str(), b"original")]);
    let manifest = build_runtime_manifest("v1", platform, &sha256_bytes(&bytes));
    let zip = tmp.path().join("trusted.zip");
    fs::write(&zip, bytes).unwrap();
    let installed =
        import_runtime_bundle_from_zip_path(&zip, &manifest, &runtime_dir_at(&default), platform)
            .unwrap();
    assert!(migration_trust(&manifest, &default, &default, platform).is_err());
    assert!(!default.join("runtime-trust.json").exists());
    installed.trust.save(&default).unwrap();
    let record = fs::read(default.join("runtime-trust.json")).unwrap();
    let trust = migration_trust(&manifest, &default, &default, platform)
        .unwrap()
        .unwrap();
    fs::create_dir_all(&custom).unwrap();
    fs::rename(default.join("runtime"), custom.join("runtime")).unwrap();
    trust.verify_at(&custom, &manifest, platform).unwrap();
    fs::write(
        runtime_executable_path(&runtime_dir_at(&custom), "v1"),
        b"substituted",
    )
    .unwrap();
    assert!(trust.verify_at(&custom, &manifest, platform).is_err());
    assert_eq!(
        fs::read(default.join("runtime-trust.json")).unwrap(),
        record
    );
}

#[test]
fn runtime_install_and_status_use_independent_platform_versions() {
    let tmp = tempfile::tempdir().unwrap();
    let exe_entry = format!("mash-cv-runtime/{}", runtime_exe_name());
    let bytes = build_zip(&[(exe_entry.as_str(), b"runtime executable")]);
    let zip_path = tmp.path().join("runtime.zip");
    fs::write(&zip_path, &bytes).unwrap();
    let mut manifest = build_runtime_manifest(
        "2026.05.08-runtime1",
        "darwin-aarch64",
        &sha256_bytes(&bytes),
    );
    let windows = build_runtime_manifest("0.1.0", "windows-x86_64", &sha256_bytes(&bytes));
    manifest.platforms.extend(windows.platforms);

    for (platform, version) in [
        ("darwin-aarch64", "2026.05.08-runtime1"),
        ("windows-x86_64", "0.1.0"),
    ] {
        let root = tmp.path().join(platform);
        let result =
            import_runtime_bundle_from_zip_path(&zip_path, &manifest, &root, platform).unwrap();
        assert_eq!(result.installed_version, version);
        assert_eq!(read_runtime_version(&root).unwrap().version, version);
        let status = runtime_status_from_manifest(&manifest, &root, platform);
        assert_eq!(status.required_runtime_version, version);
        assert!(status.runtime_installed);
        assert_eq!(
            PathBuf::from(status.executable_path),
            runtime_executable_path(&root, version)
        );

        let other = if platform == "darwin-aarch64" {
            "windows-x86_64"
        } else {
            "darwin-aarch64"
        };
        let mut updated = manifest.clone();
        updated.platforms.get_mut(other).unwrap().runtime_version = "9.0.0".to_string();
        assert!(runtime_status_from_manifest(&updated, &root, platform).runtime_installed);

        fs::write(
            runtime_version_path(&root),
            serde_json::to_vec(&RuntimeVersionRecord {
                version: version.to_string(),
                platform: other.to_string(),
            })
            .unwrap(),
        )
        .unwrap();
        assert!(!runtime_status_from_manifest(&manifest, &root, platform).runtime_installed);
        assert!(!runtime_status_from_manifest(&manifest, &root, "linux-x86_64").runtime_installed);
    }
}

#[test]
fn import_runtime_bundle_rejects_sha_mismatch() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("runtime.zip");
    fs::write(
        &zip_path,
        build_zip(&[("mash-cv-runtime/mash-cv", b"runtime executable")]),
    )
    .unwrap();
    let manifest = build_runtime_manifest("runtime-v1", "darwin-aarch64", "bad-runtime-sha");

    let err = import_runtime_bundle_from_zip_path(
        &zip_path,
        &manifest,
        &tmp.path().join("runtime"),
        "darwin-aarch64",
    )
    .expect_err("import should fail");
    assert!(err.contains("sha256 不匹配"));
}

#[test]
fn import_runtime_bundle_rejects_missing_executable() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("runtime.zip");
    let bytes = build_zip(&[("mash-cv-runtime/readme.txt", b"no exe")]);
    fs::write(&zip_path, &bytes).unwrap();
    let manifest = build_runtime_manifest("runtime-v1", "darwin-aarch64", &sha256_bytes(&bytes));

    let err = import_runtime_bundle_from_zip_path(
        &zip_path,
        &manifest,
        &tmp.path().join("runtime"),
        "darwin-aarch64",
    )
    .expect_err("import should fail");
    assert!(err.contains("未找到 mash-cv"));
}

#[test]
fn import_runtime_bundle_rejects_path_traversal_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("runtime.zip");
    let bytes = build_zip(&[
        ("mash-cv-runtime/mash-cv", b"runtime executable"),
        ("../evil.txt", b"evil"),
    ]);
    fs::write(&zip_path, &bytes).unwrap();
    let manifest = build_runtime_manifest("runtime-v1", "darwin-aarch64", &sha256_bytes(&bytes));

    let err = import_runtime_bundle_from_zip_path(
        &zip_path,
        &manifest,
        &tmp.path().join("runtime"),
        "darwin-aarch64",
    )
    .expect_err("import should fail");
    assert!(err.contains("非法路径"));
    assert!(!tmp.path().join("evil.txt").exists());
}

#[test]
fn import_runtime_bundle_installs_deep_pyinstaller_paths_and_removes_staging() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("com.xiaotongx.mash/runtime/mash-cv");
    let zip = temp.path().join("runtime.zip");
    let entry = format!(
        "mash-cv-runtime/_internal/{}model.onnx",
        "deep-package/".repeat(20)
    );
    let exe = format!("mash-cv-runtime/{}", runtime_exe_name());
    let bytes = build_zip(&[(&exe, b"exe"), (&entry, b"model")]);
    fs::write(&zip, &bytes).unwrap();
    let manifest = build_runtime_manifest("runtime-v1", "windows-x86_64", &sha256_bytes(&bytes));
    let result =
        import_runtime_bundle_from_zip_path(&zip, &manifest, &root, "windows-x86_64").unwrap();
    let installed = runtime_version_dir(&root, "runtime-v1");
    assert_eq!(PathBuf::from(result.install_dir), installed);
    let deep = installed.join(&entry);
    assert!(deep.as_os_str().len() > 260);
    assert_eq!(fs::read(RuntimeFs::long_path(&deep)).unwrap(), b"model");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
}

#[test]
fn runtime_zip_publish_error_identifies_relative_entry_and_keeps_existing_directory() {
    let temp = tempfile::tempdir().unwrap();
    let destination = temp.path().join("output");
    let entry = "mash-cv-runtime/_internal/package/model.onnx";
    let conflict = destination.join(entry);
    fs::create_dir_all(&conflict).unwrap();
    let zip = temp.path().join("runtime.zip");
    fs::write(&zip, build_zip(&[(entry, b"model")])).unwrap();
    let err = extract_zip_with_root(
        fs::File::open(zip).unwrap(),
        &destination,
        "mash-cv-runtime",
    )
    .unwrap_err();
    assert!(err.contains("替换 runtime 文件失败"), "{err}");
    assert!(err.replace('\\', "/").contains(entry), "{err}");
    assert!(conflict.is_dir());
    assert_eq!(fs::read_dir(conflict.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn import_runtime_bundle_installs_version_record_and_executable() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("runtime.zip");
    let exe_entry = format!("mash-cv-runtime/{}", runtime_exe_name());
    let bytes = build_zip(&[(exe_entry.as_str(), b"runtime executable")]);
    fs::write(&zip_path, &bytes).unwrap();
    let manifest = build_runtime_manifest("runtime-v1", "darwin-aarch64", &sha256_bytes(&bytes));
    let runtime_root = tmp.path().join("runtime");

    let result =
        import_runtime_bundle_from_zip_path(&zip_path, &manifest, &runtime_root, "darwin-aarch64")
            .expect("import should work");

    assert_eq!(result.installed_kind, "runtime");
    assert_eq!(result.installed_version, "runtime-v1");
    let exe = runtime_executable_path(&runtime_root, "runtime-v1");
    assert!(exe.is_file());
    let record = read_runtime_version(&runtime_root).unwrap();
    assert_eq!(record.version, "runtime-v1");
    assert_eq!(record.platform, "darwin-aarch64");
}

#[cfg(unix)]
#[test]
fn import_runtime_bundle_preserves_unix_symlinked_dylibs() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("runtime.zip");
    let exe_entry = format!("mash-cv-runtime/{}", runtime_exe_name());
    let bytes = build_zip_with_options(&[
        (exe_entry.as_str(), b"runtime executable", Some(0o755)),
        (
            "mash-cv-runtime/_internal/cv2/.dylibs/libavif.16.3.0.dylib",
            b"real dylib bytes",
            Some(0o644),
        ),
        (
            "mash-cv-runtime/_internal/libavif.16.3.0.dylib",
            b"cv2/.dylibs/libavif.16.3.0.dylib",
            Some(0o120755),
        ),
    ]);
    fs::write(&zip_path, &bytes).unwrap();
    let manifest = build_runtime_manifest("runtime-v1", "darwin-aarch64", &sha256_bytes(&bytes));
    let runtime_root = tmp.path().join("runtime");

    import_runtime_bundle_from_zip_path(&zip_path, &manifest, &runtime_root, "darwin-aarch64")
        .expect("import should work");

    let link = runtime_version_dir(&runtime_root, "runtime-v1")
        .join("mash-cv-runtime")
        .join("_internal")
        .join("libavif.16.3.0.dylib");
    let meta = fs::symlink_metadata(&link).unwrap();
    assert!(
        meta.file_type().is_symlink(),
        "expected symlink, got {:?}",
        meta.file_type()
    );
    assert_eq!(
        fs::read_link(&link).unwrap(),
        PathBuf::from("cv2/.dylibs/libavif.16.3.0.dylib")
    );
    let target = link.parent().unwrap().join(fs::read_link(&link).unwrap());
    assert!(target.is_file());
}

#[test]
fn bundled_code_resolution_requires_app_resources_and_ignores_old_external_code() {
    let root = tempfile::tempdir().unwrap();
    let external = root
        .path()
        .join("runtime/mash-cv/code/old/mash-cv-code/mash_cv");
    fs::create_dir_all(&external).unwrap();
    fs::write(external.join("__init__.py"), b"old code").unwrap();
    assert!(bundled_code_dir(root.path()).is_none());
    let package = root.path().join("resources/mash-cv-code/mash_cv");
    fs::create_dir_all(&package).unwrap();
    assert!(bundled_code_dir(root.path()).is_none());
    fs::write(package.join("__init__.py"), b"bundled code").unwrap();
    assert_eq!(
        bundled_code_dir(root.path()).unwrap(),
        package.parent().unwrap()
    );
}

#[test]
fn bundled_code_staging_preserves_assets_and_excludes_models_caches_and_stale_files() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let output = root.path().join("output");
    for dir in ["models", "__pycache__", "assets/digit_classifier"] {
        fs::create_dir_all(source.join(dir)).unwrap();
    }
    fs::write(source.join("__init__.py"), b"line\r\n").unwrap();
    fs::write(source.join("models/ocr.onnx"), b"heavy").unwrap();
    fs::write(source.join("__pycache__/cache.pyc"), b"cache").unwrap();
    fs::write(source.join("module.pyc"), b"cache").unwrap();
    fs::write(
        source.join("assets/digit_classifier/weights.npz"),
        b"light model",
    )
    .unwrap();
    fs::create_dir_all(&output).unwrap();
    fs::write(output.join("stale.py"), b"stale").unwrap();
    build_support::stage_cv_code(&source, &output).unwrap();
    assert_eq!(fs::read(output.join("__init__.py")).unwrap(), b"line\n");
    assert_eq!(
        fs::read(output.join("assets/digit_classifier/weights.npz")).unwrap(),
        b"light model"
    );
    for excluded in ["models", "__pycache__", "module.pyc", "stale.py"] {
        assert!(!output.join(excluded).exists());
    }
}

#[test]
fn runtime_reuses_verified_download_without_mirrors_and_discards_corruption() {
    let tmp = tempfile::tempdir().unwrap();
    let default = tmp.path();
    let runtime = runtime_dir_at(default);
    let root = runtime.as_path();
    let cache = runtime_downloads_dir(root);
    fs::create_dir_all(&cache).unwrap();
    let path = cache.join("runtime.zip");
    let entry = format!("mash-cv-runtime/{}", runtime_exe_name());
    let bytes = build_zip(&[(entry.as_str(), b"runtime executable")]);
    let manifest = build_runtime_manifest("v1", "darwin-aarch64", &sha256_bytes(&bytes));
    fs::write(&path, b"corrupt").unwrap();
    assert!(
        install_cached_runtime(&path, &manifest, root, "darwin-aarch64", default)
            .unwrap()
            .is_none()
    );
    assert!(!path.exists());
    fs::create_dir_all(&cache).unwrap();
    fs::write(&path, bytes).unwrap();
    import_runtime_bundle_from_zip_path(&path, &manifest, root, "darwin-aarch64").unwrap();
    assert!(
        checked_runtime_status(&manifest, default, default, "darwin-aarch64").needs_verification
    );
    assert!(migration_trust(&manifest, default, default, "darwin-aarch64").is_err());
    assert!(
        install_cached_runtime(&path, &manifest, root, "darwin-aarch64", default)
            .unwrap()
            .is_some()
    );
    assert!(!cache.exists());
    assert!(checked_runtime_paths(&manifest, default, default, "darwin-aarch64").is_ok());
    assert!(runtime_status_from_manifest(&manifest, root, "darwin-aarch64").runtime_installed);
}
