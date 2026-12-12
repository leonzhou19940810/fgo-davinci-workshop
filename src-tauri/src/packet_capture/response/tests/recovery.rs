// Recovery: kept in the parent test module to preserve test names and access.

#[test]
fn transient_scan_failures_back_off_then_recover_without_a_restart() {
    let store = ResponseStore::default();
    store.begin("device".into(), HashSet::new());
    let failed = store.poll_using(
        |_, _| Err(ScanError::Retryable("ADB temporarily offline".into())),
        |_| panic!(),
    );
    assert_eq!(failed.phase, ResponsePhase::Waiting);
    assert_eq!(failed.retry_after_ms, 2000);
    assert!(failed.message.contains("自动继续"));
    store.poll_using(|_, _| panic!("must respect retry deadline"), |_| panic!());
    store.0.lock().unwrap().next_poll = Some(Instant::now());
    let recovered = store.poll_using(|_, _| Ok(Some(complete_response())), |_| Ok(()));
    assert_eq!(recovered.phase, ResponsePhase::Found);
    assert!(recovered.response.is_some());
}

#[test]
fn record_transport_loss_stops_the_scan_and_recovers_after_backoff() {
    for truncated_body in [false, true] {
        let api = client::Client::new().unwrap();
        let store = ResponseStore::default();
        store.begin("device".into(), HashSet::from(["old".into()]));
        let (port, shutdown, worker) = record_transport_failure_server(truncated_body);
        let state = store.poll_authenticated_using(
            None,
            |server, serial, baseline, _| {
                scan_session(
                    server,
                    &api,
                    port,
                    serial,
                    baseline,
                    &mut |_| panic!(),
                    &mut |_| {},
                )
            },
            |_, _| panic!("a failed scan must not stop capture"),
        );
        shutdown.send(()).unwrap();
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 2, "must stop after the first failed record");
        assert_eq!(requests[1].1["id"], 129);
        assert_eq!(state.phase, ResponsePhase::Waiting);
        assert_eq!(state.retry_after_ms, 2000);
        assert!(state.message.contains("自动继续等待"));
        assert!(store.0.lock().unwrap().baseline.ignored_ids.is_empty());
        assert!(store.0.lock().unwrap().baseline.contains("old"));
        store.poll_using(|_, _| panic!("must respect backoff"), |_| panic!());

        let (port, worker) = server(vec![
            serde_json::json!([129]),
            captured(
                129,
                "fresh",
                Some(serde_json::json!({"text":"recovered","encoding":"utf8"})),
            ),
        ]);
        store.0.lock().unwrap().next_poll = Some(Instant::now());
        let state = store.poll_authenticated_using(
            None,
            |server, serial, baseline, _| {
                scan_session(
                    server,
                    &api,
                    port,
                    serial,
                    baseline,
                    &mut |_| panic!(),
                    &mut |_| {},
                )
            },
            |_, _| Ok(()),
        );
        worker.join().unwrap();
        assert_eq!(state.phase, ResponsePhase::Found);
        assert_eq!(state.response.unwrap().body, "recovered");
        assert_eq!(state.retry_after_ms, 1000);
    }
}

#[test]
fn baseline_transport_loss_does_not_ignore_the_rest_of_the_list() {
    let api = client::Client::new().unwrap();
    let (port, shutdown, worker) = record_transport_failure_server(true);
    let result = baseline(Server::Cn, &api, port);
    shutdown.send(()).unwrap();
    let requests = worker.join().unwrap();
    assert!(result.is_err());
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].1["id"], 0);
}

#[test]
fn repeated_transport_failures_use_bounded_backoff_without_stopping_capture() {
    let store = ResponseStore::default();
    store.begin("device".into(), HashSet::new());
    for (error, delay) in [
        (client::Error::ConnectionFailed, 2000),
        (client::Error::ConnectionTimeout, 4000),
        (client::Error::ResponseTimeout, 8000),
        (client::Error::ReadFailed, 8000),
    ] {
        store.0.lock().unwrap().next_poll = Some(Instant::now());
        let state = store.poll_using(|_, _| Err(error.into()), |_| panic!());
        assert_eq!(state.phase, ResponsePhase::Waiting);
        assert_eq!(state.retry_after_ms, delay);
        assert!(state.response.is_none());
    }
}

