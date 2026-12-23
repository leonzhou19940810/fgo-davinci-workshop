use super::*;
use crate::automation_error::{AutomationError, AutomationResult, AutomationResultExt};
use serde_json::{json, Value};

pub(super) type ScriptedReply = Box<dyn FnMut(&Value) -> CvResult<Value> + Send + Sync>;

impl SidecarClient {
    /// Replace only the wire exchange. Real protocol parsing, health tracking
    /// and frozen-frame cleanup still run for each scripted response.
    pub(crate) fn scripted(
        reply: impl FnMut(&Value) -> CvResult<Value> + Send + Sync + 'static,
    ) -> Self {
        let mut cv = client_without_process();
        cv.scripted_reply = Some(Box::new(reply));
        cv
    }
}

fn client_without_process() -> SidecarClient {
    let (_, line_rx) = mpsc::channel();
    SidecarClient {
        scripted_reply: None,
        transport: Arc::new(Mutex::new(SidecarTransport {
            child: None,
            line_rx,
            next_id: 1,
        })),
        touch_settings: TouchControlSettingsState::default().0,
        server: crate::Server::Cn,
        frozen_path: None,
        request_deadline: None,
        stream: None,
        healthy: true,
        consecutive_timeouts: 0,
        input_epoch: 0,
        ocr_stats: None,
        idle_token: Arc::new(AtomicU64::new(0)),
        last_activity_ms: Arc::new(AtomicU64::new(monotonic_now_ms())),
        hibernation_watcher_id: Arc::new(AtomicU64::new(0)),
        detection_screens: None,
        diagnostic_supported: false,
        frame_black: false,
        black_frame_duration_ms: 0,
        diagnostic_enabled: false,
        recognition_context: serde_json::json!({}),
        recognition_device: serde_json::json!({}),
    }
}

#[test]
fn observation_deadline_blocks_expired_rpc_and_is_scoped_to_its_caller() {
    let mut client = SidecarClient::scripted(|req| {
        assert_eq!(req["cmd"], "detect");
        Ok(json!({"screen":"BattleResultLoot"}))
    });
    client.with_request_deadline(Instant::now(), |client| {
        client.with_request_deadline(Instant::now() + Duration::from_secs(60), |client| {
            let error = client.send_recv(&json!({"cmd":"expired"})).unwrap_err();
            assert!(error.to_string().contains("超时"));
        });
    });
    assert!(client.is_healthy());
    assert_eq!(
        client.detect(None).unwrap(),
        crate::screen::Screen::BattleResultLoot
    );
}

#[test]
fn live_snapshot_preserves_probe_error_and_never_returns_data_after_failed_release() {
    for fail_probe in [true, false] {
        let mut cv = SidecarClient::scripted(|req| match req["cmd"].as_str().unwrap() {
            "freeze_stream_frame" => Ok(json!({
                "ok":true, "frameId":1, "width":1920, "height":1080, "streamAlive":true
            })),
            "clear_frozen_frame" => Ok(json!({"ok":false})),
            cmd => panic!("unexpected request {cmd}"),
        });
        let original = CvError::TemplateLoad {
            key: Some("support_scroll_end".into()),
            path: Some("scroll.png".into()),
            message: "missing template".into(),
        };
        let error = cv
            .read_live_snapshot(|_| {
                if fail_probe {
                    Err(original.clone())
                } else {
                    Ok(42)
                }
            })
            .unwrap_err();
        assert!(!cv.is_healthy());
        if fail_probe {
            assert_eq!(error, original);
        } else {
            assert_eq!(error, CvError::from("释放助战快照失败"));
        }
    }
}

#[test]
fn only_the_observed_path_uses_the_in_memory_frame() {
    let mut cv = client_without_process();
    for cmd in [
        "detect",
        "find_element_by_name",
        "ocr_region",
        "read_cn_story_list",
    ] {
        let request = serde_json::json!({"cmd":cmd, "imagePath":"nav.png", "scale":2});
        assert_eq!(cv.observation_request(&request).as_ref(), &request);
        cv.frozen_path = Some("nav.png".into());
        assert_eq!(
            cv.observation_request(&request).as_ref(),
            &serde_json::json!({"cmd":cmd, "scale":2})
        );
        let other = serde_json::json!({"cmd":cmd, "imagePath":"other.png"});
        assert_eq!(cv.observation_request(&other).as_ref(), &other);
        cv.frozen_path = None;
    }
}

