// Device ignored: kept in the parent test module to preserve test names and access.

#[test]
#[ignore = "requires MASH_CAPTURE_DEVICE and a fresh CN game login on the authorized device"]
fn display_toplogin_on_authorized_device() {
    let serial = std::env::var("MASH_CAPTURE_DEVICE").expect("set MASH_CAPTURE_DEVICE");
    let adb = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources/adb")
        .join(crate::platform::adb_executable_name());
    let started = super::super::start_capture(
        Server::Cn,
        target::package(Server::Cn),
        &adb,
        Some(&serial),
        &crate::device_operation::OperationCancellation::default(),
        &super::super::ApiKeyStore::new(tempfile::tempdir().unwrap().path().join("api-keys.json")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/scrcpy/scrcpy-server.jar"),
        &super::super::AuthorizationStore::default(),
        &mut |_| {},
        &mut |_| {},
    )
    .unwrap();
    let store = ResponseStore::default();
    let generation = started.begin_response_watch(&store, None);
    println!("Waiting for a fresh CN toplogin response on {serial}");
    for _ in 0..600 {
        let state = store.poll(generation, &adb, &mut |_| {});
        assert_ne!(state.phase, ResponsePhase::Error, "{}", state.message);
        if let Some(response) = state.response {
            // Only structural metadata enters test output. The account body
            // is available solely through the local UI command in production.
            assert_eq!(response.status_code, 200);
            assert!(!response.body.is_empty());
            assert_eq!(state.phase, ResponsePhase::Found);
            assert!(state.message.contains("抓包已停止"));
            println!(
                "toplogin received: {} bytes, {}, {} display characters",
                response.byte_length,
                response.format,
                response.body.chars().count()
            );
            return;
        }
        thread::sleep(std::time::Duration::from_millis(500));
    }
    panic!("Timed out waiting for a fresh CN login");
}

#[test]
#[ignore = "requires MASH_CAPTURE_DEVICE and an existing authorized CN toplogin capture"]
fn read_toplogin_cache_on_authorized_device() {
    let serial = std::env::var("MASH_CAPTURE_DEVICE").expect("set MASH_CAPTURE_DEVICE");
    let adb = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources/adb")
        .join(crate::platform::adb_executable_name());
    let store = ResponseStore::default();
    // Test-only: validate cache decoding without forcing another game login.
    // Production always seeds the baseline from records present before Start.
    let generation =
        store.begin_session(Server::Cn, serial, Baseline::default(), None, false, None);
    let state = store.poll(generation, &adb, &mut |_| {});
    assert_eq!(state.phase, ResponsePhase::Found, "{}", state.message);
    assert!(state.message.contains("抓包已停止"));
    let response = state.response.expect("an existing toplogin response");
    assert_eq!(response.status_code, 200);
    assert!(!response.body.is_empty());
    let dto = serde_json::to_value(&response).unwrap();
    assert_eq!(dto["body"].as_str(), Some(response.body.as_str()));
    assert_eq!(
        dto["byteLength"].as_u64(),
        Some(response.byte_length as u64)
    );
    println!(
        "toplogin cache verified and capture stopped: {} bytes, {}, {} display characters",
        response.byte_length,
        response.format,
        response.body.chars().count()
    );
}