#[test]
fn malformed_records_are_skipped_without_hiding_a_valid_response() {
    let api = client::Client::new().unwrap();
    let (port, worker) = server(vec![
        serde_json::json!([1, 2, 3, 4]),
        serde_json::json!({"invalid":"record"}),
        captured(30, "wrong-id", None),
        captured(2, "", None),
        captured(
            1,
            "fresh",
            Some(serde_json::json!({"text":"complete","encoding":"utf8"})),
        ),
    ]);
    let outcome = scan_session(
        Server::Cn,
        &api,
        port,
        "device",
        &Baseline::default(),
        &mut |_| panic!(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(worker.join().unwrap().len(), 5);
    assert_eq!(outcome.response.unwrap().body, "complete");
    assert_eq!(outcome.baseline.warnings.len(), 3);
}

#[test]
fn cache_read_failure_keeps_the_same_response_retryable_until_the_file_is_available() {
    let api = client::Client::new().unwrap();
    let record = captured(
        1,
        "fresh",
        Some(serde_json::json!({
            "text":"/data/user/0/com.reqable.android/cache/body", "encoding":"file"
        })),
    );
    let (port, worker) = server(vec![
        serde_json::json!([1]),
        record.clone(),
        serde_json::json!({"status":"active"}),
    ]);
    let waiting = scan_session(
        Server::Cn,
        &api,
        port,
        "device",
        &Baseline::default(),
        &mut |args| {
            if args.last().unwrap().contains("id -u") {
                Ok(b"0".to_vec())
            } else {
                Err("offline".into())
            }
        },
        &mut |_| {},
    )
    .unwrap();
    worker.join().unwrap();
    assert!(waiting.response.is_none());
    assert!(!waiting.baseline.contains("fresh"));
    assert_eq!(waiting.baseline.warnings.len(), 1);

    let (port, worker) = server(vec![serde_json::json!([1]), record]);
    let recovered = scan_session(
        Server::Cn,
        &api,
        port,
        "device",
        &waiting.baseline,
        &mut |args| {
            let command = args.last().unwrap();
            Ok(if command.contains("id -u") {
                b"0".to_vec()
            } else if command.contains("readlink -f") {
                b"/data/user/0/com.reqable.android/cache/body".to_vec()
            } else if command.contains("stat -c") {
                b"8".to_vec()
            } else {
                b"complete".to_vec()
            })
        },
        &mut |_| {},
    )
    .unwrap();
    worker.join().unwrap();
    assert_eq!(recovered.response.unwrap().body, "complete");
}

#[test]
fn scan_error_handling_does_not_depend_on_display_wording() {
    for (error, expected) in [
        (
            ScanError::Fatal("提示文案已更新".into()),
            ResponsePhase::Error,
        ),
        (
            ScanError::Retryable(client::AUTHENTICATION_FAILED.into()),
            ResponsePhase::Waiting,
        ),
    ] {
        let store = ResponseStore::default();
        store.begin("device".into(), HashSet::new());
        let state = store.poll_using(|_, _| Err(error), |_| panic!());
        assert_eq!(state.phase, expected);
    }
}

#[test]
fn authentication_failure_still_ends_waiting_without_claiming_capture_has_stopped() {
    let store = ResponseStore::default();
    store.begin("device".into(), HashSet::new());
    let result = store.poll_using(
        |_, _| Err(client::Error::AuthenticationFailed.into()),
        |_| panic!(),
    );
    assert_eq!(result.phase, ResponsePhase::Error);
    assert!(result.serial.is_some());
    assert!(store.ensure_client_selection_allowed().is_err());
}

#[test]
fn game_launch_failure_stays_in_the_waiting_message_across_polls_and_recovers_after_restart() {
    let store = ResponseStore::default();
    store.begin_authenticated(Server::Cn, "device".into(), Baseline::default(), None, true);
    for _ in 0..2 {
        let state = store.poll_using(|_, _| Ok(None), |_| panic!());
        assert_eq!(
            state.message,
            "等待数据中，自动启动游戏失败，请重新进入游戏……"
        );
        assert!(state.warnings.is_empty());
        assert_eq!(state.phase, ResponsePhase::Waiting);
    }
    store.reset();
    store.begin("device".into(), HashSet::new());
    assert_eq!(
        store.poll_using(|_, _| Ok(None), |_| panic!()).message,
        "等待数据中，请重新进入游戏……"
    );
}
