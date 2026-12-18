// Asset updates: kept in the parent test module to preserve test names and access.

#[test]
fn assets_app_manifest_parses_target_version_and_latest_url() {
    let manifest = parse_assets_app_manifest(ASSETS_MANIFEST_JSON).unwrap();
    assert_eq!(manifest.assets_version, 24);
    assert_eq!(
        manifest.latest_url,
        "https://mash.xiaotongx.com/mash/assets/latest.json"
    );
}

#[test]
fn assets_app_manifest_allows_manual_patch_to_target_version() {
    let manifest = parse_assets_app_manifest(ASSETS_MANIFEST_JSON).unwrap();
    assert!(manifest
        .manual_import
        .patches
        .iter()
        .any(|patch| patch.from == 23 && patch.to == manifest.assets_version));
    assert!(manifest.manual_import.bases.iter().all(|base| {
        base.sha256.len() == 64 && base.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    }));
    assert!(manifest.manual_import.bases.iter().any(|base| {
        base.version == manifest.assets_version
            && base.sha256 == "10f5f8d81fcec724743fbf4da27ed01fab24fd4c3321b678db2b4673f454081e"
    }));
    assert!(manifest.manual_import.bases.iter().any(|base| {
        base.version == manifest.assets_version
            && base.sha256 == "1cb05c696e004e89494e29e94286370e299839290266e4fb8a13824fe343b7e5"
    }));
}

#[test]
fn optional_v25_patch_is_allowed_without_requiring_a_new_base() {
    let manifest = parse_assets_app_manifest(ASSETS_MANIFEST_JSON).unwrap();
    assert_eq!(manifest.assets_version, 24);
    let patch = manifest
        .manual_import
        .patches
        .iter()
        .find(|patch| patch.from == 24 && patch.to == 25)
        .unwrap();
    assert_eq!(patch.file, "patches/v24-to-v25.zip");
    assert_eq!(patch.size, 5069666);
    assert_eq!(
        patch.sha256,
        "a251d88cde6e5620e0d23e83b3aea0cd8f829b0bb39e5c2ad40662ab3c78c58a"
    );
}

#[test]
fn asset_update_plan_caps_target_to_app_configured_version() {
    let remote = build_assets_remote_manifest(
        3,
        r#"[
                {"from": 1, "to": 2, "file": "patches/v1-to-v2.zip", "sha256": "p12", "size": 7},
                {"from": 2, "to": 3, "file": "patches/v2-to-v3.zip", "sha256": "p23", "size": 9}
            ]"#,
    );

    let plan = asset_update_plan(Some(1), true, 2, &remote, false);

    assert_eq!(plan.target_version(), Some(2));
    assert_eq!(plan.plan_type(), "patch");
    assert_eq!(plan.download_size(), 7);
}

#[test]
fn asset_update_plan_installs_base_then_patches_for_missing_assets() {
    let remote = build_assets_remote_manifest(
        2,
        r#"[{"from": 1, "to": 2, "file": "patches/v1-to-v2.zip", "sha256": "p12", "size": 7}]"#,
    );

    let plan = asset_update_plan(None, false, 2, &remote, false);

    assert_eq!(plan.target_version(), Some(2));
    assert_eq!(plan.plan_type(), "base");
    assert_eq!(plan.download_size(), 37);
}

#[test]
fn asset_update_plan_reinstalls_base_when_latest_local_assets_are_incomplete() {
    let remote = build_assets_remote_manifest(
        2,
        r#"[{"from": 1, "to": 2, "file": "patches/v1-to-v2.zip", "sha256": "p12", "size": 7}]"#,
    );

    let plan = asset_update_plan(Some(2), false, 2, &remote, false);

    assert_eq!(plan.target_version(), Some(2));
    assert_eq!(plan.plan_type(), "base");
    assert_eq!(plan.download_size(), 37);
}

#[test]
fn asset_update_plan_chains_patches_to_target() {
    let remote = build_assets_remote_manifest(
        3,
        r#"[
                {"from": 1, "to": 2, "file": "patches/v1-to-v2.zip", "sha256": "p12", "size": 7},
                {"from": 2, "to": 3, "file": "patches/v2-to-v3.zip", "sha256": "p23", "size": 9}
            ]"#,
    );

    let plan = asset_update_plan(Some(1), true, 3, &remote, false);

    assert_eq!(plan.target_version(), Some(3));
    assert_eq!(plan.plan_type(), "patch");
    assert_eq!(plan.download_size(), 16);
}

#[test]
fn asset_update_plan_falls_back_to_base_when_patch_chain_is_missing() {
    let remote = build_assets_remote_manifest(
        3,
        r#"[{"from": 2, "to": 3, "file": "patches/v2-to-v3.zip", "sha256": "p23", "size": 9}]"#,
    );

    let plan = asset_update_plan(Some(1), true, 3, &remote, false);

    assert_eq!(plan.target_version(), Some(1));
    assert_eq!(plan.plan_type(), "base");
    assert_eq!(plan.download_size(), 30);
}

#[test]
fn asset_update_plan_force_base_reinstalls_even_when_current_is_latest() {
    let remote = build_assets_remote_manifest(
        2,
        r#"[{"from": 1, "to": 2, "file": "patches/v1-to-v2.zip", "sha256": "p12", "size": 7}]"#,
    );

    let plan = asset_update_plan(Some(2), true, 2, &remote, true);

    assert_eq!(plan.target_version(), Some(2));
    assert_eq!(plan.plan_type(), "force-base");
    assert_eq!(plan.download_size(), 37);
}
