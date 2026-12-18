use super::*;

#[test]
fn manual_connections_accept_local_and_remote_adb_endpoints() {
    for (host, port, serial) in [
        ("127.0.0.1", "5555", "127.0.0.1:5555"),
        (" 192.168.1.42 ", " 37123 ", "192.168.1.42:37123"),
        ("android.local", "5555", "android.local:5555"),
        ("2001:db8::42", "5555", "[2001:db8::42]:5555"),
        ("[fe80::1%en0]", "65535", "[fe80::1%en0]:65535"),
    ] {
        assert_eq!(manual_adb_endpoint(host, port).unwrap(), serial);
        assert!(adb::Adb::is_tcp_serial(serial));
    }
}

#[test]
fn manual_connections_require_a_host_and_valid_port() {
    for host in [
        " ",
        "bad host",
        "http://android.local",
        "android.local:5555",
        "[::1",
    ] {
        assert!(manual_adb_endpoint(host, "5555").is_err(), "{host}");
    }
    for port in ["", "0", "65536", "5555abc"] {
        assert!(manual_adb_endpoint("192.168.1.42", port).is_err(), "{port}");
    }
}

#[test]
fn manual_connection_requires_an_adb_success_response() {
    let serial = "localhost:5555";
    for response in [
        "connected to localhost:5555\r\n",
        "already connected to localhost:5555\n",
    ] {
        assert!(check_adb_connect_response(serial, true, response, "").is_ok());
    }
    assert_eq!(
        check_adb_connect_response(serial, true, "Connection refused\n", "daemon started"),
        Err("无法确认 ADB 已连接 localhost:5555，可重新扫描设备或重试: Connection refused".into())
    );
    assert_eq!(
        check_adb_connect_response(serial, false, "", "error: server unavailable\n"),
        Err("adb connect localhost:5555 失败: error: server unavailable".into())
    );
    assert!(check_adb_connect_response(serial, true, "", "").is_err());
}

#[test]
fn device_preview_serializes_selected_mumu_marker_in_camel_case() {
    let preview = AdbDevicePreview {
        black_screen: true,
        serial: "emulator-5554".into(),
        description: String::new(),
        preview_path: String::new(),
        selected: false,
        emulator_label: Some("MuMu · 实例 0".into()),
        emulator_kind: "mumu",
        selected_mumu: true,
    };
    let value = serde_json::to_value(preview).unwrap();
    assert_eq!(value["blackScreen"], true);
    assert_eq!(value["selectedMumu"], true);
    assert!(value.get("selected_mumu").is_none());
}

#[test]
fn old_poll_cannot_overwrite_a_new_device_selection() {
    let state = Mutex::new(AdbDeviceSettings::default());
    update_selected_serial(&state, "A", None, |_| Ok(())).unwrap();
    let snapshot = state.lock().unwrap().selection_revision;
    update_selected_serial(&state, "B", None, |_| Ok(())).unwrap();
    update_selected_serial(&state, "A", None, |_| Ok(())).unwrap();
    assert!(!update_selected_serial(&state, "C", Some(snapshot), |_| {
        panic!("stale selection must not be persisted")
    })
    .unwrap());
    assert_eq!(
        state.lock().unwrap().selected_adb_serial.as_deref(),
        Some("A")
    );

    // Explicitly selecting the same device also invalidates older queries.
    let snapshot = state.lock().unwrap().selection_revision;
    update_selected_serial(&state, "A", None, |_| Ok(())).unwrap();
    assert!(!update_selected_serial(&state, "C", Some(snapshot), |_| Ok(())).unwrap());
    let current = state.lock().unwrap().selection_revision;
    assert!(update_selected_serial(&state, "C", Some(current), |_| Ok(())).unwrap());
}

#[test]
fn failed_selection_save_preserves_memory_and_revision() {
    let state = Mutex::new(AdbDeviceSettings::default());
    update_selected_serial(&state, "A", None, |_| Ok(())).unwrap();
    let revision = state.lock().unwrap().selection_revision;
    for expected in [None, Some(revision)] {
        assert!(
            update_selected_serial(&state, "B", expected, |_| Err("disk full".into())).is_err()
        );
        let settings = state.lock().unwrap();
        assert_eq!(settings.selected_adb_serial.as_deref(), Some("A"));
        assert_eq!(settings.selection_revision, revision);
    }
}

