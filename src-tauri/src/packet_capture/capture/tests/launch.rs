// Launch: kept in the parent test module to preserve test names and access.

#[test]
fn active_capture_opens_the_pinned_cn_channel_or_jp_client() {
    for (server, package) in [
        (Server::Cn, "com.bilibili.fatego"),
        (Server::Cn, "com.bilibili.fgo.mi"),
        (Server::Jp, "com.aniplex.fategrandorder"),
    ] {
        for already_active in [false, true] {
            let (result, commands, _) = fake(Scenario {
                server: Some(server),
                package: Some(package),
                already_active,
                ..Default::default()
            });
            assert!(result.is_ok());
            let launch = game_launch_command(package);
            assert_eq!(
                commands
                    .iter()
                    .filter(|command| *command == &launch)
                    .count(),
                1
            );
            let vpn = commands
                .iter()
                .position(|command| command == "shell dumpsys connectivity")
                .unwrap();
            let game = commands
                .iter()
                .position(|command| command == &launch)
                .unwrap();
            assert!(vpn < game);
        }
    }
}

#[test]
fn game_launch_failure_is_kept_for_the_waiting_message_and_preserves_capture() {
    for scenario in [
        Scenario {
            game_launch_error: true,
            ..Default::default()
        },
        Scenario {
            game_launch_unconfirmed: true,
            ..Default::default()
        },
    ] {
        let (result, _, requests) = fake(scenario);
        let result = result.unwrap();
        assert!(result.game_launch_error().is_some());
        assert!(!result
            .warnings
            .iter()
            .any(|warning| warning.contains("自动打开游戏失败")));
        assert!(!requests.contains(&Request::Stop));
        let store = response::ResponseStore::default();
        result.begin_response_watch(&store, None);
        assert!(store.ensure_client_selection_allowed().is_err());
    }
}

#[test]
fn unsuccessful_or_cancelled_starts_do_not_open_the_game() {
    for scenario in [
        Scenario {
            never_active: true,
            ..Default::default()
        },
        Scenario {
            auth_failure: true,
            ..Default::default()
        },
        Scenario {
            excluded_vpn: true,
            ..Default::default()
        },
        Scenario {
            cancel_before_game_launch: true,
            ..Default::default()
        },
    ] {
        let (result, commands, _) = fake(scenario);
        assert!(result.is_err());
        assert!(!commands
            .iter()
            .any(|command| command == &game_launch_command(target::package(Server::Cn))));
    }
}

#[test]
fn launcher_resolution_uses_the_selected_component_and_retains_failure_details() {
    let package = "com.bilibili.fatego";
    let mut commands = Vec::new();
    launch_game(
        package,
        &mut |command| {
            commands.push(command.to_string());
            if command.starts_with("cmd package resolve-activity") {
                Ok(
                b"priority=0 preferredOrder=0 match=0x108000\ncom.bilibili.fatego/.EmptyClass\n"
                    .to_vec(),
            )
            } else {
                assert_eq!(
                    command,
                    "am start -W --user 0 -n 'com.bilibili.fatego/.EmptyClass'"
                );
                Ok(
                b"Starting: Intent { cmp=com.bilibili.fatego/.EmptyClass }\nStatus: ok\nComplete\n"
                    .to_vec(),
            )
            }
        },
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(commands.len(), 2);
    for resolved in ["No activity found", "other.app/.Entry"] {
        let mut calls = 0;
        let error = launch_game(
            package,
            &mut |_| {
                calls += 1;
                Ok(resolved.as_bytes().to_vec())
            },
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(error.contains(resolved));
    }
    let error = launch_game(
        package,
        &mut |command| {
            Ok(if command.starts_with("cmd package resolve-activity") {
                b"com.bilibili.fatego/.EmptyClass\n".to_vec()
            } else {
                b"Error: Activity not started, unable to resolve Intent".to_vec()
            })
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert!(error.contains("unable to resolve Intent"));
}
