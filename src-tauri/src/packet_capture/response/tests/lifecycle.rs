// Lifecycle: kept in the parent test module to preserve test names and access.

#[test]
fn stopping_one_profile_does_not_stop_another_and_ownership_survives_a_failed_stop() {
    use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator};

    let first = ResponseStore::default();
    let second = ResponseStore::default();
    let first_coordinator = DeviceOperationCoordinator::default();
    let second_coordinator = DeviceOperationCoordinator::default();
    for (store, coordinator, serial) in [
        (&first, &first_coordinator, "first-device"),
        (&second, &second_coordinator, "second-device"),
    ] {
        let start = coordinator
            .reserve(DeviceOperation::StartPacketCapture)
            .unwrap();
        let lease = start.begin_capture_session().unwrap();
        store.begin_session(
            Server::Cn,
            serial.into(),
            Baseline::default(),
            None,
            false,
            Some(lease),
        );
    }

    assert!(first
        .stop_using(|serial| {
            assert_eq!(serial, "first-device");
            Err("设备离线".into())
        })
        .is_err());
    assert!(first_coordinator.require_idle().is_err());
    first
        .stop_using(|serial| {
            assert_eq!(serial, "first-device");
            Ok(())
        })
        .unwrap();
    assert!(first_coordinator.require_idle().is_ok());
    assert!(second_coordinator.require_idle().is_err());
    assert_eq!(second.snapshot().phase, ResponsePhase::Waiting);
    first
        .stop_using(|_| panic!("a completed stop must not send another device command"))
        .unwrap();
}

#[test]
fn abandoning_a_failed_stop_invalidates_the_watcher_and_drains_its_current_poll() {
    use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator};

    let coordinator = DeviceOperationCoordinator::default();
    let start = coordinator
        .reserve(DeviceOperation::StartPacketCapture)
        .unwrap();
    let store = ResponseStore::default();
    let generation = store.begin_session(
        Server::Cn,
        "device".into(),
        Baseline::default(),
        None,
        false,
        Some(start.begin_capture_session().unwrap()),
    );
    drop(start);
    assert!(coordinator.begin_close());
    let poll = store.begin_watch_poll(generation).unwrap();
    assert!(store
        .stop_authenticated_using(StopIntent::Shutdown, |_, _| Err("设备离线".into()))
        .is_err());
    assert!(!coordinator.is_drained());

    store.reset();
    assert!(coordinator.is_drained());
    assert!(store.watch_delay(generation).is_none());
    assert!(store.begin_watch_poll(generation).is_none());
    assert!(store.has_watch_polls());
    drop(poll);
    assert!(!store.has_watch_polls());
}

#[test]
fn returning_after_a_failed_shutdown_stop_allows_the_original_watcher_to_capture() {
    use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator};

    let coordinator = DeviceOperationCoordinator::default();
    let start = coordinator
        .reserve(DeviceOperation::StartPacketCapture)
        .unwrap();
    let store = ResponseStore::default();
    let generation = store.begin_session(
        Server::Cn,
        "device".into(),
        Baseline::default(),
        None,
        false,
        Some(start.begin_capture_session().unwrap()),
    );
    drop(start);
    assert!(coordinator.begin_close());
    assert_eq!(
        store.stop_authenticated_using(StopIntent::Shutdown, |_, _| Err("设备离线".into())),
        Err("设备离线".into())
    );
    coordinator.abort_close();

    assert_eq!(store.snapshot().phase, ResponsePhase::Waiting);
    assert!(coordinator.capture_needs_stop());
    assert!(store.watch_delay(generation).is_some());
    let _poll = store.begin_watch_poll(generation).unwrap();
    let captured = store.poll_authenticated_using(
        Some(generation),
        |_, serial, baseline, _| {
            assert_eq!(serial, "device");
            Ok(ScanOutcome {
                response: Some(complete_response()),
                baseline: baseline.clone(),
            })
        },
        |_, _| Ok(()),
    );
    assert_eq!(captured.phase, ResponsePhase::Found);
    assert!(captured.response.is_some());
    assert!(coordinator.is_drained());
}

