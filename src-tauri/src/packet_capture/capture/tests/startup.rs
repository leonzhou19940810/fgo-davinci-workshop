// Startup: kept in the parent test module to preserve test names and access.

#[test]
fn synchronization_starts_capture_without_launching_or_restarting_game() {
    let (result, commands, requests) = fake(Scenario {
        preserve_game: true,
        ..Default::default()
    });
    let started = result.unwrap();
    assert!(requests.contains(&Request::Start));
    assert!(started.game_launch_error().is_none());
    assert!(commands
        .iter()
        .any(|command| command == "shell dumpsys connectivity"));
    assert!(!commands
        .iter()
        .any(|command| command.contains("resolve-activity")
            || command.contains("am start -W --user 0")
            || command.contains("force-stop com.bilibili")));
    assert!(commands
        .iter()
        .any(|command| command == "forward --remove tcp:41001"));
    let store = response::ResponseStore::default();
    started.begin_response_watch(&store, None);
    assert_eq!(
        serde_json::to_value(store.snapshot().status()).unwrap()["phase"],
        "waiting"
    );
}

#[test]
fn failed_baseline_read_does_not_start_capture_or_reuse_previous_account_data() {
    let (result, commands, requests) = fake(Scenario {
        baseline_failed: true,
        ..Default::default()
    });
    assert!(result.is_err());
    assert!(!requests.contains(&Request::Start));
    assert!(!requests.contains(&Request::Stop));
    assert_eq!(commands.last().unwrap(), "forward --remove tcp:41001");
}

#[test]
fn android_15_app_id_is_recognized_and_can_start_capture() {
    let info = b"  Package [com.bilibili.fatego] (5552338):\r\n    appId=10051\r\n    versionName=2.129.0\r\n";
    assert_eq!(package_uid(info).unwrap(), 10051);
    assert_eq!(package_uid(b"    appId=10051 flags=0\n").unwrap(), 10051);
    for invalid in [
        b"appId=0".as_slice(),
        b"appId=20000",
        b"appId=unknown",
        b"appId=",
        b"otherAppId=10051",
    ] {
        assert!(package_uid(invalid).is_err());
    }
    assert!(fake(Scenario {
        version: Some("3.3.9"),
        app_id_field: true,
        ..Default::default()
    })
    .0
    .is_ok());
}