#[test]
fn closing_fences_late_device_queries_across_reopen_or_cancelled_close() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("adb_settings.json");
    let persist =
        |next: &AdbDeviceSettings| crate::storage::write_json_atomic(&path, next, "ADB 设置");
    let old_window = Mutex::new(AdbDeviceSettings::default());
    let snapshot = old_window.lock().unwrap().selection_revision;
    old_window.lock().unwrap().set_selection_closing(true);
    old_window.lock().unwrap().set_selection_closing(false);
    assert!(!update_selected_serial(&old_window, "stale-device", Some(snapshot), persist).unwrap());
    let snapshot = old_window.lock().unwrap().selection_revision;
    assert!(update_selected_serial(&old_window, "retry-device", Some(snapshot), persist).unwrap());
    let snapshot = old_window.lock().unwrap().selection_revision;
    old_window.lock().unwrap().set_selection_closing(true);

    let reopen = || crate::commands::settings::load_adb_device_settings(root.path()).unwrap();
    let reopened = Mutex::new(reopen());
    update_selected_serial(&reopened, "new-device", None, persist).unwrap();
    assert_eq!(
        update_selected_serial(&old_window, "stale-device", Some(snapshot), persist),
        Ok(false)
    );
    assert_eq!(reopen().selected_adb_serial.as_deref(), Some("new-device"));
}

#[test]
fn selection_save_and_memory_update_exclude_concurrent_poll() {
    use std::sync::{mpsc, Arc, TryLockError};
    use std::time::Duration;
    let state = Arc::new(Mutex::new(AdbDeviceSettings::default()));
    let disk = Arc::new(Mutex::new(String::new()));
    let snapshot = state.lock().unwrap().selection_revision;
    let (saved_tx, saved_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let manual_state = state.clone();
    let manual_disk = disk.clone();
    let manual = std::thread::spawn(move || {
        update_selected_serial(&manual_state, "B", None, |next| {
            *manual_disk.lock().unwrap() = next.selected_adb_serial.clone().unwrap();
            saved_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            Ok(())
        })
        .unwrap();
    });
    saved_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(state.try_lock(), Err(TryLockError::WouldBlock)));
    let poll_state = state.clone();
    let poll_disk = disk.clone();
    let poll = std::thread::spawn(move || {
        update_selected_serial(&poll_state, "C", Some(snapshot), |next| {
            *poll_disk.lock().unwrap() = next.selected_adb_serial.clone().unwrap();
            Ok(())
        })
        .unwrap()
    });
    release_tx.send(()).unwrap();
    manual.join().unwrap();
    assert!(!poll.join().unwrap());
    assert_eq!(
        state.lock().unwrap().selected_adb_serial.as_deref(),
        Some("B")
    );
    assert_eq!(*disk.lock().unwrap(), "B");
}

async fn poll_adb_status(
    selected: Option<String>,
    run: impl FnMut(&[&str]) -> Option<String> + Send + 'static,
) -> Result<AdbStatus, String> {
    poll_with_probe(selected, None, run).await
}

#[test]
fn offline_selection_ambiguity_and_disabled_ld_are_actionable() {
    let devices = adb::Adb::ready_devices_from_output("List\n127.0.0.1:5555 device\nUSB device\n");
    let old = status_for_devices(&devices[..1], Some("old".into()), true);
    assert!(!old.connected && old.device_name.is_none());
    let json = serde_json::to_value(old).unwrap();
    assert_eq!(json["issue"], "selected_offline");
    assert_eq!(json["selectedSerial"], "old");
    assert_eq!(json["availableCount"], 1);
    assert_eq!(
        status_for_devices(&devices, None, true).issue,
        Some("multiple_devices")
    );
    let ld = status_for_devices(&[], None, true);
    assert_eq!(ld.issue, Some("ldplayer_adb_disabled"));
    assert!(ld.hint.unwrap().contains("开启本地连接"));
    assert!(status_for_devices(&[], None, false).issue.is_none());
}

#[test]
fn polling_online_devices_only_queries_the_device_list() {
    for serial in ["127.0.0.1:5555", "emulator-5554", "R58M123456"] {
        let caller = std::thread::current().id();
        let status =
            tauri::async_runtime::block_on(poll_adb_status(Some(serial.into()), move |args| {
                assert_ne!(std::thread::current().id(), caller);
                assert_eq!(args, ["devices", "-l"]);
                Some(format!("List of devices attached\n{serial}\tdevice\n"))
            }))
            .unwrap();
        assert!(status.connected);
        assert_eq!(status.device_name.as_deref(), Some(serial));
    }
}