#[test]
fn session_key_is_used_for_polling_and_stop_and_is_never_serialized() {
    let store = ResponseStore::default();
    store.begin_authenticated(
        Server::Cn,
        "device".into(),
        Baseline::default(),
        Some("synthetic-private-key".into()),
        false,
    );
    let state = store.poll_authenticated_using(
        None,
        |_, serial, _, key| {
            assert_eq!(serial, "device");
            assert_eq!(key, Some("synthetic-private-key"));
            Ok(ScanOutcome {
                response: Some(complete_response()),
                baseline: Baseline::default(),
            })
        },
        |serial, key| {
            assert_eq!(serial, "device");
            assert_eq!(key, Some("synthetic-private-key"));
            Ok(())
        },
    );
    assert_eq!(state.phase, ResponsePhase::Found);
    assert!(!serde_json::to_string(&state.status())
        .unwrap()
        .contains("synthetic-private-key"));
    store
        .stop_authenticated_using(StopIntent::Manual, |_, key| {
            assert_eq!(key, Some("synthetic-private-key"));
            Ok(())
        })
        .unwrap();
    store.reset();
    assert!(store.0.lock().unwrap().api_key.is_none());
}

#[test]
fn superseded_poll_uses_its_original_key_and_cannot_stop_the_new_session() {
    let store = ResponseStore::default();
    store.begin_authenticated(
        Server::Cn,
        "old".into(),
        Baseline::default(),
        Some("old-private-key".into()),
        false,
    );
    let state = store.poll_authenticated_using(
        None,
        |server, serial, _, key| {
            assert_eq!(server, Server::Cn);
            store.begin_authenticated(
                Server::Jp,
                "new".into(),
                Baseline::default(),
                Some("new-private-key".into()),
                false,
            );
            assert_eq!(serial, "old");
            assert_eq!(key, Some("old-private-key"));
            Ok(ScanOutcome {
                response: Some(complete_response()),
                baseline: Baseline::default(),
            })
        },
        |_, _| panic!("old poll must not stop a new capture"),
    );
    assert_eq!(store.0.lock().unwrap().server, Server::Jp);
    assert_eq!(state.serial.as_deref(), Some("new"));
    assert_eq!(state.phase, ResponsePhase::Waiting);
    assert_eq!(
        store.0.lock().unwrap().api_key.as_deref(),
        Some("new-private-key")
    );
}

#[test]
fn changing_clients_is_blocked_until_capture_or_failed_stop_is_resolved() {
    let store = ResponseStore::default();
    assert!(store.ensure_client_selection_allowed().is_ok());
    store.begin("device".into(), HashSet::new());
    assert!(store.ensure_client_selection_allowed().is_err());
    store.mark_stop_failed("device", "停止失败", None);
    assert!(store.ensure_client_selection_allowed().is_err());
    store.mark_stopped("抓包已停止");
    assert!(store.ensure_client_selection_allowed().is_ok());
}

#[test]
fn jp_response_session_keeps_its_server_through_polling_and_automatic_stop() {
    for stop_fails in [false, true] {
        let store = ResponseStore::default();
        store.begin_authenticated(
            Server::Jp,
            "device".into(),
            Baseline::default(),
            None,
            false,
        );
        let state = store.poll_authenticated_using(
            None,
            |server, _, _, _| {
                assert_eq!(server, Server::Jp);
                let mut response = complete_response();
                response.url = target_url(server, JP_URL).unwrap();
                Ok(ScanOutcome {
                    response: Some(response),
                    baseline: Baseline::default(),
                })
            },
            |serial, _| {
                assert_eq!(serial, "device");
                if stop_fails {
                    Err("请在设备上手动关闭抓包".into())
                } else {
                    Ok(())
                }
            },
        );
        assert!(state.message.contains("日服 login/top"));
        assert!(!state.message.contains("国服"));
        assert!(state.response.is_some());
        assert_eq!(
            state.phase,
            if stop_fails {
                ResponsePhase::Error
            } else {
                ResponsePhase::Found
            }
        );
    }
}