#[test]
fn failed_observation_clears_frozen_alias_and_discards_unresponsive_client() {
    let mut cv = client_without_process();
    cv.frozen_path = Some("frame.png".into());
    let result: Result<(), &str> = cv.read_frozen(|_| Err("observation failed"));
    assert_eq!(result, Err("observation failed"));
    assert!(cv.frozen_path.is_none());
    assert!(!cv.is_healthy());
}

#[test]
fn cn_touch_prefers_matching_scrcpy_control_and_falls_back_without_it() {
    let mut client = client_without_process();
    let size = (1920, 1080);
    let adb = crate::adb::Adb::test_device("device");
    let response = serde_json::json!({
        "width": 1920, "height": 1080, "control": {"version": 1, "streamId": "session"}
    });
    client.stream = Some(StreamSession {
        size,
        device: Some(("device".into(), 0)),
        control_mode: TouchControlMode::Scrcpy,
        control: ScrcpyControl::from_stream_response(client.transport.clone(), &response),
        last_frame_id: None,
    });
    assert_eq!(
        crate::touch::build_with_cv(&adb, &client, size).timing(),
        crate::touch::TouchTiming::Streamed
    );
    client.stream.as_mut().unwrap().control = None;
    assert_eq!(
        crate::touch::build_with_cv(&adb, &client, size).name(),
        "adb-input"
    );
}

#[test]
fn secondary_display_requires_acknowledgement_from_cv_code() {
    assert!(validate_stream_display(&serde_json::json!({"displayId": 2}), 2).is_ok());
    assert!(validate_stream_display(&serde_json::json!({"displayId": 0}), 2).is_err());
    assert!(validate_stream_display(&serde_json::json!({}), 2).is_err());
    assert!(validate_stream_display(&serde_json::json!({}), 0).is_ok());
}

#[test]
fn unstarted_client_has_no_stream_size_or_reusable_session() {
    let client = client_without_process();
    assert_eq!(client.stream_size(), None);
    assert!(client.matching_stream(Some("device"), 0).is_none());
    assert!(!client.stream_matches_device(None, 0));
}

#[test]
fn cached_video_only_stream_is_only_reused_for_same_device_and_display() {
    let mut client = client_without_process();
    client.stream = Some(StreamSession {
        size: (1920, 1080),
        device: Some(("emulator-5554".into(), 2)),
        control_mode: TouchControlMode::Scrcpy,
        control: None,
        last_frame_id: None,
    });
    assert_eq!(client.stream_size(), Some((1920, 1080)));
    assert!(client
        .matching_stream(Some("emulator-5554"), 2)
        .unwrap()
        .control
        .is_none());
    assert!(client.stream_matches_device(Some("emulator-5554"), 2));
    assert!(!client.stream_matches_device(Some("emulator-5554"), 0));
    assert!(!client.stream_matches_device(Some("emulator-5556"), 2));
    assert!(!client.stream_matches_device(None, 2));
    client.stream.as_mut().unwrap().device = None;
    assert!(!client.stream_matches_device(Some("emulator-5554"), 2));
    assert!(!client.stream_matches_device(None, 2));
}

#[test]
fn failed_stop_retains_the_whole_session_until_shutdown_can_retry() {
    let mut client = client_without_process();
    let response = serde_json::json!({
        "width": 1920, "height": 1080,
        "control": {"version": 1, "streamId": "session"}
    });
    client.stream = Some(StreamSession {
        size: (1920, 1080),
        device: Some(("device".into(), 2)),
        control_mode: TouchControlMode::Scrcpy,
        control: ScrcpyControl::from_stream_response(client.transport.clone(), &response),
        last_frame_id: None,
    });

    // Without a child process, stop cannot be acknowledged by the sidecar.
    assert!(client.stop_stream().is_err());

    assert_eq!(client.stream_size(), Some((1920, 1080)));
    assert!(client.stream_matches_device(Some("device"), 2));
    assert!(client
        .matching_stream(Some("device"), 2)
        .unwrap()
        .control
        .is_some());
}

