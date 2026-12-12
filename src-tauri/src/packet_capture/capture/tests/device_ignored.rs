// Device ignored: kept in the parent test module to preserve test names and access.

#[test]
#[ignore = "requires MASH_CAPTURE_DEVICE and an explicitly authorized configured Android device"]
fn start_on_authorized_device() {
    let serial = std::env::var("MASH_CAPTURE_DEVICE").expect("set MASH_CAPTURE_DEVICE");
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources/adb")
        .join(crate::platform::adb_executable_name());
    let result = start_capture(
        Server::Cn,
        target::package(Server::Cn),
        &path,
        Some(&serial),
        &crate::device_operation::OperationCancellation::default(),
        &ApiKeyStore::new(tempfile::tempdir().unwrap().path().join("api-keys.json")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/scrcpy/scrcpy-server.jar"),
        &credentials::AuthorizationStore::default(),
        &mut |_| {},
        &mut |_| {},
    )
    .unwrap();
    println!("{}: {}", result.serial, result.message);
}