#[test]
fn state_survives_navigation_but_stale_polls_cannot_replace_a_new_session() {
    let store = ResponseStore::default();
    assert_eq!(
        store.poll_using(|_, _| panic!(), |_| panic!()).phase,
        ResponsePhase::Idle
    );
    store.begin("device".into(), HashSet::from(["old-uid".into()]));
    assert_eq!(
        store
            .poll_using(
                |serial, baseline| {
                    assert_eq!(serial, "device");
                    assert!(baseline.contains("old-uid"));
                    Ok(None)
                },
                |_| panic!("pending response must not stop capture")
            )
            .phase,
        ResponsePhase::Waiting
    );
    let late = store.poll_using(
        |_, _| {
            store.reset();
            Err(ScanError::Retryable("late error".into()))
        },
        |_| panic!("stale poll must not stop capture"),
    );
    assert_eq!(late.phase, ResponsePhase::Idle);
    store.begin("new-device".into(), HashSet::new());
    assert_eq!(
        store
            .poll_using(
                |_, _| Err(ScanError::Retryable("连接断开".into())),
                |_| panic!(),
            )
            .phase,
        ResponsePhase::Waiting
    );
    assert_eq!(
        store.poll_using(|_, _| panic!(), |_| panic!()).phase,
        ResponsePhase::Waiting
    );
}

#[test]
fn workspace_status_never_serializes_the_complete_response() {
    let state = ResponseState {
        phase: ResponsePhase::Found,
        serial: Some("device".into()),
        message: "已获取响应".into(),
        warnings: vec![],
        retry_after_ms: 1000,
        response: Some(complete_response()),
    };
    let status = serde_json::to_value(state.status()).unwrap();
    assert_eq!(
        status,
        serde_json::json!({ "phase": "found", "serial": "device", "message": "已获取响应", "warnings": [], "retryAfterMs": 1000 })
    );
    assert!(state.response.is_some());
}

#[test]
fn complete_response_is_preserved_after_stop_success_or_failure_and_stop_runs_only_once() {
    for succeeds in [true, false] {
        let store = ResponseStore::default();
        store.begin("device".into(), HashSet::new());
        let state = store.poll_using(
            |_, _| Ok(Some(complete_response())),
            |serial| {
                assert_eq!(serial, "device");
                if succeeds {
                    Ok(())
                } else {
                    Err("请在设备上手动关闭抓包".into())
                }
            },
        );
        assert_eq!(
            state.response.as_ref().unwrap().body,
            complete_response().body
        );
        if succeeds {
            assert_eq!(state.phase, ResponsePhase::Found);
            assert!(state.message.contains("抓包已停止"));
        } else {
            assert_eq!(state.phase, ResponsePhase::Error);
            assert!(state.message.contains("手动关闭抓包"));
        }
        let cached = store.poll_using(|_, _| panic!(), |_| panic!("must not stop twice"));
        assert_eq!(cached.phase, state.phase);
        assert_eq!(cached.response.unwrap().body, complete_response().body);
    }
}

#[test]
fn a_late_complete_response_cannot_stop_a_new_capture_session() {
    let store = ResponseStore::default();
    store.begin("old-device".into(), HashSet::new());
    let state = store.poll_using(
        |_, _| {
            store.begin("new-device".into(), HashSet::new());
            Ok(Some(complete_response()))
        },
        |_| panic!("late completion must never stop the new capture"),
    );
    assert_eq!(state.phase, ResponsePhase::Waiting);
    assert_eq!(state.serial.as_deref(), Some("new-device"));
    assert!(state.response.is_none());
}

#[test]
fn failed_manual_stop_keeps_the_device_retryable_and_does_not_resume_the_watcher() {
    let store = ResponseStore::default();
    let generation = store.begin_session(
        Server::Cn,
        "device".into(),
        Baseline::default(),
        None,
        false,
        None,
    );
    let result = store.poll_using(
        |_, _| {
            assert!(store
                .stop_using(|serial| {
                    assert_eq!(serial, "device");
                    Err("设备离线".into())
                })
                .is_err());
            Ok(Some(complete_response()))
        },
        |_| panic!("a failed manual stop must not resume the old watcher"),
    );
    assert_eq!(result.phase, ResponsePhase::Error);
    assert_eq!(result.serial.as_deref(), Some("device"));
    assert!(result.message.contains("设备离线"));
    assert!(store.watch_delay(generation).is_none());
    store
        .stop_using(|serial| {
            assert_eq!(serial, "device");
            Ok(())
        })
        .unwrap();
    assert_eq!(store.snapshot().phase, ResponsePhase::Idle);
}

