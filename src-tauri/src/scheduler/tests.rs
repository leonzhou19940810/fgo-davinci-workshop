use super::engine::{
    ap_recovery_ready_at, apply_task_outcome, compute_safe_cycle_runs, evaluate_task_readiness,
    mark_interrupted_on_load, next_cn_daily_reset, pick_next_decision, projected_ap,
    SchedulerDecision, TaskOutcome, TaskReadiness,
};
use super::model::{
    ScheduledTaskKind, SchedulerPhase, SchedulerPolicy, SchedulerState, TaskStatus,
    TerminalHudSnapshot, SECONDS_PER_AP,
};
use crate::screen::TerminalHudReading;

fn make_hud(captured_at: i64, ap: u32, max: u32, pods: Option<u32>) -> TerminalHudSnapshot {
    TerminalHudSnapshot::from_reading(
        TerminalHudReading {
            on_terminal: true,
            ap_current: Some(ap),
            ap_max: Some(max),
            storm_pods: pods,
            storm_pods_max: pods.map(|_| 9),
            master_level: Some(186),
            master_level_cap: Some(190),
            evidence: format!("AP {ap}/{max}"),
        },
        captured_at,
    )
}

#[test]
fn cn_daily_reset_hits_exact_04_00_utc8_boundary() {
    // 2026-12-08 03:30:00 +08:00 == 2026-12-07 19:30:00 UTC
    let before_reset = chrono::DateTime::parse_from_rfc3339("2026-12-08T03:30:00+08:00")
        .unwrap()
        .timestamp();
    let expected_same_day = chrono::DateTime::parse_from_rfc3339("2026-12-08T04:00:00+08:00")
        .unwrap()
        .timestamp();
    assert_eq!(next_cn_daily_reset(before_reset), expected_same_day);

    // 2026-12-08 04:00:00 +08:00 -> next day 04:00:00 +08:00
    let expected_next_day = chrono::DateTime::parse_from_rfc3339("2026-12-09T04:00:00+08:00")
        .unwrap()
        .timestamp();
    assert_eq!(next_cn_daily_reset(expected_same_day), expected_next_day);
}

#[test]
fn ap_projection_and_recovery_math_handle_normal_and_overflow_ap() {
    let t0 = 1_796_700_000;
    let hud = make_hud(t0, 29, 149, Some(3));
    assert_eq!(projected_ap(&hud, t0), Some((29, 149)));
    assert_eq!(projected_ap(&hud, t0 + 11 * SECONDS_PER_AP), Some((40, 149)));
    // Caps at ap_max (never extrapolates beyond 149).
    assert_eq!(projected_ap(&hud, t0 + 500 * SECONDS_PER_AP), Some((149, 149)));

    // Overflow AP stays intact without shrinking down to ap_max.
    let overflow = make_hud(t0, 320, 149, Some(3));
    assert_eq!(projected_ap(&overflow, t0 + 3600), Some((320, 149)));

    // Exact 5 min/AP sleep calculation.
    assert_eq!(ap_recovery_ready_at(t0, 29, 40), Some(t0 + 11 * 300));
    assert_eq!(ap_recovery_ready_at(t0, 40, 40), None);
    assert_eq!(compute_safe_cycle_runs(149, 40, 0, Some(2), 3), 2);
    assert_eq!(compute_safe_cycle_runs(149, 40, 40, None, 5), 2);
}