#[test]
fn capture_accepts_newer_versions_and_rejects_versions_below_the_minimum() {
    for version in ["3.3.5", "3.3.9", "3.3.10", "3.4.0", "4.0.0"] {
        assert!(fake(Scenario {
            version: Some(version),
            ..Default::default()
        })
        .0
        .is_ok());
    }
    let (result, commands, requests) = fake(Scenario {
        version: Some("3.3.4"),
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("或以上版本"));
    assert!(requests.is_empty());
    assert!(!commands
        .iter()
        .any(|command| command.starts_with("forward ")));
}

#[test]
fn start_requires_confirmed_active_state_and_only_cn_vpn_then_removes_own_forwarding() {
    let (result, commands, requests) = fake(Scenario::default());
    let result = serde_json::to_value(result.unwrap()).unwrap();
    assert_eq!(result["alreadyActive"], false);
    assert_eq!(result["serial"], "device");
    assert_eq!(
        &requests[..3],
        &[Request::Status, Request::Start, Request::Status]
    );
    assert_eq!(commands.last().unwrap(), "forward --remove tcp:41001");
    assert!(commands.iter().any(|c| c == "shell dumpsys connectivity"));
    assert!(!requests.contains(&Request::Stop));
}

#[test]
fn existing_capture_is_verified_without_sending_another_start() {
    let (result, _, requests) = fake(Scenario {
        already_active: true,
        ..Default::default()
    });
    assert!(result.unwrap().already_active);
    assert!(!requests.contains(&Request::Start));
}

#[test]
fn start_disables_system_pip_before_launch_and_accepts_legacy_config_without_reconfiguration() {
    let (result, commands, requests) = fake(Scenario {
        pip_allowed: true,
        legacy_pip_key: true,
        ..Default::default()
    });
    assert!(result.is_ok());
    let set = commands
        .iter()
        .position(|c| c.contains("cmd appops set"))
        .unwrap();
    let launch = commands
        .iter()
        .position(|c| c.contains("am start -W"))
        .unwrap();
    assert!(set < launch);
    assert!(commands[set + 1].contains("cmd appops get"));
    assert_eq!(
        commands
            .iter()
            .filter(|c| c.contains("cmd appops set"))
            .count(),
        1
    );
    assert!(requests.contains(&Request::Start));
}

#[test]
fn failed_or_unconfirmed_system_pip_change_warns_but_allows_capture() {
    for scenario in [
        Scenario {
            pip_read_failure: true,
            ..Default::default()
        },
        Scenario {
            pip_allowed: true,
            pip_set_failure: true,
            ..Default::default()
        },
        Scenario {
            pip_unconfirmed: true,
            ..Default::default()
        },
    ] {
        let (result, _, requests) = fake(scenario);
        assert!(result
            .unwrap()
            .warnings
            .iter()
            .any(|warning| warning.contains("系统画中画权限")));
        assert!(requests.contains(&Request::Start));
    }
}

#[test]
fn post_acknowledgement_is_not_success_and_failed_or_uncertain_starts_are_cancelled() {
    for scenario in [
        Scenario {
            never_active: true,
            ..Default::default()
        },
        Scenario {
            post_failed: true,
            ..Default::default()
        },
        Scenario {
            excluded_vpn: true,
            ..Default::default()
        },
    ] {
        let (result, commands, requests) = fake(scenario);
        assert!(result.unwrap_err().contains("抓包已关闭"));
        assert!(requests.contains(&Request::Stop));
        assert!(commands
            .iter()
            .any(|c| c == "shell am force-stop com.reqable.android"));
        assert_eq!(commands.last().unwrap(), "forward --remove tcp:41001");
    }
    let (result, commands, _) = fake(Scenario {
        already_active: true,
        excluded_vpn: true,
        stop_failed: true,
        ..Default::default()
    });
    let err = result.unwrap_err();
    assert!(err.contains("已退出 Reqable"));
    assert!(!err.stop_unconfirmed);
    assert!(commands
        .iter()
        .any(|c| c == "shell am force-stop com.reqable.android"));

    // Pending VPN authorization prompt where API status is inactive but force-stop
    // fails must classify as stop_unconfirmed so device ownership stays retained.
    let (pending_vpn_err, _, _) = fake(Scenario {
        never_active: true,
        force_stop_failed: true,
        ..Default::default()
    });
    let pending_vpn_err = pending_vpn_err.unwrap_err();
    assert!(pending_vpn_err.contains("取消待确认的 VPN 弹窗"));
    assert!(pending_vpn_err.stop_unconfirmed);

    // When both API stop and force-stop fail, stop_unconfirmed must also be true.
    let (both_failed_err, _, _) = fake(Scenario {
        never_active: true,
        stop_failed: true,
        force_stop_failed: true,
        ..Default::default()
    });
    let both_failed_err = both_failed_err.unwrap_err();
    assert!(both_failed_err.contains("无法确认抓包已停止"));
    assert!(both_failed_err.stop_unconfirmed);
}

#[test]
fn api_configuration_errors_are_not_hidden_by_the_startup_timeout() {
    let (result, commands, requests) = fake(Scenario {
        api_error: Some("Reqable API 服务未启用，请在 Reqable 设置中开启 API 服务后重试"),
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("API 服务未启用"));
    assert!(!requests.contains(&Request::Start));
    assert_eq!(commands.last().unwrap(), "forward --remove tcp:41001");
}

#[test]
fn unavailable_api_is_reported_without_sending_start_and_temporary_forward_is_cleaned() {
    let (result, commands, requests) = fake(Scenario {
        unavailable: true,
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("尚未就绪"));
    assert!(!requests.contains(&Request::Start));
    assert_eq!(commands.last().unwrap(), "forward --remove tcp:41001");
}

#[test]
fn vpn_transport_disconnect_recreates_only_its_own_forward_and_polls_again() {
    let (result, commands, _) = fake(Scenario {
        status_disconnect: true,
        ..Default::default()
    });
    assert!(result.is_ok());
    assert!(commands.iter().any(|c| c == "forward tcp:41001 tcp:9016"));
}

#[test]
fn startup_trace_identifies_the_device_baseline_vpn_and_game_stages() {
    let mut logs = Vec::new();
    let (result, _, _) = fake_with_debug(
        Scenario::default(),
        &OperationCancellation::default(),
        &mut |message| logs.push(message.to_string()),
    );
    assert!(result.is_ok());
    let text = logs.join("\n");
    for expected in [
        "开始准备国服抓包",
        "已绑定抓包设备：device",
        "初始状态已确认",
        "旧记录识别完成",
        "VPN 范围检查结果",
        "开始解析游戏启动 Activity",
        "已解析游戏启动 Activity",
        "自动启动游戏完成",
        "抓包启动流程结束",
    ] {
        assert!(text.contains(expected), "missing stage: {expected}");
    }
}

#[test]
fn remounts_missing_ca_before_restarting_reqable_and_starting_capture() {
    let (result, commands, requests) = fake(Scenario {
        missing_ca: true,
        ..Default::default()
    });
    result.unwrap();
    let pos = |needle: &str| commands.iter().position(|c| c.contains(needle)).unwrap();
    assert!(pos("check_dir()") < pos("MASH_CA_INSTALLED"));
    assert!(pos("MASH_CA_INSTALLED") < pos("am force-stop com.reqable.android"));
    let launch = "am start -W -n com.reqable.android";
    assert!(pos(launch) < pos("MASH_CA_INSTALLED"));
    let restart = commands.iter().rposition(|c| c.contains(launch)).unwrap();
    assert!(pos("am force-stop com.reqable.android") < restart);
    assert!(
        restart
            < commands
                .iter()
                .rposition(|c| c.contains("check_dir()"))
                .unwrap()
    );
    assert!(requests.contains(&Request::Start));
}

#[test]
fn missing_ca_without_root_or_after_failed_mount_never_starts_capture() {
    for no_root in [true, false] {
        let (result, commands, requests) = fake(Scenario {
            missing_ca: true,
            no_root,
            mount_failed: !no_root,
            ..Default::default()
        });
        let error = result.unwrap_err();
        assert!(error.contains("系统 CA 证书未安装") && error.contains("环境配置"));
        assert!(!error.contains("VPN 授权") && requests.is_empty());
        assert_eq!(
            commands.iter().any(|c| c.contains("MASH_CA_INSTALLED")),
            !no_root
        );
    }
}

#[test]
fn timeout_checks_actual_vpn_appop_before_requesting_permission() {
    for vpn_allowed in [true, false] {
        let (result, commands, _) = fake(Scenario {
            never_active: true,
            vpn_allowed,
            ..Default::default()
        });
        let error = result.unwrap_err();
        assert_eq!(error.contains("VPN 权限已允许"), vpn_allowed);
        assert_eq!(error.contains("请在设备上允许"), !vpn_allowed);
        assert!(!commands.iter().any(|c| c.contains("MASH_CA_INSTALLED")));
    }
}

#[test]
fn ca_missing_from_restarted_process_never_reaches_capture_api() {
    let (result, _, requests) = fake(Scenario {
        missing_ca: true,
        invisible_on_restart: true,
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("环境配置"));
    assert!(requests.is_empty());
}

#[test]
fn timeout_with_unreadable_appops_does_not_imply_denied() {
    assert_eq!(
        vpn_permission(Err("appops timeout".into())),
        VpnPermission::Unknown
    );
    assert_eq!(
        vpn_permission(Ok(b"Uid mode: ACTIVATE_VPN: allow".to_vec())),
        VpnPermission::Allowed
    );
    for reply in [
        "ACTIVATE_VPN: disallow",
        "unknown: allow",
        "",
        "No operations.",
    ] {
        assert_eq!(
            vpn_permission(Ok(reply.as_bytes().to_vec())),
            VpnPermission::Unknown
        );
    }
    let (result, _, _) = fake(Scenario {
        never_active: true,
        vpn_unknown: true,
        ..Default::default()
    });
    let error = result.unwrap_err();
    assert!(error.contains("无法确认 VPN 授权状态"));
    assert!(!error.contains("请在设备上允许"));
}
