// Fixtures: kept in the parent test module to preserve test names and access.

fn vpn(ranges: &str) -> Vec<u8> {
    format!("NetworkAgentInfo{{ ni{{VPN CONNECTED extra: }} nc{{ Uids: <{{{ranges}}}> OwnerUid: 10082 }} }}").into_bytes()
}

#[derive(Default)]
struct Scenario {
    package: Option<&'static str>,
    configured_package: Option<&'static str>,
    server: Option<Server>,
    configured_server: Option<Server>,
    missing_game: bool,
    auth_failure: bool,
    auth_cancel: bool,
    version: Option<&'static str>,
    app_id_field: bool,
    unconfigured: bool,
    pip_allowed: bool,
    pip_set_failure: bool,
    pip_unconfirmed: bool,
    pip_read_failure: bool,
    legacy_pip_key: bool,
    already_active: bool,
    missing_ca: bool,
    no_root: bool,
    invisible_on_restart: bool,
    mount_failed: bool,
    cancel_ca_upload: bool,
    ca_cleanup_failed: bool,
    vpn_unknown: bool,
    vpn_allowed: bool,
    never_active: bool,
    unavailable: bool,
    api_error: Option<&'static str>,
    wide_vpn: bool,
    excluded_vpn: bool,
    unknown_vpn: bool,
    post_failed: bool,
    status_disconnect: bool,
    stop_failed: bool,
    force_stop_failed: bool,
    baseline_failed: bool,
    cancel_after_start: bool,
    cancel_during_baseline: bool,
    cancel_while_waiting: bool,
    game_launch_error: bool,
    game_launch_unconfirmed: bool,
    cancel_before_game_launch: bool,
    cancel_during_game_launch: bool,
    preserve_game: bool,
}

fn fake(s: Scenario) -> (Result<CaptureStarted, StartCaptureError>, Vec<String>, Vec<Request>) {
    fake_with_cancellation(s, &OperationCancellation::default())
}

fn fake_with_cancellation(
    s: Scenario,
    cancellation: &OperationCancellation,
) -> (Result<CaptureStarted, StartCaptureError>, Vec<String>, Vec<Request>) {
    fake_with_debug(s, cancellation, &mut |_| {})
}