#[test]
fn simulated_alas_four_hour_cycle_clears_pods_sleeps_on_ap_and_fills_idle_with_zero_ap() {
    let mut state = SchedulerState::default();
    state.phase = SchedulerPhase::Running;
    let mut now = 1_796_700_000i64;

    // Configure StormPodClear + NaturalApFarm + ZeroApChapterClear.
    for task in &mut state.tasks {
        match task.id.as_str() {
            "storm_pod_clear" => {
                task.enabled = true;
                task.config.project_id = Some("team-1".into());
                task.config.quest_id = Some(94150841);
                task.config.ap_cost = 40;
                task.config.min_ap_to_start = 40;
                task.config.min_storm_pods = 1;
                task.config.max_runs_per_cycle = 3;
            }
            "natural_ap_farm" => {
                task.enabled = true;
                task.config.project_id = Some("team-1".into());
                task.config.quest_id = Some(93040401);
                task.config.ap_cost = 40;
                task.config.min_ap_to_start = 40;
                task.config.max_runs_per_cycle = 3;
            }
            "zero_ap_chapter_clear" => {
                task.enabled = true;
                task.config.project_id = Some("team-1".into());
                task.config.chapter_id = Some(9135);
                task.config.chapter_clear_mode = Some("storyChapter".into());
            }
            _ => {}
        }
    }

    // Step 1: No HUD yet -> scheduler picks TerminalHudCheck first.
    assert_eq!(
        pick_next_decision(&state, now),
        SchedulerDecision::RunNow {
            task_id: "terminal_hud_check".into(),
            manual: false
        }
    );
    state.hud = Some(make_hud(now, 149, 149, Some(3)));
    apply_task_outcome(
        &mut state,
        "terminal_hud_check",
        TaskOutcome::Succeeded {
            message: "AP 149/149 · 风暴罐 3/9".into(),
            next_run_at: Some(now + 900),
        },
        now,
    );

    // Step 2: Priority 20 StormPodClear runs (3 runs × 40 AP = 120 AP -> leaves 29 AP, 0 pods).
    assert_eq!(
        pick_next_decision(&state, now),
        SchedulerDecision::RunNow {
            task_id: "storm_pod_clear".into(),
            manual: false
        }
    );
    state.hud = Some(make_hud(now, 29, 149, Some(0)));
    apply_task_outcome(
        &mut state,
        "storm_pod_clear",
        TaskOutcome::Succeeded {
            message: "完成 3 场风暴罐清理".into(),
            next_run_at: Some(next_cn_daily_reset(now)),
        },
        now,
    );

    // Step 3: NaturalApFarm now needs 11 AP -> waits 55 min; ZeroApChapterClear (0 AP!) fills idle gap!
    let farm = state.tasks.iter().find(|t| t.id == "natural_ap_farm").unwrap();
    assert_eq!(
        evaluate_task_readiness(farm, &state, now),
        TaskReadiness::WaitUntil {
            wake_at: now + 11 * SECONDS_PER_AP,
            reason: "自然体 29 低于阈值 40 AP（含预留 0），按 5 分钟/点休眠回体".into(),
        }
    );
    assert_eq!(
        pick_next_decision(&state, now),
        SchedulerDecision::RunNow {
            task_id: "zero_ap_chapter_clear".into(),
            manual: false
        }
    );
    apply_task_outcome(
        &mut state,
        "zero_ap_chapter_clear",
        TaskOutcome::Succeeded {
            message: "通古斯卡 0 AP 清完".into(),
            next_run_at: Some(next_cn_daily_reset(now)),
        },
        now,
    );

    // Step 4: All 0 AP tasks done, AP still 29 -> scheduler sleeps cleanly until next HUD/AP wake!
    let sleep_decision = pick_next_decision(&state, now);
    assert!(matches!(sleep_decision, SchedulerDecision::SleepUntil { .. }));

    // Step 5: Advance clock by 60 minutes (natural AP 29 -> 41 AP), refresh HUD -> NaturalApFarm runs!
    now += 3600;
    state.hud = Some(make_hud(now, 41, 149, Some(0)));
    apply_task_outcome(
        &mut state,
        "terminal_hud_check",
        TaskOutcome::Succeeded {
            message: "AP 41/149".into(),
            next_run_at: Some(now + 900),
        },
        now,
    );
    assert_eq!(
        pick_next_decision(&state, now),
        SchedulerDecision::RunNow {
            task_id: "natural_ap_farm".into(),
            manual: false
        }
    );
    // Safety policy must remain zero-waste throughout.
    assert!(!state.policy.allow_ap_recovery);
    assert!(!state.policy.allow_command_spell_revive);
}

