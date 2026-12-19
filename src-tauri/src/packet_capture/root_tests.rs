use super::*;

#[test]
fn existing_root_or_su_is_reused_without_restarting_adb() {
    for prefix in [
        "",
        "su -c",
        "su 0 sh -c",
        "/system/xbin/bstk/su -c",
        "su root sh -c",
        "/system/xbin/su -c",
        "/sbin/su -c",
    ] {
        let mut commands = Vec::new();
        let root = prepare_root_using(
            "chosen",
            &mut |args| {
                assert_eq!(&args[..3], &["-s", "chosen", "shell"]);
                commands.push(args[3].to_string());
                Ok(if args[3] == root_shell(prefix, "id -u") {
                    b"0\r\n".as_slice()
                } else {
                    b"2000"
                }
                .to_vec())
            },
            &mut |_, _| {},
            &OperationCancellation::default(),
        )
        .unwrap();
        assert_eq!(root, prefix);
        assert!(!commands.is_empty());
    }
}

#[test]
fn adb_root_reconnects_the_same_device_and_requires_a_verified_uid_even_if_the_reply_is_lost() {
    for lost_reply in [false, true] {
        let mut requested = false;
        let mut reconnected = false;
        let mut commands = Vec::new();
        let mut logs = Vec::new();
        let root = prepare_root_using(
            "chosen",
            &mut |args| {
                assert_eq!(&args[..2], &["-s", "chosen"]);
                commands.push(args[2].to_string());
                match args[2] {
                    "root" => {
                        requested = true;
                        if lost_reply {
                            Err("connection reset".into())
                        } else {
                            Ok(b"restarting adbd as root\n".to_vec())
                        }
                    }
                    "wait-for-device" => {
                        assert!(requested);
                        reconnected = true;
                        Ok(Vec::new())
                    }
                    "shell" => {
                        if requested {
                            assert!(reconnected);
                        }
                        Ok(if reconnected {
                            b"0".as_slice()
                        } else {
                            b"2000"
                        }
                        .to_vec())
                    }
                    _ => panic!("must never select a different device"),
                }
            },
            &mut |_, message| logs.push(message.to_string()),
            &OperationCancellation::default(),
        )
        .unwrap();
        assert_eq!(root, "");
        assert_eq!(
            commands.iter().filter(|command| *command == "root").count(),
            1
        );
        assert!(commands.ends_with(&["root".into(), "wait-for-device".into(), "shell".into()]));
        assert_eq!(logs.last().unwrap(), "设备 root 权限已确认");
    }
}

#[test]
fn a_successful_root_command_is_not_enough_when_the_uid_stays_unprivileged() {
    let mut verified = false;
    let error = prepare_root_using(
        "chosen",
        &mut |args| {
            assert_eq!(&args[..2], &["-s", "chosen"]);
            Ok(match args[2] {
                "shell" => b"2000".to_vec(),
                "root" => b"adbd cannot run as root in production builds".to_vec(),
                "wait-for-device" => Vec::new(),
                _ => panic!(),
            })
        },
        &mut |_, message| verified |= message == "设备 root 权限已确认",
        &OperationCancellation::default(),
    )
    .unwrap_err();
    assert!(error.contains("无法取得 root 权限"));
    for hint in [
        "MuMu",
        "开发者选项",
        "Root 权限",
        "可写系统盘",
        "重启模拟器",
    ] {
        assert!(error.contains(hint));
    }
    assert!(error.contains("雷电模拟器请在 设置 → 其他设置 → ROOT 权限 中开启并重启模拟器"));
    assert!(error.contains("adbd cannot run as root"));
    assert!(!verified);
}

#[test]
fn reconnect_failure_stops_before_verification_or_installation() {
    let mut commands = Vec::new();
    let error = prepare_root_using(
        "chosen",
        &mut |args| {
            commands.push(args[2].to_string());
            match args[2] {
                "shell" => Ok(b"2000".to_vec()),
                "root" => Ok(Vec::new()),
                "wait-for-device" => Err("timeout".into()),
                _ => panic!(),
            }
        },
        &mut |_, _| {},
        &OperationCancellation::default(),
    )
    .unwrap_err();
    assert!(error.contains("设备 chosen 重新连接失败"));
    assert!(error.contains("timeout"));
    assert_eq!(commands.last().unwrap(), "wait-for-device");
}

