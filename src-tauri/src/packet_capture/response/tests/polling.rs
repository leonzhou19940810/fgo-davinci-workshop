// Polling: kept in the parent test module to preserve test names and access.

#[test]
fn capture_recovers_from_removed_live_routes_and_only_reads_new_records_from_live_tab() {
    use serde_json::json;

    let api = client::Client::new().unwrap();
    let (port, worker) = server_with_status(vec![
        (
            "404 Not Found",
            json!({"message":"Route not found.","status":404}),
        ),
        (
            "200 OK",
            json!({"tabs":[
                {"id":"history","type":"captureReviewHistory","name":"History"},
                {"id":"before","type":"captureLive","name":"Live"}
            ]}),
        ),
        ("200 OK", json!([1, 2])),
        ("200 OK", jp_captured(1, "old-login", None)),
        (
            "404 Not Found",
            json!({"message":"Record not found.","status":404}),
        ),
    ]);
    let old = baseline(Server::Jp, &api, port).unwrap();
    assert!(old.contains("old-login"));
    assert_eq!(old.ignored_ids, HashSet::from([2]));
    let filters = json!([{"type":"keyword","pattern":"/login/top"}]);
    assert_eq!(
        worker.join().unwrap(),
        vec![
            (
                "POST /capture/live/filter HTTP/1.1".into(),
                json!({"filters":filters})
            ),
            ("GET /tab/list HTTP/1.1".into(), json!(null)),
            (
                "POST /capture/record/filter HTTP/1.1".into(),
                json!({"tabId":"before","filters":filters})
            ),
            (
                "POST /capture/record/get HTTP/1.1".into(),
                json!({"tabId":"before","id":1})
            ),
            (
                "POST /capture/record/get HTTP/1.1".into(),
                json!({"tabId":"before","id":2})
            ),
        ]
    );

    let (port, worker) = server(vec![
        json!({"tabs":[{"id":"after","type":"captureLive","name":"Live"}]}),
        json!([2, 8]),
        jp_captured(
            8,
            "old-login",
            Some(json!({"text":"old","encoding":"utf8"})),
        ),
        jp_captured(
            2,
            "new-login",
            Some(json!({"text":"new","encoding":"utf8"})),
        ),
    ]);
    let response = scan(Server::Jp, &api, port, "device", &old, &mut |_| {
        panic!("inline record should not need to read device files")
    })
    .unwrap()
    .unwrap();
    assert_eq!(response.record_id, 2);
    assert_eq!(response.body, "new");
    assert_eq!(
        worker.join().unwrap(),
        vec![
            ("GET /tab/list HTTP/1.1".into(), json!(null)),
            (
                "POST /capture/record/filter HTTP/1.1".into(),
                json!({"tabId":"after","filters":filters})
            ),
            (
                "POST /capture/record/get HTTP/1.1".into(),
                json!({"tabId":"after","id":8})
            ),
            (
                "POST /capture/record/get HTTP/1.1".into(),
                json!({"tabId":"after","id":2})
            ),
        ]
    );
}

#[test]
fn jp_polling_excludes_old_and_cn_responses_and_preserves_raw_json_and_preview() {
    let api = client::Client::new().unwrap();
    let (port, worker) = server(vec![
        serde_json::json!([1, 2]),
        jp_captured(1, "old-jp", None),
        captured(2, "old-cn", None),
    ]);
    let old = baseline(Server::Jp, &api, port).unwrap();
    assert!(old.contains("old-jp"));
    assert!(!old.contains("old-cn"));
    assert_eq!(
        worker.join().unwrap()[0].1["filters"][0]["pattern"],
        "/login/top"
    );

    let (port, worker) = server(vec![
        serde_json::json!([1, 2, 3]),
        captured(
            3,
            "new-cn",
            Some(serde_json::json!({"text":"wrong-server","encoding":"utf8"})),
        ),
        jp_captured(2, "old-jp", None),
        jp_captured(1, "pending-jp", None),
        serde_json::json!({"status":"active"}),
    ]);
    assert!(
        scan(Server::Jp, &api, port, "device", &old, &mut |_| panic!())
            .unwrap()
            .is_none()
    );
    worker.join().unwrap();

    let raw = "{\n  \"response\": [{\"success\": {\"cache\": {\"replaced\": {\"userItem\": [{\"itemId\":1,\"num\":1234}]}}}}]\n}";
    let (port, worker) = server(vec![
        serde_json::json!([1]),
        jp_captured(
            1,
            "fresh-jp",
            Some(serde_json::json!({"text":raw,"encoding":"utf8"})),
        ),
    ]);
    let response = scan(Server::Jp, &api, port, "device", &old, &mut |_| panic!())
        .unwrap()
        .unwrap();
    worker.join().unwrap();
    assert_eq!(response.url, "https://game.fate-go.jp/login/top");
    assert_eq!(response.body, raw);
    assert_eq!(response.items[0].quantity, 1234);
    assert_eq!(response.items[0].name, "QP");
}

