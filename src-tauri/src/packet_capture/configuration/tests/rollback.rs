// Rollback: kept in the parent test module to preserve test names and access.

#[test]
fn jp_setup_isolates_the_japanese_app_and_preserves_rollback() {
    let (result, commands, logs) = fake_with_logs(Scenario {
        server: Some(Server::Jp),
        setup: true,
        apex: true,
        ..Default::default()
    });
    assert_eq!(result.unwrap().package_name, "com.aniplex.fategrandorder");
    assert!(commands
        .iter()
        .any(|c| c == "pm path com.aniplex.fategrandorder"));
    assert!(!commands.iter().any(|c| c.contains(PACKAGE)));
    assert!(logs
        .iter()
        .any(|(_, message)| message.contains("仅抓日服 FGO")));
    let install = commands
        .iter()
        .find(|c| c.contains("MASH_CA_INSTALLED"))
        .unwrap();
    assert!(install.contains("pidof com.aniplex.fategrandorder"));
    assert!(!install.contains("__GAME_"));

    for scenario in [
        Scenario {
            missing_game: true,
            ..Default::default()
        },
        Scenario {
            write_failure: true,
            ..Default::default()
        },
        Scenario {
            mismatch: true,
            ..Default::default()
        },
    ] {
        let write_failure = scenario.write_failure || scenario.mismatch;
        let (result, commands) = fake(Scenario {
            server: Some(Server::Jp),
            ..scenario
        });
        let error = result.unwrap_err();
        if write_failure {
            assert!(error.contains("已恢复原配置"));
            assert!(commands.iter().any(|c| c.contains("MASH_CONFIG_RESTORED")));
        } else {
            assert!(error.contains("安装日服 FGO"));
            assert!(!commands.iter().any(|c| c.contains("MASH_CONFIG_WRITTEN")));
        }
    }
}

#[test]
fn first_configuration_uses_reqable_defaults_and_can_restore_an_absent_file() {
    assert!(fake(Scenario {
        absent_config: true,
        ..Default::default()
    })
    .0
    .is_ok());
    let (result, commands) = fake(Scenario {
        absent_config: true,
        write_failure: true,
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("已恢复原配置"));
    assert!(commands
        .iter()
        .any(|s| s.contains("MASH_CONFIG_RESTORED") && s.contains(&format!("test ! -e {CONFIG}"))));
}

#[test]
fn failed_write_restart_or_readback_rolls_back_and_reports_uncertain_recovery() {
    for scenario in [
        Scenario {
            write_failure: true,
            ..Default::default()
        },
        Scenario {
            no_marker: true,
            ..Default::default()
        },
        Scenario {
            launch_failure: true,
            ..Default::default()
        },
        Scenario {
            mismatch: true,
            ..Default::default()
        },
    ] {
        let (result, commands) = fake(scenario);
        assert!(result.unwrap_err().contains("已恢复原配置"));
        assert!(commands.iter().any(|s| s.contains("MASH_CONFIG_RESTORED")));
    }
    let (result, _) = fake(Scenario {
        mismatch: true,
        rollback_failure: true,
        ..Default::default()
    });
    assert!(result.unwrap_err().contains("未能确认回滚"));
}

#[test]
fn stopping_setup_interrupts_onboarding_and_certificate_stages_and_rolls_back_an_applied_write() {
    for scenario in [
        Scenario {
            setup: true,
            cancel_onboarding: true,
            ..Default::default()
        },
        Scenario {
            setup: true,
            cancel_certificate: true,
            ..Default::default()
        },
        Scenario {
            setup: true,
            cancel_write: true,
            ..Default::default()
        },
    ] {
        let wrote = scenario.cancel_write;
        let certificate = scenario.cancel_certificate;
        let (result, commands, logs) = fake_with_logs(scenario);
        assert_eq!(result.unwrap_err(), "环境配置已停止");
        assert!(!logs.iter().any(
            |(level, message)| *level == LogLevel::Warn || message.starts_with("环境配置完成")
        ));
        assert_eq!(
            commands.iter().any(|c| c.contains("MASH_CONFIG_WRITTEN")),
            wrote
        );
        assert_eq!(
            commands.iter().any(|c| c.contains("MASH_CONFIG_RESTORED")),
            wrote
        );
        if wrote {
            let write = commands
                .iter()
                .position(|c| c.contains("MASH_CONFIG_WRITTEN"))
                .unwrap();
            assert!(!commands[write + 1..]
                .iter()
                .any(|c| c.starts_with("am start")));
        } else if !certificate {
            assert!(!commands.iter().any(|c| c.contains("MASH_CA_INSTALLED")));
        }
    }
}

#[test]
fn stopping_setup_preserves_a_warning_if_rollback_cannot_be_confirmed() {
    let (result, commands, logs) = fake_with_logs(Scenario {
        setup: true,
        cancel_write: true,
        rollback_failure: true,
        ..Default::default()
    });
    assert_eq!(result.unwrap_err(), "环境配置已停止");
    assert!(commands
        .iter()
        .any(|command| command.contains("MASH_CONFIG_RESTORED")));
    assert!(logs.iter().any(|(level, message)| *level == LogLevel::Warn
        && message.contains("回滚未完成")
        && message.contains("备份位置")));
    assert!(!logs
        .iter()
        .any(|(_, message)| message.starts_with("环境配置完成")));
}

#[test]
fn stopping_apex_setup_preserves_the_certificate_rollback_warning() {
    let (result, _, logs) = fake_with_logs(Scenario {
        setup: true,
        apex: true,
        cancel_certificate: true,
        certificate_rollback_failure: true,
        ..Default::default()
    });
    assert_eq!(result.unwrap_err(), "环境配置已停止");
    assert!(logs.iter().any(|(level, message)| *level == LogLevel::Warn
        && message.contains("未能确认回滚")
        && message.contains("/data/local/tmp/mash-capture-ca-test")));
    assert!(!logs
        .iter()
        .any(|(_, message)| message.starts_with("环境配置完成")));
}

#[test]
fn pip_failure_is_an_advisory_and_does_not_roll_back_the_capture_configuration() {
    for scenario in [
        Scenario {
            pip_write_failure: true,
            ..Default::default()
        },
        Scenario {
            pip_unconfirmed: true,
            ..Default::default()
        },
    ] {
        let (result, commands) = fake(scenario);
        let result = result.unwrap();
        assert!(result
            .warnings
            .iter()
            .any(|warning| warning.contains("画中画")));
        assert!(!commands
            .iter()
            .any(|command| command.contains("MASH_CONFIG_RESTORED")));
    }
}