#[test]
fn polling_disconnected_usb_and_emulator_serials_never_attempts_tcp_connect() {
    for serial in ["emulator-5554", "R58M123456"] {
        let status = tauri::async_runtime::block_on(poll_adb_status(Some(serial.into()), |args| {
            assert_eq!(args, ["devices", "-l"]);
            Some("List of devices attached\n127.0.0.1:5555\tdevice\n".into())
        }))
        .unwrap();
        assert!(!status.connected);
    }
}

#[test]
fn polling_reconnects_missing_tcp_devices_and_then_queries_their_status() {
    for (selected, first_devices) in [
        (None, "List of devices attached\n"),
        (
            Some("adb-device._adb-tls-connect._tcp".to_string()),
            "List of devices attached\n",
        ),
        (
            Some("192.168.1.42:37123".to_string()),
            "List of devices attached\n",
        ),
        // A missing saved TCP endpoint is tried before selecting another
        // device, preserving the user's connection preference.
        (
            Some("127.0.0.1:5565".to_string()),
            "List of devices attached\nR58M123456\tdevice\n",
        ),
    ] {
        let target = selected.clone().unwrap_or(adb::BLUESTACKS_SERIAL.into());
        let expected_target = target.clone();
        let calls = std::sync::Arc::new(Mutex::new(Vec::new()));
        let calls_for_task = calls.clone();
        let status = tauri::async_runtime::block_on(poll_adb_status(selected, move |args| {
            let mut calls = calls_for_task.lock().unwrap();
            calls.push(args.join(" "));
            Some(match calls.len() {
                1 => first_devices.into(),
                2 => "connected".into(),
                3 => format!("List of devices attached\n{target}\tdevice\n"),
                _ => panic!("unexpected ADB call"),
            })
        }))
        .unwrap();
        assert!(status.connected);
        assert_eq!(
            status.device_name.as_deref(),
            Some(expected_target.as_str())
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                "devices -l".to_string(),
                format!("connect {expected_target}"),
                "devices -l".to_string(),
            ]
        );
    }
}

#[test]
fn failed_queries_and_offline_devices_report_disconnected() {
    let status = tauri::async_runtime::block_on(poll_adb_status(None, |_| None)).unwrap();
    assert!(!status.connected);
    let status =
        tauri::async_runtime::block_on(poll_adb_status(Some("127.0.0.1:5555".into()), |_| {
            Some("List of devices attached\n127.0.0.1:5555\toffline\n".into())
        }))
        .unwrap();
    assert!(!status.connected);
    assert!(status.device_name.is_none());
}

#[test]
fn slow_adb_query_yields_to_the_caller_until_the_worker_finishes() {
    use std::future::Future;
    use std::sync::{mpsc, Arc};
    use std::task::{Context, Poll, Wake, Waker};
    use std::time::Duration;

    struct NoopWake;
    impl Wake for NoopWake {
        fn wake(self: Arc<Self>) {}
    }
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let mut pending = Box::pin(poll_adb_status(Some("emulator-5554".into()), move |_| {
        started_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        Some("List of devices attached\nemulator-5554\tdevice\n".into())
    }));
    let waker = Waker::from(Arc::new(NoopWake));
    assert!(matches!(
        pending.as_mut().poll(&mut Context::from_waker(&waker)),
        Poll::Pending
    ));
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    release_tx.send(()).unwrap();
    assert!(tauri::async_runtime::block_on(pending).unwrap().connected);
}

#[test]
fn screenshot_save_path_keeps_or_adds_png_extension() {
    assert_eq!(
        with_png_extension(PathBuf::from("/tmp/capture.png")),
        PathBuf::from("/tmp/capture.png")
    );
    assert_eq!(
        with_png_extension(PathBuf::from("/tmp/capture.PNG")),
        PathBuf::from("/tmp/capture.PNG")
    );
    assert_eq!(
        with_png_extension(PathBuf::from("/tmp/capture")),
        PathBuf::from("/tmp/capture.png")
    );
    assert_eq!(
        with_png_extension(PathBuf::from("/tmp/capture.jpg")),
        PathBuf::from("/tmp/capture.png")
    );
}

