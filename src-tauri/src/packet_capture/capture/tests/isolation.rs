// Isolation: kept in the parent test module to preserve test names and access.

#[test]
fn channel_capture_uses_the_chosen_package_and_rejects_another_clients_config() {
    let (result, commands, _) = fake(Scenario {
        package: Some("com.bilibili.fgo.mi"),
        ..Default::default()
    });
    assert!(result.is_ok());
    assert!(commands
        .iter()
        .any(|c| c == "shell dumpsys package com.bilibili.fgo.mi"));
    assert!(!commands.iter().any(|c| c.contains("com.bilibili.fatego")));
    let (result, _, requests) = fake(Scenario {
        package: Some("com.bilibili.fgo.mi"),
        configured_package: Some("com.bilibili.fatego"),
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("未覆盖所选客户端"));
    assert!(!requests.contains(&Request::Start));
}

#[test]
fn jp_capture_checks_the_selected_package_and_pins_the_response_watch_server() {
    let (result, commands, _) = fake(Scenario {
        server: Some(Server::Jp),
        ..Default::default()
    });
    let result = result.unwrap();
    assert_eq!(result.server, Server::Jp);
    assert!(result.message.contains("日服"));
    assert!(commands
        .iter()
        .any(|c| c == "shell dumpsys package com.aniplex.fategrandorder"));
    assert!(!commands.iter().any(|c| c.contains("com.bilibili.fatego")));
    let store = response::ResponseStore::default();
    result.begin_response_watch(&store, None);
    assert!(!serde_json::to_string(&result).unwrap().contains("server"));
}

#[test]
fn changing_servers_requires_matching_configuration_and_vpn_isolation() {
    for (server, configured_server) in [(Server::Cn, Server::Jp), (Server::Jp, Server::Cn)] {
        let (result, _, requests) = fake(Scenario {
            server: Some(server),
            configured_server: Some(configured_server),
            ..Default::default()
        });
        assert!(result.unwrap_err().contains("未覆盖所选客户端"));
        assert!(!requests.contains(&Request::Start));
    }
    let (result, _, requests) = fake(Scenario {
        server: Some(Server::Jp),
        missing_game: true,
        ..Default::default()
    });
    assert!(result.is_ok());
    assert!(requests.contains(&Request::Start));
    let (result, _, requests) = fake(Scenario {
        server: Some(Server::Jp),
        excluded_vpn: true,
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("未覆盖所选客户端"));
    assert!(requests.contains(&Request::Stop));
}

#[test]
fn state_and_application_isolation_require_explicit_valid_values() {
    assert!(decode_status(br#"{"status":"active"}"#).unwrap());
    assert!(!decode_status(br#"{"status":"inactive"}"#).unwrap());
    for invalid in [
        b"{}".as_slice(),
        br#"{"status":"pending"}"#,
        b"HTTP/1.1 200",
    ] {
        assert!(decode_status(invalid).is_err());
    }
    assert!(vpn_only_game(&vpn("10081-10081, 20081-20081"), 10081));
    assert!(vpn_only_game(&vpn("10081"), 10081));
    for ranges in [
        "0-99999",
        "10081-10082",
        "10080",
        "20081",
        "10081, 10082",
        "",
    ] {
        assert!(!vpn_only_game(&vpn(ranges), 10081));
    }
    assert!(!vpn_only_game(b"unknown format", 10081));
    assert_eq!(package_uid(b"    userId=10081\n").unwrap(), 10081);
    assert!(package_uid(b"userId=0").is_err());
}

#[test]
fn wrong_configuration_never_opens_the_api_or_starts_capture() {
    let (result, commands, requests) = fake(Scenario {
        unconfigured: true,
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("环境配置"));
    assert!(requests.is_empty());
    assert!(!commands
        .iter()
        .any(|c| c.starts_with("forward") || c.contains("appops")));
}

#[test]
fn wider_or_unreadable_vpn_ranges_warn_without_stopping_capture() {
    for scenario in [
        Scenario {
            wide_vpn: true,
            ..Default::default()
        },
        Scenario {
            unknown_vpn: true,
            ..Default::default()
        },
        Scenario {
            missing_game: true,
            ..Default::default()
        },
    ] {
        let (result, _, requests) = fake(scenario);
        assert!(!result.unwrap().warnings.is_empty());
        assert!(!requests.contains(&Request::Stop));
    }
    assert_eq!(vpn_scope(&vpn("10080"), 10081, None), VpnScope::Unknown);
    assert_eq!(
        vpn_scope(&vpn("10080"), 10081, Some(99999)),
        VpnScope::Unknown
    );
}