#[test]
fn manual_jump_overrides_sleep_and_circuit_breakers_isolate_or_halt_safely() {
    let mut state = SchedulerState::default();
    state.phase = SchedulerPhase::Running;
    let now = 1_796_700_000i64;
    state.policy.max_consecutive_task_failures = 2;
    state.policy.max_consecutive_global_failures = 3;

    // Put HUD check to sleep for 15 min, then manually jump DailyFriendSummon to the front.
    state.tasks[0].next_run_at = Some(now + 900);
    let summon = state
        .tasks
        .iter_mut()
        .find(|t| t.id == "daily_friend_summon")
        .unwrap();
    summon.manual_run_requested = true;
    assert_eq!(
        pick_next_decision(&state, now),
        SchedulerDecision::RunNow {
            task_id: "daily_friend_summon".into(),
            manual: true
        }
    );

    // Fail DailyFriendSummon twice -> task-level breaker disables ONLY that task.
    apply_task_outcome(
        &mut state,
        "daily_friend_summon",
        TaskOutcome::Failed { reason: "画面超时".into() },
        now,
    );
    assert_eq!(state.phase, SchedulerPhase::Running);
    apply_task_outcome(
        &mut state,
        "daily_friend_summon",
        TaskOutcome::Failed { reason: "画面超时".into() },
        now + 10,
    );
    let summon = state
        .tasks
        .iter()
        .find(|t| t.id == "daily_friend_summon")
        .unwrap();
    assert_eq!(summon.status, TaskStatus::DisabledByBreaker);
    assert!(!summon.enabled);
    assert_eq!(state.phase, SchedulerPhase::Running);

    // One more failure hits global breaker (3) -> whole scheduler trips to CircuitBroken.
    apply_task_outcome(
        &mut state,
        "terminal_hud_check",
        TaskOutcome::Failed { reason: "ADB 断连".into() },
        now + 20,
    );
    assert_eq!(state.phase, SchedulerPhase::CircuitBroken);
    assert!(matches!(
        pick_next_decision(&state, now + 30),
        SchedulerDecision::CircuitBroken(_)
    ));

    // FatalSafetyPause immediately halts even with 0 prior failures.
    let mut fresh = SchedulerState::default();
    fresh.phase = SchedulerPhase::Running;
    apply_task_outcome(
        &mut fresh,
        "natural_ap_farm",
        TaskOutcome::FatalSafetyPause {
            reason: "检测到战败续关弹窗".into(),
        },
        now,
    );
    assert_eq!(fresh.phase, SchedulerPhase::CircuitBroken);
    assert!(fresh.message.contains("零误耗保护"));
}

#[test]
fn restart_marks_active_scheduler_paused_and_policy_locks_zero_waste_guards() {
    let mut state = SchedulerState::default();
    state.phase = SchedulerPhase::Sleeping;
    state.active_task_id = Some("natural_ap_farm".into());
    state.tasks[2].status = TaskStatus::Running;
    assert!(mark_interrupted_on_load(&mut state));
    assert_eq!(state.phase, SchedulerPhase::Paused);
    assert_eq!(state.active_task_id, None);
    assert_eq!(state.tasks[2].status, TaskStatus::Idle);

    // Even if tampered JSON tries to enable apple/SQ/CS spending, enforce_safety locks them off.
    let mut policy = SchedulerPolicy {
        allow_ap_recovery: true,
        allow_teapot: true,
        allow_command_spell_revive: true,
        max_consecutive_task_failures: 0,
        max_consecutive_global_failures: 99,
        webhook_url: Some("   ".into()),
    };
    policy.enforce_safety();
    assert!(!policy.allow_ap_recovery);
    assert!(!policy.allow_command_spell_revive);
    assert_eq!(policy.max_consecutive_task_failures, 1);
    assert_eq!(policy.max_consecutive_global_failures, 10);
    assert_eq!(policy.webhook_url, None);
}

