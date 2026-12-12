// Configuration: kept in the parent test module to preserve test names and access.

#[test]
fn channel_setup_uses_one_chosen_package_for_certificate_and_reqable_configuration() {
    let (result, commands, _) = fake_with_logs(Scenario {
        package: Some("com.bilibili.fgo.mi"),
        setup: true,
        apex: true,
        ..Default::default()
    });
    assert_eq!(result.unwrap().package_name, "com.bilibili.fgo.mi");
    assert!(commands.iter().any(|c| c == "pm path com.bilibili.fgo.mi"));
    assert!(!commands.iter().any(|c| c.contains(PACKAGE)));
    assert!(commands
        .iter()
        .any(|c| c.contains("pidof com.bilibili.fgo.mi")));
}

#[test]
fn cn_configuration_preserves_other_settings_and_disables_automatic_capture() {
    let old = original();
    let new = game_config(target::package(Server::Cn), old.clone());
    assert_eq!(new["androidApps"], serde_json::json!([PACKAGE]));
    assert_eq!(new["androidAppsBypass"], false);
    assert_eq!(new["vpnMode"], true);
    assert_eq!(new["hostMode"], false);
    assert_eq!(new["autoCapture"], false);
    assert!(new.get("pipMode").is_none());
    for field in ["proxyPort", "enhancedMode", "futureSetting"] {
        assert_eq!(new[field], old[field]);
    }
    assert_eq!(game_config(target::package(Server::Cn), new.clone()), new);
}

#[test]
fn vpn_transport_disconnect_during_stop_waits_for_the_same_device_and_retries() {
    let (result, commands) = fake(Scenario {
        stop_disconnect: true,
        ..Default::default()
    });
    assert!(result.is_ok());
    let stop = commands
        .iter()
        .position(|s| s.contains("force-stop"))
        .unwrap();
    assert_eq!(commands[stop + 1], "wait-for-device");
    assert_eq!(commands[stop + 2], "am force-stop com.reqable.android");
}

#[test]
fn success_requires_restart_and_matching_readback_without_starting_capture() {
    let (result, commands) = fake(Scenario::default());
    let result = serde_json::to_value(result.unwrap()).unwrap();
    assert_eq!(result["serial"], "test-device");
    assert_eq!(result["packageName"], PACKAGE);
    assert_eq!(result["reqableVersion"], "3.3.5");
    let stop = commands
        .iter()
        .position(|s| s.contains("force-stop"))
        .unwrap();
    let write = commands
        .iter()
        .position(|s| s.contains("MASH_CONFIG_WRITTEN"))
        .unwrap();
    let launch = commands
        .iter()
        .position(|s| s.starts_with("am start"))
        .unwrap();
    assert!(stop < write && write < launch);
    let disable_pip = commands
        .iter()
        .position(|s| s.contains("cmd appops set"))
        .unwrap();
    assert!(write < disable_pip && disable_pip < launch);
    assert!(commands[disable_pip + 1].contains("cmd appops get"));
    assert!(commands[launch + 1].contains("head -c"));
    assert!(!commands
        .iter()
        .any(|s| s.contains("/capture/live/on") || s.contains("startservice")));
}
