// Fixtures: kept in the parent test module to preserve test names and access.

const PACKAGE: &str = "com.bilibili.fatego";

fn original() -> Value {
    serde_json::json!({
        "androidApps": ["other.app"], "androidAppsBypass": true,
        "vpnMode": false, "hostMode": true, "autoCapture": true,
        "proxyPort": 9123, "enhancedMode": {"isEnabled": false, "socksProxy": true},
        "futureSetting": {"text": "a'b\n$(touch /should-never-run)", "values": [1, 2]}
    })
}

#[derive(Default)]
struct Scenario {
    package: Option<&'static str>,
    server: Option<Server>,
    setup: bool,
    apex: bool,
    certificate_rollback_failure: bool,
    offline_after_install: bool,
    old_version: bool,
    version: Option<&'static str>,
    missing_game: bool,
    no_root: bool,
    requires_adb_root: bool,
    invalid_config: bool,
    write_failure: bool,
    no_marker: bool,
    launch_failure: bool,
    mismatch: bool,
    pip_write_failure: bool,
    pip_unconfirmed: bool,
    rollback_failure: bool,
    stop_disconnect: bool,
    absent_config: bool,
    cancel_onboarding: bool,
    cancel_certificate: bool,
    cancel_write: bool,
}

fn fake(scenario: Scenario) -> (Result<CaptureConfiguration, String>, Vec<String>) {
    let (result, commands, _) = fake_with_logs(scenario);
    (result, commands)
}