#[test]
fn free_queue_readiness_resume_matching_and_activity_end_defer_without_breaker() {
    use super::runtime::{can_resume_existing_chapter_workflow, map_chapter_clear_pause_outcome};
    use crate::commands::automation::{ChapterClearMode, ChapterClearWorkflow};

    let mut state = SchedulerState::default();
    let now = 1_796_700_000i64;
    let task = state
        .tasks
        .iter_mut()
        .find(|t| t.kind == ScheduledTaskKind::ZeroApChapterClear)
        .unwrap();
    task.enabled = true;
    task.config.project_id = Some("team-1".into());
    task.config.chapter_clear_mode = Some("freeQueue".into());
    task.config.chapter_ids.clear();
    let task_snapshot = task.clone();
    assert!(matches!(
        evaluate_task_readiness(&task_snapshot, &state, now),
        TaskReadiness::Blocked(_)
    ));

    let task = state
        .tasks
        .iter_mut()
        .find(|t| t.kind == ScheduledTaskKind::ZeroApChapterClear)
        .unwrap();
    task.config.chapter_ids = vec![301, 302, 405];
    let task_snapshot = task.clone();
    assert_eq!(
        evaluate_task_readiness(&task_snapshot, &state, now),
        TaskReadiness::Ready
    );

    let wf: ChapterClearWorkflow = serde_json::from_value(serde_json::json!({
        "id": "wf-q1",
        "mode": "freeQueue",
        "chapterId": 301,
        "chapterName": "Lostbelt No.1",
        "projectId": "team-1",
        "stage": "paused",
        "quests": [],
        "chapters": [],
        "currentChapterIndex": 0,
        "queuedChapterIds": [301, 302, 405],
        "pausedByActivityEnd": true,
        "ignoreLedger": false,
        "awaitingManualConfirmation": false,
        "currentQuestId": null,
        "completedQuests": 0,
        "skippedQuests": 3,
        "totalQuests": 38,
        "battleRuns": 0,
        "message": "连续 3 关确认非 0 AP，疑似 0 AP 活动已结束或尚未开启，已暂停以防误跳"
    }))
    .unwrap();
    // Exact bound workflow + matching mode/team/chapters/ignoreLedger -> resumable.
    assert!(can_resume_existing_chapter_workflow(
        &wf,
        Some("wf-q1"),
        ChapterClearMode::FreeQueue,
        "team-1",
        None,
        &[301, 302, 405],
        false,
    ));
    // Unbound / different workflow ID (e.g. manual workflow) -> MUST NOT hijack!
    assert!(!can_resume_existing_chapter_workflow(
        &wf,
        None,
        ChapterClearMode::FreeQueue,
        "team-1",
        None,
        &[301, 302, 405],
        false,
    ));
    assert!(!can_resume_existing_chapter_workflow(
        &wf,
        Some("wf-other"),
        ChapterClearMode::FreeQueue,
        "team-1",
        None,
        &[301, 302, 405],
        false,
    ));
    // Changed team, ignoreLedger, chapters, or mode -> MUST NOT resume stale queue!
    assert!(!can_resume_existing_chapter_workflow(
        &wf,
        Some("wf-q1"),
        ChapterClearMode::FreeQueue,
        "team-2",
        None,
        &[301, 302, 405],
        false,
    ));
    assert!(!can_resume_existing_chapter_workflow(
        &wf,
        Some("wf-q1"),
        ChapterClearMode::FreeQueue,
        "team-1",
        None,
        &[301, 302, 405],
        true,
    ));
    assert!(!can_resume_existing_chapter_workflow(
        &wf,
        Some("wf-q1"),
        ChapterClearMode::FreeQueue,
        "team-1",
        None,
        &[301, 405],
        false,
    ));
    assert!(!can_resume_existing_chapter_workflow(
        &wf,
        Some("wf-q1"),
        ChapterClearMode::Free,
        "team-1",
        Some(301),
        &[],
        false,
    ));
    // Workflow awaiting manual special-quest confirmation -> MUST NEVER auto-resume!
    let mut manual_confirm_wf = wf.clone();
    manual_confirm_wf.awaiting_manual_confirmation = true;
    assert!(!can_resume_existing_chapter_workflow(
        &manual_confirm_wf,
        Some("wf-q1"),
        ChapterClearMode::FreeQueue,
        "team-1",
        None,
        &[301, 302, 405],
        false,
    ));

    // Activity-end pause maps to Deferred (daily reset) and MUST NOT count as failure / trip breaker.
    let outcome = map_chapter_clear_pause_outcome(&wf, now);
    assert!(matches!(outcome, TaskOutcome::Deferred { .. }));
    let mut sched = SchedulerState::default();
    sched.phase = SchedulerPhase::Running;
    apply_task_outcome(&mut sched, "zero_ap_chapter_clear", outcome, now);
    let entry = sched
        .tasks
        .iter()
        .find(|t| t.id == "zero_ap_chapter_clear")
        .unwrap();
    assert_eq!(entry.consecutive_failures, 0);
    assert_eq!(sched.consecutive_global_failures, 0);
    assert_ne!(sched.phase, SchedulerPhase::CircuitBroken);
}