#[test]
fn changing_control_mode_requires_a_new_stream_even_for_the_same_device() {
    let mut client = client_without_process();
    client.stream = Some(StreamSession {
        size: (1920, 1080),
        device: Some(("device".into(), 0)),
        control_mode: TouchControlMode::Scrcpy,
        control: None,
        last_frame_id: None,
    });
    assert!(client.stream_matches_device(Some("device"), 0));
    client.touch_settings.lock().unwrap().mode = TouchControlMode::Adb;
    assert!(!client.stream_matches_device(Some("device"), 0));
    client.stream.as_mut().unwrap().control_mode = TouchControlMode::Adb;
    assert!(client.stream_matches_device(Some("device"), 0));
}

#[test]
fn template_failure_exits_before_fallback_or_action_and_discards_client() {
    let mut client = client_without_process();
    let response = serde_json::json!({
        "errorCode": "template_load_failed",
        "templateKey": "battle/attack",
        "templatePath": "/tmp/attack.png",
        "error": "template load failed: battle/attack (/tmp/attack.png)"
    });
    let mut acted = false;
    let result: AutomationResult<()> = (|| {
        // A normal recognition error may reach the existing fallback;
        // a template failure must escape it and the enclosing step.
        let _ = client.check_response(&response).recoverable()?.ok();
        acted = true;
        Ok(())
    })();
    assert!(
        matches!(result, Err(AutomationError::Cv(CvError::TemplateLoad { ref key, ref path, .. }))
            if key.as_deref() == Some("battle/attack") && path.as_deref() == Some("/tmp/attack.png"))
    );
    assert!(!acted);
    assert!(!client.is_healthy());
    let cache = Arc::new(Mutex::new(None));
    client.return_to_cache_arc(Some(&cache));
    assert!(cache.lock().unwrap().is_none());
}

#[test]
fn ordinary_recognition_response_keeps_client_healthy() {
    let mut client = client_without_process();
    for response in [
        serde_json::json!({"found": false, "score": 0.1}),
        serde_json::json!({"error": "frame unavailable"}),
    ] {
        assert!(client.check_response(&response).is_ok());
        assert!(client.is_healthy());
    }
}

#[test]
fn fatal_transport_error_and_repeated_timeouts_mark_client_unhealthy() {
    let mut client = client_without_process();
    assert!(client.is_healthy());

    // A single timeout keeps the client alive for one retry.
    client.record_transport_error(&CvError::from(
        "sidecar response timeout (waiting for id=1)",
    ));
    assert!(client.is_healthy());
    // A second consecutive timeout poisons the client so recovery kicks in.
    client.record_transport_error(&CvError::from(
        "sidecar response timeout (waiting for id=2)",
    ));
    assert!(!client.is_healthy());

    // Fatal transport errors poison immediately on first occurrence.
    let mut broken = client_without_process();
    broken.record_transport_error(&CvError::from("failed to write to sidecar: Broken pipe"));
    assert!(!broken.is_healthy());
}

#[test]
fn idle_hibernation_evicts_only_matching_token_without_live_stream() {
    let cache = Arc::new(Mutex::new(None));
    let client = client_without_process();
    let token = client.touch_activity();
    *cache.lock().unwrap() = Some(client);

    // Stale token never evicts an active/reused client.
    assert!(!reap_cached_sidecar_if_idle(&cache, token - 1));
    assert!(cache.lock().unwrap().is_some());

    // Active stream blocks idle hibernation even on matching token.
    cache.lock().unwrap().as_mut().unwrap().stream = Some(StreamSession {
        size: (1920, 1080),
        device: Some(("emu".into(), 0)),
        control_mode: TouchControlMode::Scrcpy,
        control: None,
        last_frame_id: None,
    });
    assert!(!reap_cached_sidecar_if_idle(&cache, token));
    assert!(cache.lock().unwrap().is_some());

    // Once stream stops and token matches, idle hibernation reclaims it cleanly.
    cache.lock().unwrap().as_mut().unwrap().stream = None;
    assert!(reap_cached_sidecar_if_idle(&cache, token));
    assert!(cache.lock().unwrap().is_none());

    // A freshly spawned replacement client must get a strictly newer token so
    // an expired timer from the previous instance can never prematurely evict it.
    let replacement = client_without_process();
    let replacement_token = replacement.touch_activity();
    assert!(replacement_token > token);
    *cache.lock().unwrap() = Some(replacement);
    assert!(!reap_cached_sidecar_if_idle(&cache, token));
    assert!(cache.lock().unwrap().is_some());
}