fn fake_with_debug(
    s: Scenario,
    cancellation: &OperationCancellation,
    debug: &mut dyn FnMut(&str),
) -> (Result<CaptureStarted, StartCaptureError>, Vec<String>, Vec<Request>) {
    let server = s.server.unwrap_or(Server::Cn);
    let package = s.package.unwrap_or(target::package(server));
    let mut commands = Vec::new();
    let mut requests = Vec::new();
    let mut started = s.already_active;
    let mut mounted = false;
    let mut partial_script = None;
    let mut stopped = false;
    let mut disconnected = false;
    let mut pip_disabled = !s.pip_allowed;
    let prepared = std::cell::Cell::new(false);
    let active_confirmed = std::cell::Cell::new(false);
    let result = start_controlled_using(
        server,
        package,
        Some("device"),
        !s.preserve_game,
        &mut |args| {
            if args == ["devices", "-l"] {
                return Ok(b"List of devices attached\ndevice device\n".to_vec());
            }
            assert_eq!(&args[..2], &["-s", "device"]);
            let command = args[2..].join(" ");
            commands.push(command.clone());
            match command.as_str() {
                "shell dumpsys package com.reqable.android" => Ok(format!(
                    "userId=10082\nversionName={}\n",
                    s.version.unwrap_or("3.3.5")
                )
                .into_bytes()),
                _ if command == format!("shell dumpsys package {package}") => {
                    Ok(if s.missing_game {
                        Vec::new()
                    } else if s.app_id_field {
                        b"appId=10081\r\n".to_vec()
                    } else {
                        b"userId=10081\n".to_vec()
                    })
                }
                "shell am start -W -n com.reqable.android/.MainActivity" => {
                    Ok(b"Status: ok\n".to_vec())
                }
                _ if command == format!("shell cmd package resolve-activity --brief --user 0 -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -p {package}") => {
                    assert!(prepared.get());
                    assert!(active_confirmed.get());
                    Ok(format!("priority=0 preferredOrder=0 match=0x108000\n{package}/.Entry\n").into_bytes())
                }
                _ if command == game_launch_command(package) => {
                    assert!(prepared.get(), "capture baseline must precede game launch");
                    assert!(
                        active_confirmed.get(),
                        "capture must be active before game launch"
                    );
                    if s.cancel_during_game_launch {
                        cancellation.cancel();
                    }
                    if s.game_launch_error {
                        Err("device temporarily offline".into())
                    } else if s.game_launch_unconfirmed {
                        Ok(b"Error: Activity not started\n".to_vec())
                    } else {
                        Ok(b"Status: ok\n".to_vec())
                    }
                }
                "forward tcp:0 tcp:9016" => Ok(b"41001\n".to_vec()),
                "forward --remove tcp:41001"
                | "forward tcp:41001 tcp:9016"
                | "wait-for-device" => Ok(Vec::new()),
                "shell am force-stop com.reqable.android" => {
                    if s.force_stop_failed {
                        Err("adb disconnected".into())
                    } else {
                        Ok(Vec::new())
                    }
                }
                "shell dumpsys connectivity" if s.unknown_vpn => {
                    Ok(b"unknown dump format".to_vec())
                }
                "shell dumpsys connectivity" => {
                    if s.cancel_before_game_launch {
                        cancellation.cancel();
                    }
                    Ok(vpn(if s.excluded_vpn {
                        "10080"
                    } else if s.wide_vpn {
                        "0-99999"
                    } else {
                        "10081-10081, 20081-20081"
                    }))
                }
                _ if command
                    .contains("cmd appops get --user 0 com.reqable.android PICTURE_IN_PICTURE") =>
                {
                    if s.pip_read_failure {
                        return Err("disconnected".into());
                    }
                    Ok(if pip_disabled && !s.pip_unconfirmed {
                        "PICTURE_IN_PICTURE: ignore"
                    } else {
                        "PICTURE_IN_PICTURE: allow"
                    }
                    .as_bytes()
                    .to_vec())
                }
                _ if command.contains(
                    "cmd appops set --user 0 com.reqable.android PICTURE_IN_PICTURE ignore",
                ) =>
                {
                    if s.pip_set_failure {
                        return Err("denied".into());
                    }
                    pip_disabled = true;
                    Ok(Vec::new())
                }
                "shell getprop ro.build.version.sdk" => Ok(b"33".to_vec()),
                "shell appops get com.reqable.android ACTIVATE_VPN" if s.vpn_unknown => Err("timeout".into()),
                "shell appops get com.reqable.android ACTIVATE_VPN" => Ok(if s.vpn_allowed {
                    b"ACTIVATE_VPN: allow; time=+9s".to_vec()
                } else { b"ACTIVATE_VPN: deny".to_vec() }),
                _ if command.contains("head -c 65537") && command.contains(".crt") =>
                    Ok(encoded_shell_output(include_bytes!("../../../../tests/fixtures/packet-capture/ca.pem"))),
                _ if command.contains("check_dir()") => Ok(if s.missing_ca && (!mounted || s.invisible_on_restart) {
                    b"MASH_CA_MISSING".to_vec()
                } else { b"MASH_CA_PRESENT".to_vec() }),
                _ if command.contains("MASH_CA_INSTALLED") && s.cancel_ca_upload => {
                    assert!(command.starts_with("shell su -c "));
                    Err("exit status: 1".into())
                }
                _ if command.contains("MASH_CA_INSTALLED") => if s.mount_failed {
                    Err("挂载失败".into())
                } else { mounted = true; Ok(b"MASH_CA_INSTALLED".to_vec()) },
                _ if command.contains("id -u") => Ok(if s.no_root || (s.cancel_ca_upload && !command.starts_with("shell su -c ")) {
                    b"2000".to_vec()
                } else { b"0\n".to_vec() }),
                _ if s.cancel_ca_upload && command.starts_with("shell umask 077;") => {
                    partial_script = Some(command.split_whitespace().last().unwrap().to_owned());
                    Ok(Vec::new())
                }
                _ if s.cancel_ca_upload && command.contains("base64 -d >>") => {
                    assert!(command.ends_with(partial_script.as_ref().unwrap()));
                    assert!(!cancellation.is_cancelled(), "upload continued after stop");
                    cancellation.cancel();
                    Ok(Vec::new())
                }
                _ if s.cancel_ca_upload && command.starts_with("shell f=") => {
                    assert!(cancellation.is_cancelled());
                    let path = partial_script.as_ref().unwrap();
                    assert_eq!(command, format!(r#"shell f={path};rm -f "$f""#));
                    if s.ca_cleanup_failed {
                        return Err("device offline".into());
                    }
                    partial_script = None;
                    Ok(Vec::new())
                }
                _ if command.contains("head -c") => {
                    let mut config = serde_json::json!({
                    "androidApps": if s.unconfigured { vec!["other.app"] } else { vec![s.configured_package.unwrap_or_else(|| s.configured_server.map(target::package).unwrap_or(package))] },
                    "androidAppsBypass": false, "vpnMode": true, "hostMode": false, "autoCapture": false,
                    });
                    if s.legacy_pip_key {
                        config["pipMode"] = serde_json::json!(true);
                    }
                    Ok(encoded_shell_output(&serde_json::to_vec(&config).unwrap()))
                }
                _ => panic!("unexpected command: {command}"),
            }
        },
        &mut |serial, port, version| {
            assert_eq!(serial, "device");
            assert_eq!(port, 41001);
            assert_eq!(version, s.version.unwrap_or("3.3.5"));
            if s.auth_cancel {
                cancellation.cancel();
            }
            if s.auth_failure {
                Err("等待 API key 超时".into())
            } else {
                Ok(())
            }
        },
        &mut |port, request| {
            assert_eq!(port, 41001);
            requests.push(request);
            if s.cancel_while_waiting {
                cancellation.cancel();
                return Err("waiting for API".into());
            }
            if s.unavailable {
                return Err("unavailable".into());
            }
            if let Some(error) = s.api_error {
                return Err(error.into());
            }
            match request {
                Request::Status => {
                    if s.status_disconnect && started && !disconnected {
                        disconnected = true;
                        return Err("connection reset".into());
                    }
                    let active =
                        (started && !s.never_active && !stopped) || (s.stop_failed && stopped);
                    if active {
                        active_confirmed.set(true);
                    }
                    Ok(Some(active))
                }
                Request::Start => {
                    if s.cancel_after_start {
                        cancellation.cancel();
                    }
                    assert!(
                        prepared.get(),
                        "old response baseline must be captured before Start"
                    );
                    started = true;
                    if s.post_failed {
                        Err("connection reset after POST".into())
                    } else {
                        Ok(None)
                    }
                }
                Request::Stop => {
                    stopped = true;
                    Ok(None)
                }
            }
        },
        &mut |_| {
            if s.cancel_during_baseline {
                cancellation.cancel();
            }
            if s.baseline_failed {
                return Err("baseline unavailable".into());
            }
            prepared.set(true);
            Ok(HashSet::from(["previous-response".into()]).into())
        },
        &mut || {},
        cancellation,
        debug,
    );
    assert_eq!(partial_script.is_some(), s.ca_cleanup_failed);
    (result, commands, requests)
}

fn game_launch_command(package: &str) -> String {
    format!("shell am start -W --user 0 -n '{package}/.Entry'")
}
