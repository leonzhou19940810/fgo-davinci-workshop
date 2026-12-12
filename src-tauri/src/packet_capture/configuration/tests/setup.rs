// Setup: kept in the parent test module to preserve test names and access.

#[test]
fn combined_setup_installs_before_configuring_and_keeps_the_original_device_pinned() {
    let (result, commands) = fake(Scenario {
        setup: true,
        ..Default::default()
    });
    assert_eq!(
        result.unwrap().message,
        "环境配置完成，请点击开始按钮（设备重启后可能需要重新配置）"
    );
    let install = commands
        .iter()
        .position(|c| c.contains("MASH_CA_INSTALLED"))
        .unwrap();
    let configure = commands
        .iter()
        .position(|c| c.contains("MASH_CONFIG_WRITTEN"))
        .unwrap();
    assert!(install < configure);
    let (result, commands) = fake(Scenario {
        setup: true,
        offline_after_install: true,
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("所选 ADB 设备不在线"));
    assert!(!commands.iter().any(|c| c.contains("MASH_CONFIG_WRITTEN")));
    let (result, commands) = fake(Scenario {
        setup: true,
        no_root: true,
        ..Default::default()
    });
    assert!(result.is_err());
    assert!(!commands.iter().any(|c| c.contains("MASH_CONFIG_WRITTEN")));
}

#[test]
fn setup_prepares_adb_root_before_installing_the_certificate_and_configuring_reqable() {
    let (result, commands, logs) = fake_with_logs(Scenario {
        setup: true,
        requires_adb_root: true,
        ..Default::default()
    });
    assert!(result.is_ok());
    let root = commands
        .iter()
        .position(|command| command == "adb root")
        .unwrap();
    assert_eq!(commands[root + 1], "wait-for-device");
    assert!(commands[root + 2].contains("id -u"));
    let install = commands
        .iter()
        .position(|command| command.contains("MASH_CA_INSTALLED"))
        .unwrap();
    assert!(root + 2 < install);
    assert!(logs
        .iter()
        .any(|(_, message)| message.contains("正在尝试 adb root")));
    assert!(logs
        .iter()
        .any(|(_, message)| message == "设备 root 权限已确认"));
}

#[test]
fn setup_logs_each_stage_and_reports_failures_without_claiming_success() {
    let (result, _, logs) = fake_with_logs(Scenario {
        setup: true,
        ..Default::default()
    });
    assert!(result.is_ok());
    assert_eq!(logs.len(), 8);
    assert!(logs.iter().all(|(level, _)| *level == LogLevel::Info));
    assert_eq!(logs[0].1, "开始抓包环境配置");
    assert!(logs[1].1.contains("正在检查设备 root 权限"));
    assert_eq!(logs[2].1, "设备 root 权限已确认");
    assert!(logs[3].1.contains("安装并验证系统证书"));
    assert!(logs[4].1.contains("设备 test-device：证书已安装"));
    assert!(logs[5].1.contains("正在配置 Reqable"));
    assert_eq!(logs[6].1, "已关闭并验证 Reqable 的系统画中画权限");
    assert_eq!(
        logs[7].1,
        "环境配置完成，请点击开始按钮（设备重启后可能需要重新配置）"
    );
    for scenario in [
        Scenario {
            setup: true,
            no_root: true,
            ..Default::default()
        },
        Scenario {
            setup: true,
            offline_after_install: true,
            ..Default::default()
        },
        Scenario {
            setup: true,
            write_failure: true,
            ..Default::default()
        },
    ] {
        let (result, _, logs) = fake_with_logs(scenario);
        let error = result.unwrap_err();
        assert_eq!(
            logs.last().unwrap(),
            &(LogLevel::Warn, format!("抓包环境配置失败：{error}"))
        );
        assert!(!logs
            .iter()
            .any(|(_, message)| message.starts_with("环境配置完成")));
        if error.contains("无法取得 root") {
            assert!(!logs
                .iter()
                .any(|(_, message)| message.contains("正在配置 Reqable")));
        }
    }
}
