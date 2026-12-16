// Cancellation: kept in the parent test module to preserve test names and access.

#[test]
fn cancelled_ca_remount_only_cleans_its_partial_script_and_warns_on_cleanup_failure() {
    for ca_cleanup_failed in [false, true] {
        let mut logs = Vec::new();
        let (result, commands, requests) = fake_with_debug(
            Scenario {
                missing_ca: true,
                cancel_ca_upload: true,
                ca_cleanup_failed,
                ..Default::default()
            },
            &OperationCancellation::default(),
            &mut |message| logs.push(message.to_owned()),
        );
        let error = result.unwrap_err();
        assert!(error.contains("操作已停止"), "{error}");
        assert!(!error.contains("device offline"));
        assert!(requests.is_empty());
        let chunk = commands
            .iter()
            .position(|c| c.contains("base64 -d >>"))
            .unwrap();
        assert_eq!(commands.len(), chunk + 2);
        assert!(commands[chunk + 1].contains(r#"rm -f "$f""#));
        assert_eq!(
            logs.iter().any(
                |line| line.contains("清理临时证书脚本失败") && line.contains("device offline")
            ),
            ca_cleanup_failed
        );
    }
}

#[test]
fn preserving_game_does_not_bypass_vpn_scope_or_cancellation_cleanup() {
    for scenario in [
        Scenario {
            preserve_game: true,
            excluded_vpn: true,
            ..Default::default()
        },
        Scenario {
            preserve_game: true,
            cancel_after_start: true,
            ..Default::default()
        },
    ] {
        let cancelled = scenario.cancel_after_start;
        let cancellation = OperationCancellation::default();
        let (result, commands, requests) = fake_with_cancellation(scenario, &cancellation);
        assert!(result.is_err());
        assert!(requests.contains(&Request::Start));
        if cancelled {
            // The stop worker takes this bound device after startup yields its
            // lease; startup must not race it with a second stop request.
            assert!(cancellation.is_cancelled());
            assert_eq!(cancellation.device().as_deref(), Some("device"));
        } else {
            assert!(requests.contains(&Request::Stop));
        }
        assert_eq!(commands.last().unwrap(), "forward --remove tcp:41001");
        assert!(!commands
            .iter()
            .any(|command| command.contains("resolve-activity")));
    }
}

#[test]
fn api_key_failure_or_cancel_never_starts_capture_and_removes_the_forward() {
    for scenario in [
        Scenario {
            version: Some("3.3.9"),
            auth_failure: true,
            ..Default::default()
        },
        Scenario {
            version: Some("3.3.10"),
            auth_cancel: true,
            ..Default::default()
        },
    ] {
        let (result, commands, requests) = fake(scenario);
        assert!(result.is_err());
        assert!(requests.is_empty());
        assert_eq!(commands.last().unwrap(), "forward --remove tcp:41001");
    }
}

#[test]
fn stopping_startup_interrupts_api_waits_and_baseline_and_prevents_late_confirmation() {
    for scenario in [
        Scenario {
            cancel_while_waiting: true,
            ..Default::default()
        },
        Scenario {
            cancel_during_baseline: true,
            ..Default::default()
        },
        Scenario {
            cancel_after_start: true,
            ..Default::default()
        },
    ] {
        let posted = scenario.cancel_after_start;
        let cancellation = OperationCancellation::default();
        let (result, commands, requests) = fake_with_cancellation(scenario, &cancellation);
        assert!(result.is_err());
        assert!(cancellation.is_cancelled());
        assert_eq!(cancellation.device().as_deref(), Some("device"));
        assert_eq!(requests.contains(&Request::Start), posted);
        assert!(!commands.iter().any(|c| c == "shell dumpsys connectivity"));
        assert_eq!(commands.last().unwrap(), "forward --remove tcp:41001");
        if posted {
            assert_eq!(requests.last(), Some(&Request::Start));
        }
    }
}

#[test]
fn cancelling_during_game_launch_does_not_start_response_watching() {
    let (result, _, _) = fake(Scenario {
        cancel_during_game_launch: true,
        ..Default::default()
    });
    assert_eq!(result.unwrap_err(), "抓包启动已停止");
}