#[test]
fn polling_ignores_baseline_uids_but_accepts_reused_numeric_ids_and_pending_responses() {
    let api = client::Client::new().unwrap();
    let (port, worker) = server(vec![serde_json::json!([1]), captured(1, "old", None)]);
    let old = baseline(Server::Cn, &api, port).unwrap();
    let requests = worker.join().unwrap();
    assert_eq!(requests[0].1["filters"][0]["pattern"], "_key=toplogin");
    let (port, worker) = server(vec![
        serde_json::json!([1]),
        captured(1, "old", None),
        serde_json::json!({"status":"active"}),
    ]);
    assert!(
        scan(Server::Cn, &api, port, "device", &old, &mut |_| panic!())
            .unwrap()
            .is_none()
    );
    worker.join().unwrap();
    let (port, worker) = server(vec![
        serde_json::json!([1]),
        captured(1, "new", None),
        serde_json::json!({"status":"active"}),
    ]);
    assert!(
        scan(Server::Cn, &api, port, "device", &old, &mut |_| panic!())
            .unwrap()
            .is_none()
    );
    worker.join().unwrap();
    let (port, worker) = server(vec![
        serde_json::json!([1]),
        captured(
            1,
            "new",
            Some(serde_json::json!({"text":"{\"cache\":{}}","encoding":"utf8"})),
        ),
    ]);
    let response = scan(Server::Cn, &api, port, "device", &old, &mut |_| panic!())
        .unwrap()
        .unwrap();
    worker.join().unwrap();
    assert_eq!(response.record_id, 1);
    assert_eq!(response.format, "原始响应");
    assert_eq!(response.body, r#"{"cache":{}}"#);
    assert!(!response.url.contains("private"));
}

#[test]
fn more_than_128_old_records_and_a_malformed_record_do_not_prevent_a_fresh_capture() {
    let api = client::Client::new().unwrap();
    let mut replies = vec![serde_json::json!((0..130).collect::<Vec<_>>())];
    replies.extend((0..129).map(|id| captured(id, &format!("old-{id}"), None)));
    replies.push(serde_json::json!({"invalid":"record"}));
    let (port, worker) = server(replies);
    let mut progress = Vec::new();
    let baseline = baseline_controlled(
        Server::Cn,
        &api,
        port,
        &mut || Ok(()),
        &mut |message| progress.push(message.to_string()),
        &mut |_| {},
    )
    .unwrap();
    worker.join().unwrap();
    assert_eq!(baseline.uids.len(), 129);
    assert!(baseline.ignored_ids.contains(&129));
    assert!(!baseline.warnings.is_empty());
    assert!(progress.len() > 1);
    // An unreadable old ID remains excluded even if it later becomes readable.
    let (port, worker) = server(vec![
        serde_json::json!([129, 130]),
        captured(
            130,
            "fresh",
            Some(serde_json::json!({"text":"complete","encoding":"utf8"})),
        ),
    ]);
    let response = scan(
        Server::Cn,
        &api,
        port,
        "device",
        &baseline,
        &mut |_| panic!(),
    )
    .unwrap()
    .unwrap();
    worker.join().unwrap();
    assert_eq!(response.body, "complete");
}

#[test]
fn failed_login_and_unsupported_body_do_not_hide_another_valid_response() {
    let api = client::Client::new().unwrap();
    let mut failed = captured(
        3,
        "failed",
        Some(serde_json::json!({"text":"error","encoding":"utf8"})),
    );
    failed["response"]["code"] = 503.into();
    let (port, worker) = server(vec![
        serde_json::json!([1, 2, 3]),
        failed,
        captured(
            2,
            "bad-body",
            Some(serde_json::json!({"text":"invalid","encoding":"unsupported"})),
        ),
        captured(
            1,
            "good",
            Some(serde_json::json!({"text":"complete","encoding":"utf8"})),
        ),
    ]);
    let mut logs = Vec::new();
    let outcome = scan_session(
        Server::Cn,
        &api,
        port,
        "device",
        &Baseline::default(),
        &mut |_| panic!(),
        &mut |message| logs.push(message.to_string()),
    )
    .unwrap();
    worker.join().unwrap();
    assert_eq!(outcome.response.unwrap().body, "complete");
    assert!(outcome.baseline.contains("failed"));
    assert!(outcome.baseline.contains("bad-body"));
    assert_eq!(outcome.baseline.warnings.len(), 2);
    let text = logs.join("\n");
    assert!(text.contains("开始读取登录响应，ID=1"));
    assert!(text.contains("登录响应读取完成，ID=1，字节数=8"));
    for sensitive in ["complete", "private", "secret", "https://", "bad-body"] {
        assert!(!text.contains(sensitive));
    }
}

#[test]
fn baseline_can_be_cancelled_between_records() {
    let api = client::Client::new().unwrap();
    let (port, worker) = server(vec![serde_json::json!([1, 2]), captured(1, "old", None)]);
    let mut checks = 0;
    let result = baseline_controlled(
        Server::Cn,
        &api,
        port,
        &mut || {
            checks += 1;
            if checks >= 3 {
                Err("cancelled".into())
            } else {
                Ok(())
            }
        },
        &mut |_| {},
        &mut |_| {},
    );
    worker.join().unwrap();
    assert!(result.is_err());
}

#[test]
fn baseline_debug_logs_record_progress_and_completion_without_account_data() {
    let api = client::Client::new().unwrap();
    let (port, worker) = server(vec![
        serde_json::json!([7, 8]),
        captured(7, "private-account-uid", None),
        serde_json::json!({"private":"secret response"}),
    ]);
    let mut logs = Vec::new();
    let result = baseline_controlled(
        Server::Cn,
        &api,
        port,
        &mut || Ok(()),
        &mut |_| {},
        &mut |message| logs.push(message.to_string()),
    )
    .unwrap();
    worker.join().unwrap();
    assert!(result.ignored_ids.contains(&8));
    let text = logs.join("\n");
    for expected in [
        "开始查询已有登录记录列表",
        "共 2 条",
        "开始读取旧记录 1/2，ID=7",
        "旧记录读取完成，ID=7",
        "本次忽略 ID=8",
        "已有记录识别完成：2/2",
    ] {
        assert!(text.contains(expected), "missing stage: {expected}");
    }
    for sensitive in ["private", "secret", "_userId", "token=", "https://"] {
        assert!(
            !text.contains(sensitive),
            "unexpected sensitive content: {sensitive}"
        );
    }
}
