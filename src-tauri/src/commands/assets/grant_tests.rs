use super::*;

#[test]
fn historical_grants_revoked_even_when_icons_directory_was_replaced() {
    for redirect in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let a = base.join("a");
        let b = base.join("b");
        let icons = a.join("assets/icons");
        let replacement = b.join("assets/icons");
        fs::create_dir_all(&icons).unwrap();
        fs::create_dir_all(&replacement).unwrap();
        let mut history = BTreeSet::new();
        let mut allowed = BTreeSet::new();
        let mut denied = BTreeSet::new();
        let mut refresh = |root: &Path| reconcile_image_grants(
            &mut history, &external_images(root).unwrap(),
            |dir| { allowed.insert(dir.to_owned()); Ok(true) },
            |dir| { denied.insert(dir.to_owned()); Ok(()) },
        ).unwrap();
        refresh(&a);
        fs::remove_dir(&icons).unwrap();
        if redirect {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&replacement, &icons).unwrap();
            #[cfg(not(unix))]
            fs::write(&icons, "replacement").unwrap();
        } else {
            fs::write(&icons, "replacement").unwrap();
        }
        refresh(&b);
        fs::remove_file(&icons).unwrap();
        fs::create_dir(&icons).unwrap();
        let accessible = |path: &Path| allowed.contains(path) && !denied.iter().any(|dir| path.starts_with(dir));
        assert!(allowed.contains(&icons));
        assert!(!accessible(&icons));
        assert!(accessible(&replacement));
        assert_eq!(history, BTreeSet::from([replacement]));
    }
}

#[test]
fn revoke_errors_are_reported_and_retained_for_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("assets/icons");
    let mut history = BTreeSet::from([dir.clone()]);
    let result = reconcile_image_grants(
        &mut history,
        &BTreeSet::new(),
        |_| panic!(),
        |_| Err("denied".into()),
    );
    assert!(result.unwrap_err().contains("denied"));
    assert!(history.contains(&dir));
    reconcile_image_grants(&mut history, &BTreeSet::new(), |_| panic!(), |_| Ok(())).unwrap();
    assert!(history.is_empty());
}
