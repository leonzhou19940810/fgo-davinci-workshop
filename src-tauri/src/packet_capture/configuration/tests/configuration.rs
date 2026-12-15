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

#[test]
fn prepare_capture_configuration_distinguishes_confirmed_absent_from_transient_read_error() {
    let absent_err = prepare_capture_configuration("", Server::Cn, PACKAGE, &mut |cmd| {
        if cmd == "dumpsys package com.reqable.android" {
            Ok(b"versionName=3.3.5\n".to_vec())
        } else if cmd.contains("id -u") {
            Ok(b"0\n".to_vec())
        } else if cmd.contains("MASH_CONFIG_ABSENT") {
            Ok(encoded_shell_output(b"MASH_CONFIG_ABSENT\n"))
        } else {
            panic!("unexpected command: {cmd}");
        }
    })
    .unwrap_err();
    assert!(absent_err.contains("请先点击环境配置"), "{absent_err}");

    let transient_err = prepare_capture_configuration("", Server::Cn, PACKAGE, &mut |cmd| {
        if cmd == "dumpsys package com.reqable.android" {
            Ok(b"versionName=3.3.5\n".to_vec())
        } else if cmd.contains("id -u") {
            Ok(b"0\n".to_vec())
        } else if cmd.contains("MASH_CONFIG_ABSENT") {
            Err("adb transport disconnected".into())
        } else {
            panic!("unexpected command: {cmd}");
        }
    })
    .unwrap_err();
    assert!(
        transient_err.contains("读取 Reqable 配置失败") && !transient_err.contains("请先点击环境配置"),
        "{transient_err}"
    );
}