#[test]
fn cancellation_before_or_during_root_preparation_prevents_followup_commands() {
    for cancel_at in ["before", "root", "wait-for-device"] {
        let cancellation = OperationCancellation::default();
        if cancel_at == "before" {
            cancellation.cancel();
        }
        let mut commands = Vec::new();
        let result = prepare_root_using(
            "chosen",
            &mut |args| {
                assert!(!cancellation.is_cancelled());
                commands.push(args[2].to_string());
                if args[2] == cancel_at {
                    cancellation.cancel();
                }
                Ok(if args[2] == "shell" {
                    b"2000".to_vec()
                } else {
                    Vec::new()
                })
            },
            &mut |_, _| {},
            &cancellation,
        );
        assert!(result.is_err());
        if cancel_at == "before" {
            assert!(commands.is_empty());
        } else {
            assert_eq!(commands.last().unwrap(), cancel_at);
        }
    }
}

#[test]
fn root_requires_an_unambiguous_zero_uid_even_with_an_emulator_notice() {
    let root = find_root(&mut |command| {
        if command == "su -c 'id -u'" {
            Ok(b"Warning: emulator shell\r\n  0\r\n".to_vec())
        } else {
            Ok(b"2000".to_vec())
        }
    });
    assert_eq!(root, Ok("su -c"));
    for output in [
        "",
        "uid=0",
        "warning: 0",
        "0\n2000",
        "2000\n0",
        "0\npermission denied",
        "00",
    ] {
        assert!(
            find_root(&mut |_| Ok(output.as_bytes().to_vec())).is_err(),
            "{output}"
        );
    }
    assert!(find_root(&mut |_| Err("0".into())).is_err());
}

#[test]
fn tcp_root_reconnects_only_the_original_endpoint_and_rechecks_a_restarting_shell() {
    const SERIAL: &str = "127.0.0.1:16384";
    let mut restarts = 0;
    let mut connections = 0;
    let root = prepare_root_using(
        SERIAL,
        &mut |args| match args {
            ["-s", SERIAL, "root"] => {
                restarts += 1;
                Err("connection reset".into())
            }
            ["connect", SERIAL] => {
                assert_eq!(restarts, 1);
                connections += 1;
                Ok(b"connected".to_vec())
            }
            ["-s", SERIAL, "get-state"] if connections == 1 => Err("device offline".into()),
            ["-s", SERIAL, "get-state"] => Ok(b"device\r\n".to_vec()),
            ["-s", SERIAL, "shell", script] => {
                assert!(script.contains("id -u"));
                match connections {
                    0 => Ok(b"2000".to_vec()),
                    2 => Err("connection closed".into()),
                    3 => Ok(b"0\n".to_vec()),
                    _ => panic!("probe before reconnect"),
                }
            }
            _ => panic!("unexpected command or device {args:?}"),
        },
        &mut |_, _| {},
        &OperationCancellation::default(),
    );
    assert_eq!(root, Ok(""));
    assert_eq!((restarts, connections), (1, 3));
}

#[test]
fn tcp_reconnect_rejects_offline_state_and_honors_cancellation() {
    const SERIAL: &str = "127.0.0.1:16384";
    for cancel in [false, true] {
        let cancellation = OperationCancellation::default();
        let mut connections = 0;
        let result = verify_restarted_adb(
            SERIAL,
            &mut |args| {
                assert!(!cancellation.is_cancelled());
                match args {
                    ["connect", SERIAL] => {
                        connections += 1;
                        if cancel {
                            cancellation.cancel();
                        }
                        Ok(b"already connected".to_vec())
                    }
                    ["-s", SERIAL, "get-state"] => Ok(b"offline".to_vec()),
                    _ => panic!("must not probe a shell on an offline device: {args:?}"),
                }
            },
            &cancellation,
        );
        let error = result.unwrap_err();
        if cancel {
            assert_eq!(connections, 1);
            assert!(error.contains("停止"));
        } else {
            assert!(error.contains(SERIAL) && error.contains("offline"));
        }
    }
}
