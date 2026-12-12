// Persistence: kept in the parent test module to preserve test names and access.

#[test]
fn source_id_is_idempotent_reload_is_durable_and_profiles_stay_separate() {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().join("a"));
    let first = store
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("one", 100),
            &catalog(),
        )
        .unwrap();
    let again = store
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("one", 100),
            &catalog(),
        )
        .unwrap();
    assert_eq!(first.revision, again.revision);
    assert_eq!(first.source.synced_at, again.source.synced_at);
    let reopened = AccountStore::new(root.path().join("a"))
        .snapshot()
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(first).unwrap(),
        serde_json::to_value(reopened).unwrap()
    );
    assert!(AccountStore::new(root.path().join("b"))
        .snapshot()
        .unwrap()
        .is_none());
}

#[test]
fn failed_persistence_and_corrupt_local_json_do_not_replace_saved_state() {
    let root = tempfile::tempdir().unwrap();
    let store = AccountStore::new(root.path().into());
    let path = root.path().join("chaldea-account.json");
    std::fs::write(&path, "broken-json").unwrap();
    assert!(store.snapshot().is_err());
    assert!(store
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("one", 100),
            &catalog()
        )
        .is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "broken-json");
    let blocked = root.path().join("blocked");
    std::fs::write(&blocked, "keep").unwrap();
    assert!(AccountStore::new(blocked.clone())
        .import_snapshot(
            &complete().to_string(),
            Server::Cn,
            metadata("one", 100),
            &catalog()
        )
        .is_err());
    assert_eq!(std::fs::read_to_string(blocked).unwrap(), "keep");
}
