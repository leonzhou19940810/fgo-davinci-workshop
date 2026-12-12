// Catalog assets: kept in the parent test module to preserve test names and access.

// --- pick_portrait_in ----------------------------------------------

#[test]
fn pick_portrait_in_returns_none_for_missing_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("does-not-exist");
    assert!(pick_portrait_in(&missing).is_none());
}

#[test]
fn pick_portrait_in_returns_none_when_only_face_and_card_files_present() {
    // Mirrors the real `assets/servants/1/` layout for servants that
    // haven't had a `narrow_servant_*.png` portrait dropped in yet —
    // face and card art exist but they aren't full-body portraits
    // and must not be served as one.
    let tmp = tempfile::tempdir().unwrap();
    for name in ["face_servant_1.png", "card_servant_1.png", "servant.json"] {
        fs::write(tmp.path().join(name), b"").unwrap();
    }
    assert!(pick_portrait_in(tmp.path()).is_none());
}

#[test]
fn pick_portrait_in_picks_first_numeric_stage() {
    let tmp = tempfile::tempdir().unwrap();
    for name in [
        "narrow_servant_3.png",
        "narrow_servant_4.png",
        "narrow_servant_1.png",
        "narrow_servant_10.png",
        "narrow_servant_invalid.png",
    ] {
        fs::write(tmp.path().join(name), b"").unwrap();
    }
    let picked = pick_portrait_in(tmp.path()).expect("expected a match");
    assert_eq!(
        picked.file_name().and_then(|n| n.to_str()),
        Some("narrow_servant_1.png")
    );
}

#[test]
fn pick_portrait_by_id_in_prefers_exact_variant_asset() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["narrow_servant_4.png", "narrow_servant_800170.png"] {
        fs::write(tmp.path().join(name), b"").unwrap();
    }
    let picked = pick_portrait_by_id_in(tmp.path(), 800170).expect("expected a match");
    assert_eq!(
        picked.file_name().and_then(|n| n.to_str()),
        Some("narrow_servant_800170.png")
    );
    assert!(pick_portrait_by_id_in(tmp.path(), 800151).is_none());
}

#[test]
fn pick_face_in_picks_first_numeric_stage() {
    let tmp = tempfile::tempdir().unwrap();
    for name in [
        "face_servant_1.png",
        "face_servant_4.png",
        "narrow_servant_4.png",
    ] {
        fs::write(tmp.path().join(name), b"").unwrap();
    }
    let picked = pick_face_in(tmp.path()).expect("expected a face match");
    assert_eq!(
        picked.file_name().and_then(|n| n.to_str()),
        Some("face_servant_1.png")
    );
}

#[test]
fn pick_faces_desc_in_returns_all_faces_high_to_low() {
    let tmp = tempfile::tempdir().unwrap();
    for name in [
        "face_servant_1.png",
        "face_servant_10.png",
        "face_servant_4.png",
        "narrow_servant_4.png",
    ] {
        fs::write(tmp.path().join(name), b"").unwrap();
    }
    let picked = pick_faces_desc_in(tmp.path());
    let names: Vec<_> = picked
        .iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
        .collect();
    assert_eq!(
        names,
        vec![
            "face_servant_10.png",
            "face_servant_4.png",
            "face_servant_1.png"
        ]
    );
}

// --- pick_ce_card_in -----------------------------------------------

#[test]
fn pick_ce_card_in_returns_none_when_directory_missing() {
    let tmp = tempfile::tempdir().unwrap();
    // No `123/` subdirectory ever created.
    assert!(pick_ce_card_in(tmp.path(), 123).is_none());
}

#[test]
fn pick_ce_card_in_returns_none_when_only_metadata_present() {
    // CE directories may exist with only `craft-essence.json` but
    // no `card_ce.png` if the asset hasn't been pulled yet — the
    // resolver must report `None` in that case so the frontend
    // renders the gray placeholder rather than a broken `<img>`.
    let tmp = tempfile::tempdir().unwrap();
    let ce_dir = tmp.path().join("42");
    fs::create_dir_all(&ce_dir).unwrap();
    fs::write(ce_dir.join("craft-essence.json"), b"{}").unwrap();
    assert!(pick_ce_card_in(tmp.path(), 42).is_none());
}

#[test]
fn pick_ce_card_in_returns_path_when_file_exists() {
    let tmp = tempfile::tempdir().unwrap();
    let ce_dir = tmp.path().join("42");
    fs::create_dir_all(&ce_dir).unwrap();
    let card = ce_dir.join("card_ce.png");
    fs::write(&card, b"fake png bytes").unwrap();
    let picked = pick_ce_card_in(tmp.path(), 42).expect("expected a match");
    assert_eq!(picked, card);
}