#[test]
fn successful_manual_stop_supersedes_an_inflight_poll() {
    let store = ResponseStore::default();
    store.begin("device".into(), HashSet::new());
    let result = store.poll_using(
        |_, _| {
            store.stop_using(|_| Ok(())).unwrap();
            Ok(Some(complete_response()))
        },
        |_| panic!("a manually stopped session must not stop a newer session"),
    );
    assert_eq!(result.phase, ResponsePhase::Idle);
    assert!(result.response.is_none());
    assert_eq!(result.message, "抓包已停止");
}

#[cfg(unix)]
fn adb_with_force_stop_and_unavailable_api(root: &Path) -> std::path::PathBuf {
    use std::{fs, os::unix::fs::PermissionsExt};

    let adb = root.join("adb");
    fs::write(
        &adb,
        r#"#!/bin/sh
[ "$1" = '-s' ] && [ "$2" = 'original-device' ] || exit 1
case "$3 $4" in
  'forward tcp:0') exit 1 ;;
  'shell am force-stop com.reqable.android') exit 0 ;;
  'wait-for-device ') exit 0 ;;
  'shell command -v pidof '*) echo MASH_REQABLE_STOPPED ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&adb, fs::Permissions::from_mode(0o755)).unwrap();
    adb
}

#[cfg(unix)]
#[test]
fn shutdown_stop_reports_api_failure_even_when_adb_force_stop_would_succeed() {
    use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator};

    let root = tempfile::tempdir().unwrap();
    let adb = adb_with_force_stop_and_unavailable_api(root.path());
    let coordinator = DeviceOperationCoordinator::default();
    let start = coordinator
        .reserve(DeviceOperation::StartPacketCapture)
        .unwrap();
    start.bind_device("original-device").unwrap();
    let store = ResponseStore::default();
    store.begin_session(
        Server::Cn,
        "original-device".into(),
        Baseline::default(),
        None,
        false,
        Some(start.begin_capture_session().unwrap()),
    );
    drop(start);
    assert!(coordinator.begin_close());

    let result = super::super::stop_task(
        &adb,
        &coordinator,
        &store,
        StopIntent::Shutdown,
        &mut |_, _| {},
    );

    assert!(result.is_err());
    assert!(coordinator.capture_needs_stop());
}

#[cfg(unix)]
#[test]
fn retry_after_automatic_stop_failure_can_recover_without_the_reqable_api() {
    use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator};

    let root = tempfile::tempdir().unwrap();
    let adb = adb_with_force_stop_and_unavailable_api(root.path());
    let coordinator = DeviceOperationCoordinator::default();
    let start = coordinator
        .reserve(DeviceOperation::StartPacketCapture)
        .unwrap();
    start.bind_device("original-device").unwrap();
    let store = ResponseStore::default();
    store.begin_session(
        Server::Cn,
        "original-device".into(),
        Baseline::default(),
        None,
        false,
        Some(start.begin_capture_session().unwrap()),
    );
    drop(start);
    let captured = store.poll_using(
        |_, _| Ok(Some(complete_response())),
        |_| Err("无法确认 Reqable 抓包已停止，请在设备上手动关闭抓包".into()),
    );
    assert_eq!(captured.phase, ResponsePhase::Error);
    assert!(coordinator.require_idle().is_err());

    super::super::stop_task(
        &adb,
        &coordinator,
        &store,
        StopIntent::Manual,
        &mut |_, _| {},
    )
    .unwrap();

    let recovered = store.snapshot();
    assert_eq!(recovered.phase, ResponsePhase::Idle);
    assert_eq!(
        recovered.response.unwrap().body,
        captured.response.unwrap().body
    );
    assert!(coordinator.require_idle().is_ok());
}

#[test]
fn waiting_copy_is_generic_and_a_stopped_task_cannot_be_revived_by_a_late_poll() {
    let store = ResponseStore::default();
    store.begin("device".into(), HashSet::new());
    assert_eq!(
        store.0.lock().unwrap().state.message,
        "等待数据中，请重新进入游戏……"
    );
    let state = store.poll_using(
        |_, _| {
            store.mark_stopped("环境配置已停止");
            Ok(None)
        },
        |_| panic!("a stopped generation must not issue device actions"),
    );
    assert_eq!(state.phase, ResponsePhase::Idle);
    assert_eq!(state.message, "环境配置已停止");
}
