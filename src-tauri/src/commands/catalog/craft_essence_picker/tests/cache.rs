// Cache: kept in the parent test module to preserve test names and access.

#[test]
fn reloads_after_version_change_or_same_version_invalidation_and_retries_errors() {
    let (_temp, mut source) = fixture();
    let mut cache = PickerCache::default();
    cache.index(&source, Server::Jp, 100).unwrap();
    write_ce(&source, 9004, json!({"bondEquipOwner":200200}));
    assert_eq!(
        cache.index(&source, Server::Jp, 100).unwrap().bonuses[&9004].owner,
        Some(100100)
    );
    source.version = Some(2);
    assert_eq!(
        cache.index(&source, Server::Jp, 100).unwrap().bonuses[&9004].owner,
        Some(200200)
    );
    write_ce(&source, 9004, json!({"bondEquipOwner":300300}));
    cache.invalidate();
    assert_eq!(
        cache.index(&source, Server::Jp, 100).unwrap().bonuses[&9004].owner,
        Some(300300)
    );
    cache.invalidate();
    let path = source.summaries.as_ref().unwrap().join("events.json");
    let original = fs::read(&path).unwrap();
    fs::write(&path, "invalid").unwrap();
    assert!(cache.index(&source, Server::Jp, 100).is_err());
    assert!(cache.servers.is_empty());
    fs::write(&path, original).unwrap();
    assert!(cache.index(&source, Server::Jp, 100).is_ok());
}

#[test]
fn concurrent_initialization_loads_once() {
    let (_temp, source) = fixture();
    let cache = Arc::new(Mutex::new(PickerCache::default()));
    let barrier = Arc::new(Barrier::new(8));
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let cache = cache.clone();
            let barrier = barrier.clone();
            let source = source.clone();
            scope.spawn(move || {
                barrier.wait();
                assert_eq!(
                    cache
                        .lock()
                        .unwrap()
                        .index(&source, Server::Jp, 100)
                        .unwrap()
                        .picker_data(100, false, None)
                        .recommended_ids
                        .len(),
                    3
                );
            });
        }
    });
    assert_eq!(cache.lock().unwrap().loads, 1);
}