#[test]
fn idle_hibernation_reschedules_after_in_place_activity_and_rearms_after_stream_disconnect() {
    let cache = Arc::new(Mutex::new(None));
    let client = client_without_process();
    let w1 = client.claim_hibernation_watcher();
    *cache.lock().unwrap() = Some(client);

    // 1. Recent in-place debug activity causes watcher to reschedule instead of evicting.
    assert!(matches!(
        step_idle_hibernation(&cache, w1, Duration::from_secs(180)),
        IdleReapStep::Reschedule(_)
    ));
    assert!(cache.lock().unwrap().is_some());

    // 2. While debug stream is attached, old watcher exits without touching the stream.
    cache.lock().unwrap().as_mut().unwrap().stream = Some(StreamSession {
        size: (1920, 1080),
        device: Some(("emu".into(), 0)),
        control_mode: TouchControlMode::Scrcpy,
        control: None,
        last_frame_id: None,
    });
    assert_eq!(
        step_idle_hibernation(&cache, w1, Duration::ZERO),
        IdleReapStep::Done
    );
    assert!(cache.lock().unwrap().is_some());

    // 3. After debug stream disconnects, re-claiming watcher arms a fresh cycle
    // that evicts once the idle deadline elapses.
    let w2 = {
        let mut guard = cache.lock().unwrap();
        let client = guard.as_mut().unwrap();
        client.stream = None;
        client.claim_hibernation_watcher()
    };
    assert!(w2 > w1);
    assert_eq!(
        step_idle_hibernation(&cache, w1, Duration::ZERO),
        IdleReapStep::Done
    );
    assert_eq!(
        step_idle_hibernation(&cache, w2, Duration::ZERO),
        IdleReapStep::Evicted
    );
    assert!(cache.lock().unwrap().is_none());
}

#[test]
fn static_skill_sample_keeps_same_frame_evidence_and_discards_dead_stream() {
    use crate::runner::{classify_skill_use_dialog_probe, SkillUseDialogState};
    for (luma, expected) in [
        (224.0, SkillUseDialogState::Confirm),
        (140.0, SkillUseDialogState::AlreadyUsed),
    ] {
        let mut client = client_without_process();
        client.stream = Some(StreamSession {
            size: (1920, 1080),
            device: Some(("device".into(), 0)),
            control_mode: TouchControlMode::Scrcpy,
            control: None,
            last_frame_id: Some(42),
        });
        let mut response = serde_json::json!({
            "ok": true, "streamAlive": true, "frameId": 42, "staticFrame": true,
            "coreLuma": 78.0, "menuFound": true, "slotLuma": 103.0,
            "dialogProbe": { "found": true, "score": 0.92, "meanLuma": luma }
        });
        let first = client.read_skill_state(response.clone()).unwrap().unwrap();
        assert_eq!((first.frame_id, first.static_frame), (42, true));
        assert_eq!(
            (first.core_luma, first.menu_found, first.slot_luma),
            (78.0, true, Some(103.0))
        );
        assert_eq!(
            classify_skill_use_dialog_probe(&first.dialog_probe),
            Some(expected)
        );
        assert_eq!(client.stream.as_ref().unwrap().last_frame_id, Some(42));
        let warming = serde_json::json!({"streamAlive": true, "ok": false, "error": "no frame available yet"});
        assert!(client.read_skill_state(warming).unwrap().is_none());
        assert!(client.stream.is_some());
        response["streamAlive"] = false.into();
        assert!(client.read_skill_state(response).is_err());
        assert!(client.stream.is_none());
    }
}

#[test]
fn decoded_black_status_clears_on_bright_or_legacy_frames() {
    let mut client = client_without_process();
    client
        .observe_frame_status(&serde_json::json!({"frameBlack":true,"blackFrameDurationMs":8200}));
    assert_eq!(
        (client.frame_black, client.black_frame_duration_ms),
        (true, 8200)
    );
    client
        .observe_frame_status(&serde_json::json!({"frameBlack":false,"blackFrameDurationMs":8200}));
    assert_eq!(
        (client.frame_black, client.black_frame_duration_ms),
        (false, 0)
    );
    client.observe_frame_status(&serde_json::json!({}));
    assert!(!client.frame_black);
}