#[test]
fn saved_reset_cannot_run_while_an_unidentified_device_is_busy() {
    let tmp = tempfile::tempdir().unwrap();
    let current = DeviceOperationCoordinator::for_profile(tmp.path(), uuid::Uuid::new_v4());
    let other = DeviceOperationCoordinator::for_profile(tmp.path(), uuid::Uuid::new_v4());
    let settings = Mutex::new(AdbDeviceSettings::default());
    update_selected_serial(&settings, "emulator-5554", None, |_| Ok(())).unwrap();
    let task = other.reserve(DeviceOperation::ResetResolution).unwrap();
    task.bind_device("127.0.0.1:5555").unwrap();
    let error = reserve_selected_adb_reset(&settings, &current).unwrap_err();
    assert!(error.contains("无法核验本设备物理身份"));
    drop(task);
    let (serial, _reset) = reserve_selected_adb_reset(&settings, &current).unwrap();
    assert_eq!(serial, "emulator-5554");
}

#[test]
fn reset_reservation_uses_only_the_current_accounts_saved_device() {
    let root = tempfile::tempdir().unwrap();
    let profiles =
        crate::profiles::Profiles::load(root.path(), "主号", crate::Server::Cn).unwrap();
    let current = DeviceOperationCoordinator::for_profile(
        root.path(),
        profiles.default_profile().unwrap().id,
    )
    .with_distinct_test_devices();
    let other = DeviceOperationCoordinator::for_profile(
        root.path(),
        profiles
            .create("小号".into(), crate::Server::Cn)
            .unwrap()
            .id,
    )
    .with_distinct_test_devices();
    let settings = Mutex::new(AdbDeviceSettings::default());
    let error = reserve_selected_adb_reset(&settings, &current).unwrap_err();
    assert!(error.contains("选择或连接 ADB 设备"));

    let task = other.reserve(DeviceOperation::ResetResolution).unwrap();
    task.bind_device("android.local:5565").unwrap();
    update_selected_serial(&settings, "android.local:5565", None, |_| Ok(())).unwrap();
    let error = reserve_selected_adb_reset(&settings, &current).unwrap_err();
    assert!(error.contains("小号"));

    update_selected_serial(&settings, "emulator-5554", None, |_| Ok(())).unwrap();
    let (serial, reset) = reserve_selected_adb_reset(&settings, &current).unwrap();
    assert_eq!(serial, "emulator-5554");
    assert_eq!(
        reset.cancellation().device().as_deref(),
        Some(serial.as_str())
    );
    assert_eq!(
        task.cancellation().device().as_deref(),
        Some("android.local:5565")
    );
}

#[test]
fn recovery_targets_the_saved_transport_and_verifies_it() {
    for (serial, is_tcp) in [
        ("android.local:5565", true),
        ("[2001:db8::42]:5557", true),
        ("adb-example._adb-tls-connect._tcp", true),
        ("R58M123456", false),
        ("emulator-5554", false),
    ] {
        let mut expected = Vec::new();
        if is_tcp {
            expected.extend([vec!["disconnect", serial], vec!["connect", serial]]);
        } else {
            expected.push(vec!["-s", serial, "reconnect"]);
        }
        expected.extend([
            vec!["-s", serial, "wait-for-device"],
            vec!["-s", serial, "get-serialno"],
            vec!["-s", serial, "shell", "echo", "ok"],
        ]);

        let mut commands = expected.into_iter();
        recover_adb_device(serial, |args, timeout| {
            assert_eq!(Some(args), commands.next().as_deref());
            assert!(timeout > Duration::ZERO);
            if args[0] == "disconnect" {
                return Err("目标本来就未连接".into());
            }
            Ok(match args {
                ["-s", _, "get-serialno"] => serial,
                ["-s", _, "shell", "echo", "ok"] => "ok",
                _ => "",
            }
            .into())
        })
        .unwrap();
        assert!(commands.next().is_none());
    }
}

#[test]
fn recovery_timeout_reports_selected_device_failure_and_can_be_retried() {
    let serial = "android.local:5565";
    let error = recover_adb_device(serial, |args, _| match args {
        ["disconnect" | "connect", target] if *target == serial => Ok(String::new()),
        ["-s", target, "wait-for-device"] if *target == serial => Err("等待设备超时".into()),
        ["devices", "-l"] => Ok(
            "List of devices attached\n127.0.0.1:5555 device\nandroid.local:5565 unauthorized\n"
                .into(),
        ),
        _ => panic!("unexpected ADB command: {args:?}"),
    })
    .unwrap_err();
    assert!(error.contains("等待设备超时"));
    assert!(error.contains("允许 ADB 调试"));

    recover_adb_device(serial, |args, _| match args {
        ["disconnect" | "connect", target] if *target == serial => Ok(String::new()),
        ["-s", target, "wait-for-device"] if *target == serial => Ok(String::new()),
        ["-s", target, "get-serialno"] if *target == serial => Ok(serial.into()),
        ["-s", target, "shell", "echo", "ok"] if *target == serial => Ok("ok".into()),
        _ => panic!("unexpected ADB command: {args:?}"),
    })
    .unwrap();
}