fn fake_with_logs(
    scenario: Scenario,
) -> (
    Result<CaptureConfiguration, String>,
    Vec<String>,
    Vec<(LogLevel, String)>,
) {
    let server = scenario.server.unwrap_or(Server::Cn);
    let package = scenario.package.unwrap_or(target::package(server));
    let cancellation = OperationCancellation::default();
    let mut logs = Vec::new();
    let mut commands = Vec::new();
    let mut written = false;
    let mut pip_disabled = false;
    let mut reads = 0;
    let mut disconnected = false;
    let mut device_reads = 0;
    let mut root_ready = !scenario.requires_adb_root;
    let mut prepare = |selected: Option<&str>, run: &mut AdbCommand<'_>| {
        if scenario.setup {
            super::super::setup_controlled_using(
                server,
                package,
                selected,
                run,
                &mut |level, message| logs.push((level, message.into())),
                &cancellation,
            )
        } else {
            configure_controlled_using(server, package, selected, run, &cancellation)
        }
    };
    let result = prepare(Some("test-device"), &mut |args| {
        if args == ["devices", "-l"] {
            device_reads += 1;
            if scenario.offline_after_install && device_reads > 1 {
                return Ok(b"List of devices attached\nother-device device\n".to_vec());
            }
            return Ok(b"List of devices attached\ntest-device device\n".to_vec());
        }
        if args == ["-s", "test-device", "wait-for-device"] {
            commands.push("wait-for-device".into());
            return Ok(Vec::new());
        }
        if args == ["-s", "test-device", "root"] {
            commands.push("adb root".into());
            root_ready = !scenario.no_root;
            return Ok(if root_ready {
                b"restarting adbd as root\n".to_vec()
            } else {
                b"adbd cannot run as root in production builds\n".to_vec()
            });
        }
        assert_eq!(&args[..3], &["-s", "test-device", "shell"]);
        let command = args[3];
        commands.push(command.into());
        if command.contains("uiautomator dump") {
            if scenario.cancel_onboarding {
                cancellation.cancel();
                return Ok(include_bytes!(
                    "../../../../tests/fixtures/packet-capture/reqable-license-zh-cn.xml"
                )
                .to_vec());
            }
            return Ok(br#"<hierarchy><node package="com.reqable.android" content-desc="Reqable" /></hierarchy>"#.to_vec());
        }
        if command == "getprop ro.build.version.sdk" {
            return Ok(if scenario.apex { b"34" } else { b"33" }.to_vec());
        }
        if command.contains(
            "head -c 65537 /data/user/0/com.reqable.android/files/certificate/reqable-root.crt",
        ) {
            return Ok(encoded_shell_output(include_bytes!(
                "../../../../tests/fixtures/packet-capture/ca.pem"
            )));
        }
        if command.contains("head -c 65537") && command.contains("/certificate/") {
            return Err("No such file".into());
        }
        if command.contains("MASH_CA_INSTALLED") {
            if scenario.cancel_certificate {
                cancellation.cancel();
            }
            if scenario.certificate_rollback_failure {
                return Err("证书安装失败，未能确认回滚，保留备份：/data/local/tmp/mash-capture-ca-test；请重启设备后重试".into());
            }
            return Ok(b"MASH_CA_INSTALLED".to_vec());
        }
        if command.starts_with("pm path") {
            if command.ends_with(package) && scenario.missing_game {
                return Ok(Vec::new());
            }
            return Ok(b"package:/data/app/example/base.apk\n".to_vec());
        }
        if command.starts_with("dumpsys package") {
            let version = if scenario.old_version {
                "3.2.5"
            } else {
                scenario.version.unwrap_or("3.3.5")
            };
            return Ok(format!("versionName={version}\n").into_bytes());
        }
        if command.contains("id -u") {
            return if scenario.no_root || !root_ready {
                Err("denied".into())
            } else {
                Ok(b"0\n".to_vec())
            };
        }
        if command.contains("head -c") {
            reads += 1;
            if scenario.absent_config {
                return if reads <= 2 {
                    Ok(encoded_shell_output(b"MASH_CONFIG_ABSENT\n"))
                } else {
                    Ok(encoded_shell_output(
                        &serde_json::to_vec(&game_config(package, serde_json::json!({}))).unwrap(),
                    ))
                };
            }
            if scenario.invalid_config {
                return Ok(encoded_shell_output(b"[]"));
            }
            let value = if reads > 2 && written && !scenario.mismatch {
                game_config(package, original())
            } else {
                original()
            };
            return Ok(encoded_shell_output(&serde_json::to_vec(&value).unwrap()));
        }
        if command.contains("cmd appops get --user 0 com.reqable.android PICTURE_IN_PICTURE") {
            return Ok(if pip_disabled && !scenario.pip_unconfirmed {
                "PICTURE_IN_PICTURE: ignore"
            } else {
                "PICTURE_IN_PICTURE: allow"
            }
            .as_bytes()
            .to_vec());
        }
        if command.contains("cmd appops set --user 0 com.reqable.android PICTURE_IN_PICTURE ignore")
        {
            if scenario.pip_write_failure {
                return Err("denied".into());
            }
            pip_disabled = true;
            return Ok(Vec::new());
        }
        if command == "am force-stop com.reqable.android" {
            if scenario.stop_disconnect && !disconnected {
                disconnected = true;
                return Err("device offline".into());
            }
            return Ok(Vec::new());
        }
        if command.contains("MASH_CONFIG_WRITTEN") {
            if scenario.absent_config {
                assert!(command.contains("test ! -e \"$p\""));
                assert!(command.contains("chown"));
            } else {
                assert!(command.contains(&hash(&serde_json::to_vec(&original()).unwrap())));
                assert!(command.contains(&hash(
                    &serde_json::to_vec(&game_config(package, original())).unwrap()
                )));
                assert!(command.contains("cp -p"));
            }
            assert!(command.contains("mv -f"));
            assert!(command.contains("pidof com.reqable.android"));
            written = true;
            if scenario.cancel_write {
                cancellation.cancel();
            }
            return if scenario.write_failure {
                Err("failed".into())
            } else if scenario.no_marker {
                Ok(Vec::new())
            } else {
                Ok(b"MASH_CONFIG_WRITTEN\n".to_vec())
            };
        }
        if command.starts_with("am start") {
            return Ok(if scenario.launch_failure {
                b"Error: Activity not started\n".to_vec()
            } else {
                b"Status: ok\nActivity: com.reqable.android/.MainActivity\n".to_vec()
            });
        }
        if command.contains("MASH_CONFIG_RESTORED") {
            return if scenario.rollback_failure {
                Err("denied".into())
            } else {
                Ok(b"MASH_CONFIG_RESTORED\n".to_vec())
            };
        }
        if command.contains("rm -f") {
            return Ok(Vec::new());
        }
        panic!("unexpected command: {command}");
    });
    (result, commands, logs)
}