#[test]
fn recovery_rejects_a_transport_reporting_a_different_serial() {
    let error = recover_adb_device("android.local:5565", |args, _| match args {
        ["disconnect" | "connect", "android.local:5565"]
        | ["-s", "android.local:5565", "wait-for-device"] => Ok(String::new()),
        ["-s", "android.local:5565", "get-serialno"] => Ok("127.0.0.1:5555".into()),
        ["devices", "-l"] => Ok("List of devices attached\n127.0.0.1:5555 device\n".into()),
        _ => panic!("unexpected ADB command: {args:?}"),
    })
    .unwrap_err();
    assert!(error.contains("设备序列号与目标不符"));
}

#[test]
fn recovery_requires_a_working_probe_after_wait_for_device() {
    let error = recover_adb_device("emulator-5554", |args, _| match args {
        ["-s", "emulator-5554", "reconnect" | "wait-for-device"] => Ok(String::new()),
        ["-s", "emulator-5554", "get-serialno"] => Ok("emulator-5554".into()),
        ["-s", "emulator-5554", "shell", "echo", "ok"] => Err("设备连接已断开".into()),
        ["devices", "-l"] => Err("辅助状态查询失败".into()),
        _ => panic!("unexpected ADB command: {args:?}"),
    })
    .unwrap_err();
    assert!(error.contains("设备连接已断开"));
}

#[test]
fn scan_lists_local_devices_without_reconnecting_or_replacing_offline_remote_selection() {
    let state = Mutex::new(AdbDeviceSettings {
        selected_adb_serial: Some("android.local:5565".into()),
        ..Default::default()
    });
    let saved = state.lock().unwrap().clone();
    let (devices, selected) = scan_online_adb_devices(
        saved.selected_adb_serial.as_deref(),
        |args| {
            assert_eq!(args, ["devices", "-l"]);
            Ok("List of devices attached\nandroid.local:5565\toffline\n127.0.0.1:5555\tdevice\nemulator-5554\tdevice\n".into())
        },
    )
    .unwrap();
    assert_eq!(
        devices
            .iter()
            .map(|device| device.serial.as_str())
            .collect::<Vec<_>>(),
        ["127.0.0.1:5555", "emulator-5554"],
    );
    assert_eq!(selected, None);
    assert_eq!(
        state.lock().unwrap().selected_adb_serial,
        saved.selected_adb_serial
    );
}

#[test]
fn clear_invalidates_pending_poll_and_restart_probes_only_after_success() {
    let settings = Mutex::new(AdbDeviceSettings {
        selected_adb_serial: Some("offline".into()),
        ..Default::default()
    });
    assert!(clear_selection(&settings, |_| Err("disk".into())).is_err());
    assert!(settings.lock().unwrap().selected_adb_serial.is_some());
    clear_selection(&settings, |next| {
        assert!(next.selected_adb_serial.is_none());
        Ok(())
    })
    .unwrap();
    assert!(!update_selected_serial(&settings, "old", Some(0), |_| panic!()).unwrap());
    let calls = std::cell::RefCell::new(Vec::new());
    restart_server(
        |verb| {
            calls.borrow_mut().push(verb.to_owned());
            Ok(())
        },
        || calls.borrow_mut().push("probe".into()),
    )
    .unwrap();
    assert_eq!(*calls.borrow(), ["kill-server", "start-server", "probe"]);
    assert!(restart_server(|_| Err("failed".into()), || panic!()).is_err());
}

#[test]
fn detects_only_a_single_installed_fgo_client() {
    use crate::Server;
    for (name, expected) in [
        ("com.bilibili.fatego", Server::Cn),
        ("com.bilibili.fgo.mi", Server::Cn),
        ("com.bilibili.fgo.uc", Server::Cn),
        ("com.aniplex.fategrandorder", Server::Jp),
        ("com.xiaomeng.fategrandorder", Server::Tw),
    ] {
        let line = format!("package:android\npackage:{name}\r\n");
        assert_eq!(installed_server(&line), Some(expected));
        assert_eq!(
            installed_server(&format!("{line}package:com.bilibili.fatego")),
            None
        );
    }
    for listing in [
        "",
        "package:com.aniplex.fategrandorder.en",
        "package:com.bilibili.fatego.test",
    ] {
        assert_eq!(installed_server(listing), None);
    }
}
