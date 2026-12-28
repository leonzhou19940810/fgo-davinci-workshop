use super::engine::{
    ap_recovery_ready_at, apply_task_outcome, compute_safe_cycle_runs, evaluate_task_readiness,
    mark_interrupted_on_load, next_cn_daily_reset, next_cn_midnight_reset, pick_next_decision, projected_ap,
    SchedulerDecision, TaskOutcome, TaskReadiness,
};
use super::model::{
    ScheduledTaskKind, SchedulerPhase, SchedulerPolicy, SchedulerState, TaskStatus,
    TerminalHudSnapshot, HUD_FRESHNESS_SECS, SECONDS_PER_AP,
};
use super::runtime::{cn_daily_friend_summon::DailyResult, friend_summon_outcome};
use crate::screen::TerminalHudReading;

fn make_hud(captured_at: i64, ap: u32, max: u32, pods: Option<u32>) -> TerminalHudSnapshot {
    TerminalHudSnapshot::from_reading(
        TerminalHudReading {
            on_terminal: true,
            ap_current: Some(ap),
            ap_max: Some(max),
            storm_pods: pods,
            storm_pods_max: pods.map(|_| 9),
            storm_pods_slot_state: Default::default(),
            master_level: Some(186),
            master_level_cap: Some(190),
            evidence: format!("AP {ap}/{max}"),
        },
        captured_at,
        "A".into(),
        1,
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
        pick_next_decision(&state, now, None),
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
        pick_next_decision(&state, now, None),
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
        pick_next_decision(&state, now, None),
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
    let sleep_decision = pick_next_decision(&state, now, None);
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
        pick_next_decision(&state, now, None),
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
        pick_next_decision(&state, now, None),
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
        pick_next_decision(&state, now + 30, None),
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
        "message": "连续 3 关确认非 0 AP，当前没有首通 0 AP 活动，已暂停。要继续请重新开始并勾选「照常消耗体力」"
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

    let mut bond_pause = serde_json::to_value(&manual_confirm_wf).unwrap();
    bond_pause["pausedByActivityEnd"] = false.into();
    bond_pause["bondRotation"] = serde_json::json!({
        "enabled": true, "mode": "listed", "rotations": 2, "advice": {},
        "blocked": "候补用尽", "canContinueWithoutRotation": true
    });
    let bond_pause: ChapterClearWorkflow = serde_json::from_value(bond_pause).unwrap();
    assert!(!can_resume_existing_chapter_workflow(
        &bond_pause,
        Some("wf-q1"),
        ChapterClearMode::FreeQueue,
        "team-1",
        None,
        &[301, 302, 405],
        false,
    ));
    assert!(matches!(map_chapter_clear_pause_outcome(&bond_pause, now),
        TaskOutcome::FatalSafetyPause { reason } if reason == "候补用尽"));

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

fn pod_task(activity_storm_pods: Option<u32>) -> super::model::ScheduledTaskEntry {
    let mut task = super::model::default_tasks()
        .into_iter()
        .find(|task| task.kind == ScheduledTaskKind::StormPodClear)
        .unwrap();
    task.enabled = true;
    task.config.project_id = Some("caster".into());
    task.config.quest_id = Some(700);
    task.config.activity_storm_pods = activity_storm_pods;
    task.config.min_storm_pods = activity_storm_pods.unwrap_or(1);
    task
}

#[test]
fn p20_alone_accepts_grand_teams_and_never_inherits_resource_spending_or_navigation() {
    use super::runtime::build_scheduled_battle_config;

    let project: crate::Project = serde_json::from_value(serde_json::json!({
        "id": "caster", "name": "术冠", "advancedMode": true,
        "grandClass": "caster", "supportGrandMode": true,
        "grandServants": [{"slotIndex": 0, "servantId": 42}],
        "useTeapot": true, "useStormPod": true, "repeatMode": "infinite",
        "apRecoveryItems": ["gold", "silver", "bronze", "copper", "rainbow"],
        "stormPodRestock": {"enabled": true, "maxPurchases": 3, "maxManaPrisms": 300},
        "bondRotation": {"enabled": true}, "autoDreamfire": {"enabled": true},
        "activityQuest": {"questId": 999, "ap": 40, "stormPods": 1}
    }))
    .unwrap();
    for cost in [Some(0), Some(1), None] {
        let task = pod_task(cost);
        let config = build_scheduled_battle_config(&project, &task, 3, false).unwrap();
        assert!(config.scheduler_zero_spend);
        assert_eq!(config.grand_class, crate::GrandClass::Caster);
        assert_eq!(config.grand_servants[0].servant_id, Some(42));
        assert!(config.support_grand_mode);
        assert_eq!(config.max_mission_runs, Some(3));
        assert!(config.repeat_mission);
        assert!(config.ap_recovery_items.is_empty());
        assert_eq!(config.use_storm_pod, cost.is_none());
        assert!(!config.use_teapot);
        assert!(config.storm_pod_restock.is_none() && config.bond_rotation.is_none());
        assert!(config.auto_dreamfire.is_none() && config.maintenance_id.is_none());
        assert!(config.activity_quest.is_none());
        assert!(config.rank_up_quest.is_none() && config.interlude.is_none());
        assert!(!config.chapter_clear && !config.story_clear && !config.story_support_only);
    }
    for kind in [
        ScheduledTaskKind::NaturalApFarm,
        ScheduledTaskKind::ZeroApChapterClear,
    ] {
        let mut task = pod_task(Some(1));
        task.kind = kind;
        assert!(build_scheduled_battle_config(&project, &task, 1, false).is_err());
        let ordinary =
            crate::commands::projects::new_project("普通".into(), false, crate::GrandClass::Saber);
        let config = build_scheduled_battle_config(&ordinary, &task, 1, false).unwrap();
        assert!(!config.repeat_mission && !config.use_storm_pod);
        assert_eq!(task.battle_route(), super::model::BattleRoute::Chapter);
    }
}

#[test]
fn old_scheduler_json_stays_on_chapter_route_and_zero_pod_activity_round_trips() {
    use super::model::BattleRoute;
    let mut state: SchedulerState = serde_json::from_value(serde_json::json!({
        "tasks": [{
            "id": "storm_pod_clear", "kind": "stormPodClear", "title": "清罐",
            "description": "", "enabled": true, "priority": 20, "resumePolicy": "restart",
            "config": {"projectId": "caster", "questId": 93040401, "minStormPods": 3}
        }]
    }))
    .unwrap();
    state.normalize();
    let task = state
        .tasks
        .iter_mut()
        .find(|t| t.id == "storm_pod_clear")
        .unwrap();
    assert_eq!(task.title, "清罐");
    assert_eq!(task.battle_route(), BattleRoute::Chapter);
    assert_eq!(task.pods_per_run(), 1);
    for storm_pods in [0, 1] {
        task.config.activity_storm_pods = Some(storm_pods);
        let wire = serde_json::to_value(&task).unwrap();
        assert_eq!(wire["config"]["activityStormPods"], storm_pods);
        let saved: super::model::ScheduledTaskEntry = serde_json::from_value(wire).unwrap();
        assert_eq!(saved.battle_route(), BattleRoute::Activity { storm_pods });
        assert_eq!(saved.pods_per_run(), storm_pods);
    }
}

#[test]
fn legacy_storm_pod_task_title_upgrades_to_grand_duel_label_on_normalize() {
    let mut state: SchedulerState = serde_json::from_value(serde_json::json!({
        "tasks": [{
            "id": "storm_pod_clear", "kind": "stormPodClear", "title": "白纸化风暴罐日常清理",
            "description": "", "enabled": false, "priority": 20, "resumePolicy": "restart",
            "config": {}
        }]
    }))
    .unwrap();
    state.normalize();
    let task = state
        .tasks
        .iter()
        .find(|t| t.id == "storm_pod_clear")
        .unwrap();
    assert_eq!(task.title, "白纸化 / 冠位戴冠战（风暴罐清理）");
}

#[test]
fn zero_pod_activity_uses_only_ap_for_dispatch_repeats_and_sleep() {
    use super::runtime::{finish_pod_runs, plan_pod_runs, BattleResult};
    let now = 1_796_700_000;
    let mut task = pod_task(Some(0));
    task.config.min_storm_pods = 3; // A stale threshold cannot turn a free entry into a paid one.
    task.config.ap_cost = 20;
    task.config.min_ap_to_start = 20;
    for pods in [None, Some(0), Some(2)] {
        let hud = make_hud(now, 65, 149, pods);
        let mut state = SchedulerState {
            tasks: vec![task.clone()],
            hud: Some(hud.clone()),
            ..Default::default()
        };
        assert_eq!(
            pick_next_decision(&state, now, None),
            SchedulerDecision::RunNow {
                task_id: task.id.clone(),
                manual: false,
            }
        );
        assert_eq!(plan_pod_runs(&task, 65, pods, now), Ok(3));
        assert_eq!(plan_pod_runs(&task, 149, pods, now), Ok(3));
        let (outcome, updated) = finish_pod_runs(
            &task,
            &hud,
            65,
            BattleResult {
                completed: 3,
                ap_cost: 20,
                pods_per_run: 0,
            },
            now,
        );
        assert_eq!(updated.ap_current, Some(5));
        assert_eq!(updated.storm_pods, pods);
        let wake = now + 15 * SECONDS_PER_AP;
        assert!(
            matches!(outcome, TaskOutcome::Succeeded { next_run_at: Some(t), .. } if t == wake)
        );
        state.hud = Some(updated);
        assert!(
            matches!(pick_next_decision(&state, now, None), SchedulerDecision::SleepUntil { wake_at, .. } if wake_at == wake)
        );
        assert!(
            matches!(plan_pod_runs(&task, 5, pods, now), Err(TaskOutcome::Deferred { wake_at, .. }) if wake_at == wake)
        );
    }
}

#[test]
fn permanent_grand_and_chapter_runs_consume_one_pod_and_wait_for_reset() {
    use super::runtime::{finish_pod_runs, plan_pod_runs, BattleResult};
    let now = 1_796_700_000;
    for task in [pod_task(Some(1)), pod_task(None)] {
        let hud = make_hud(now, 149, 149, Some(2));
        assert_eq!(plan_pod_runs(&task, 149, Some(2), now), Ok(2));
        assert_eq!(plan_pod_runs(&task, 45, Some(2), now), Ok(1));
        let (outcome, updated) = finish_pod_runs(
            &task,
            &hud,
            149,
            BattleResult {
                completed: 2,
                ap_cost: 40,
                pods_per_run: 1,
            },
            now,
        );
        assert_eq!(updated.ap_current, Some(69));
        assert_eq!(updated.storm_pods, Some(0));
        let reset = next_cn_daily_reset(now);
        assert!(
            matches!(outcome, TaskOutcome::Succeeded { next_run_at: Some(t), .. } if t == reset)
        );
        assert!(
            matches!(plan_pod_runs(&task, 149, Some(0), now), Err(TaskOutcome::Deferred { wake_at, .. }) if wake_at == reset)
        );
        assert!(
            matches!(plan_pod_runs(&task, 149, None, now), Err(TaskOutcome::Deferred { wake_at, .. }) if wake_at == now + HUD_FRESHNESS_SECS + 1)
        );
        let state = SchedulerState {
            tasks: vec![task],
            hud: Some(updated),
            ..Default::default()
        };
        assert!(
            matches!(pick_next_decision(&state, now, None), SchedulerDecision::SleepUntil { wake_at, .. } if wake_at == reset)
        );
    }
}

#[test]
fn discounted_activity_updates_hud_at_the_entered_price_without_raising_the_saved_limit() {
    use super::runtime::{finish_pod_runs, BattleResult};
    let now = 1_796_700_000;
    let task = pod_task(Some(1));
    let hud = make_hud(now, 100, 149, Some(3));
    for pods_per_run in [0, 1] {
        let (_, updated) = finish_pod_runs(
            &task,
            &hud,
            100,
            BattleResult {
                completed: 2,
                ap_cost: 20,
                pods_per_run,
            },
            now,
        );
        assert_eq!(updated.ap_current, Some(60));
        assert_eq!(updated.storm_pods, Some(3 - 2 * pods_per_run));
        assert_eq!(
            (task.config.ap_cost, task.config.activity_storm_pods),
            (40, Some(1))
        );
    }
}

#[test]
fn activity_start_requires_matching_entered_route_and_preserves_discounted_receipts() {
    use super::runtime::verified_activity_route;
    use crate::commands::automation::cn_bond_workflow::BondRoute;
    let mut route: BondRoute = serde_json::from_value(serde_json::json!({
        "token": "verified", "questId": 700, "ap": 20, "title": "活动",
        "activity": {"kind": "grand", "stormPods": 0},
        "serial": "test", "enteredAt": 100, "ember": false
    }))
    .unwrap();
    assert!(verified_activity_route(None, 700, 40, 1).is_err());
    for kind in ["grand", "raid"] {
        route.activity.as_mut().unwrap().kind = kind.into();
        assert_eq!(
            verified_activity_route(Some(route.clone()), 700, 20, 0).unwrap(),
            ("verified".into(), 20, 0)
        );
    }
    assert!(verified_activity_route(Some(route.clone()), 701, 20, 0).is_err());
    assert!(verified_activity_route(Some(route.clone()), 700, 40, 0).is_err());
    route.awaiting_entry = true;
    assert!(verified_activity_route(Some(route.clone()), 700, 20, 0).is_err());
    route.awaiting_entry = false;
    route.activity.as_mut().unwrap().storm_pods = 1;
    assert!(verified_activity_route(Some(route.clone()), 700, 20, 0).is_err());
    assert_eq!(
        verified_activity_route(Some(route.clone()), 700, 20, 1).unwrap(),
        ("verified".into(), 20, 1)
    );
    let project =
        crate::commands::projects::new_project("普通".into(), false, crate::GrandClass::Caster);
    let config =
        super::runtime::build_scheduled_battle_config(&project, &pod_task(Some(1)), 2, false)
            .unwrap();
    use crate::commands::automation::cn_battle_maintenance::checkpoint_pods;
    assert_eq!(checkpoint_pods(&config, Some(&route), false), 0);
    assert_eq!(checkpoint_pods(&config, Some(&route), true), 1);
    route.activity = None;
    assert!(verified_activity_route(Some(route), 700, 20, 1).is_err());
}

#[test]
fn scheduled_commands_block_spells_in_ordinary_grand_and_legacy_turns() {
    use crate::commands::automation::check_scheduled_commands;
    use crate::commands::projects::ConfigExportEntry;
    use serde_json::json;
    let spell =
        json!({"id": "cs", "type": "commandSpell", "spell": "restore", "target": "servant_1"});
    let mut entry: ConfigExportEntry = serde_json::from_value(json!({
        "project": {"id": "ordinary", "name": "普通"},
        "battleScenes": [{"id": "one", "turns": [{"id": "1", "preparationActions": [spell]}]}]
    }))
    .unwrap();
    assert!(check_scheduled_commands(&entry).is_err());
    entry.battle_scenes.clear();
    entry.project.advanced_mode = true;
    assert!(check_scheduled_commands(&entry).is_ok());
    for scene in [
        json!({"id": "control", "controlActions": [spell]}),
        json!({"id": "turn", "turns": [{"id": "1", "actions": [spell]}]}),
        json!({"id": "legacy", "startupActions": [spell]}),
        json!({"id": "rule", "rules": [{"id": "1", "actions": [spell]}]}),
    ] {
        entry.advanced_battle_scenes = vec![serde_json::from_value(scene).unwrap()];
        assert!(check_scheduled_commands(&entry)
            .unwrap_err()
            .contains("令咒"));
    }
}

#[tokio::test]
async fn scheduled_start_owns_the_checked_commands_across_a_concurrent_edit() {
    use super::runtime::prepare_scheduled_start;
    use crate::commands::{automation::BattleStart, projects::ConfigExportEntry};
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("snapshot.json");
    let mut entry = json!({
        "project": {"id":"caster", "name":"术冠", "advancedMode":true,
            "grandClass":"caster", "grandServants":[{"slotIndex":0, "servantId":42}]},
        "advancedBattleScenes": [{"id":"checked", "turns":[{"id":"1","actions":[]}]}]
    });
    std::fs::write(&file, entry.to_string()).unwrap();
    let read =
        || -> ConfigExportEntry { serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap() };
    let task = pod_task(Some(1));
    let (prepared, token) = prepare_scheduled_start(read(), &task, 2, false, async {
        // The editor saves while navigation is waiting for the support screen.
        std::thread::scope(|scope| {
            scope.spawn(|| {
                entry["project"]["name"] = json!("修改后");
                entry["advancedBattleScenes"][0]["turns"][0]["actions"] = json!([
                    {"id":"cs","type":"commandSpell","spell":"restore","target":"servant_1"}
                ]);
                std::fs::write(&file, entry.to_string()).unwrap();
            });
        });
        Ok("verified")
    })
    .await
    .unwrap();
    assert_eq!(token, "verified");
    let rejected = prepare_scheduled_start::<()>(read(), &task, 2, false, async {
        panic!("含令咒的新版指令不能进入关卡")
    })
    .await;
    assert!(
        matches!(rejected, Err(TaskOutcome::FatalSafetyPause { reason }) if reason.contains("令咒"))
    );
    let BattleStart::Scheduled { config, snapshot } = prepared else {
        panic!("调度启动不能走重新加载队伍的桌面入口");
    };
    assert!(config.scheduler_zero_spend);
    assert_eq!(snapshot.project.name, "术冠");
    assert!(snapshot.advanced_battle_scenes[0].turns[0]
        .actions
        .is_empty());
}

#[tokio::test]
async fn invalid_grand_lineups_fail_before_any_scheduler_entry() {
    use super::runtime::prepare_scheduled_start;
    use serde_json::json;
    let mut entry_clicks = 0;
    for (class, servants) in [
        ("caster", json!([])),
        (
            "lancer",
            json!([{"slotIndex":0, "servantId":42, "role":"single"}]),
        ),
    ] {
        let snapshot = serde_json::from_value(json!({
            "project":{"id":"caster","name":"戴冠","advancedMode":true,
                       "grandClass":class,"grandServants":servants}
        }))
        .unwrap();
        let result = prepare_scheduled_start(snapshot, &pod_task(Some(1)), 1, false, async {
            entry_clicks += 1;
            Ok(())
        })
        .await;
        assert!(matches!(result, Err(TaskOutcome::Failed { .. })), "{class}");
    }
    assert_eq!(entry_clicks, 0);
}

fn activity(id: u32, ap: u32, storm_pods: u32) -> crate::commands::quest_guide::ActivityQuest {
    crate::commands::quest_guide::ActivityQuest {
        quest_id: id,
        title: "术冠Ⅰ".into(),
        war: "冠位戴冠战".into(),
        spot: String::new(),
        recommend_lv: None,
        kind: "grand".into(),
        ap,
        storm_pods,
    }
}

#[test]
fn pod_target_drafts_follow_costs_but_preserve_custom_thresholds_and_team() {
    use super::pod_target_draft;
    let original = pod_task(None).config;
    let free = pod_target_draft(original.clone(), Some(activity(700, 20, 0)));
    assert_eq!(free.quest_id, Some(700));
    assert_eq!(free.quest_label.as_deref(), Some("术冠Ⅰ"));
    assert_eq!(
        (free.ap_cost, free.min_ap_to_start, free.min_storm_pods),
        (20, 20, 0)
    );
    assert_eq!(free.activity_storm_pods, Some(0));
    let paid = pod_target_draft(free, Some(activity(701, 40, 1)));
    assert_eq!(
        (paid.ap_cost, paid.min_ap_to_start, paid.min_storm_pods),
        (40, 40, 1)
    );
    assert_eq!(paid.activity_storm_pods, Some(1));
    let manual = pod_target_draft(paid, None);
    assert_eq!(
        (
            manual.quest_id,
            manual.quest_label,
            manual.activity_storm_pods
        ),
        (None, None, None)
    );
    assert_eq!(
        (manual.ap_cost, manual.min_storm_pods),
        (original.ap_cost, original.min_storm_pods)
    );
    let mut custom = original;
    custom.min_ap_to_start = 85;
    custom.min_storm_pods = 3;
    custom.max_runs_per_cycle = 7;
    for target in [Some(activity(700, 20, 0)), Some(activity(701, 40, 1)), None] {
        custom = pod_target_draft(custom, target);
        custom.normalize_farm_inputs(ScheduledTaskKind::StormPodClear);
        assert_eq!(custom.project_id.as_deref(), Some("caster"));
        assert_eq!(
            (
                custom.min_ap_to_start,
                custom.min_storm_pods,
                custom.max_runs_per_cycle
            ),
            (85, 3, 7)
        );
    }
    custom.ap_cost = 0;
    custom.min_ap_to_start = 0;
    custom.min_storm_pods = 0;
    custom.max_runs_per_cycle = 0;
    custom.normalize_farm_inputs(ScheduledTaskKind::StormPodClear);
    assert_eq!(
        (
            custom.ap_cost,
            custom.min_ap_to_start,
            custom.min_storm_pods,
            custom.max_runs_per_cycle
        ),
        (40, 40, 1, 3)
    );
}

#[test]
fn expired_or_rolled_grand_disables_only_the_original_task_and_never_switches_cost() {
    use super::runtime::activity_lookup_failure;
    use crate::commands::quest_guide::ActivityQuestRollover;
    let now = 1_796_700_000;
    for successor in [
        None,
        Some(ActivityQuestRollover {
            expired_title: "术冠Ⅰ".into(),
            successor: activity(701, 40, 1),
            message: "当前开放版费用为 40 AP / 1 风暴罐".into(),
        }),
    ] {
        let has_successor = successor.is_some();
        let mut p20 = pod_task(Some(0));
        p20.manual_run_requested = true;
        p20.consecutive_failures = 2;
        let mut other = pod_task(None);
        other.kind = ScheduledTaskKind::NaturalApFarm;
        other.id = "natural_ap_farm".into();
        let mut state = SchedulerState {
            tasks: vec![p20, other],
            phase: SchedulerPhase::Running,
            consecutive_global_failures: 2,
            hud: Some(make_hud(now, 149, 149, None)),
            ..Default::default()
        };
        let expired = activity_lookup_failure(
            700,
            "此活动关卡已结束，请刷新目录选择当前开放关卡".into(),
            successor,
        );
        apply_task_outcome(&mut state, "storm_pod_clear", expired.clone(), now);
        let task = &state.tasks[0];
        assert!(!task.enabled && !task.manual_run_requested);
        assert!(task.last_message.contains("重新选关"));
        assert_eq!(task.last_message.contains("1 风暴罐"), has_successor);
        assert_eq!(
            (task.config.quest_id, task.config.activity_storm_pods),
            (Some(700), Some(0))
        );
        assert_eq!(
            (task.consecutive_failures, state.consecutive_global_failures),
            (2, 2)
        );
        assert_eq!(state.phase, SchedulerPhase::Running);
        assert_eq!(
            pick_next_decision(&state, now, None),
            SchedulerDecision::RunNow {
                task_id: "natural_ap_farm".into(),
                manual: false,
            }
        );
        state.tasks[0] = pod_task(Some(1));
        state.tasks[0].config.quest_id = Some(701);
        apply_task_outcome(&mut state, "storm_pod_clear", expired, now);
        assert!(state.tasks[0].enabled);
    }
}

#[test]
fn transient_catalog_failure_backs_off_but_a_confirmed_rollover_does_not_retry() {
    use super::runtime::activity_lookup_failure;
    let now = 1_796_700_000;
    let mut state = SchedulerState {
        tasks: vec![pod_task(Some(0))],
        ..Default::default()
    };
    let transient = activity_lookup_failure(700, "关卡目录未加载".into(), None);
    apply_task_outcome(&mut state, "storm_pod_clear", transient, now);
    assert!(state.tasks[0].enabled);
    assert_eq!(state.tasks[0].next_run_at, Some(now + 300));
    assert_eq!(state.consecutive_global_failures, 1);
    // The catalog itself confirmed expiry, even if refreshing the successor fails.
    let expired = activity_lookup_failure(700,
        "原「术冠Ⅰ」限时时段已结束，当前开放版费用为 40 AP / 1 风暴罐；请先停止当前任务，再到运行设置重新选择当前开放关卡后开始".into(), None);
    apply_task_outcome(&mut state, "storm_pod_clear", expired, now + 300);
    assert!(!state.tasks[0].enabled);
    assert_eq!(state.tasks[0].next_run_at, None);
    assert_eq!(state.consecutive_global_failures, 1);
}

#[test]
fn fresh_partial_hud_yields_to_farming_until_stale_then_refreshes_once() {
    let now = 1_796_700_000;
    let mut state = SchedulerState::default();
    for task in &mut state.tasks {
        match task.kind {
            ScheduledTaskKind::StormPodClear => *task = pod_task(Some(1)),
            ScheduledTaskKind::NaturalApFarm => {
                task.enabled = true;
                task.config.project_id = Some("ordinary".into());
                task.config.quest_id = Some(93040401);
            }
            _ => {}
        }
    }
    assert_eq!(
        pick_next_decision(&state, now, None),
        SchedulerDecision::RunNow {
            task_id: "terminal_hud_check".into(),
            manual: false,
        }
    );
    state.hud = Some(make_hud(now, 149, 149, None));
    apply_task_outcome(
        &mut state,
        "terminal_hud_check",
        TaskOutcome::Succeeded {
            message: "AP 149/149".into(),
            next_run_at: Some(now + 900),
        },
        now,
    );
    for when in [now + 1, now + 2] {
        assert_eq!(
            pick_next_decision(&state, when, None),
            SchedulerDecision::RunNow {
                task_id: "natural_ap_farm".into(),
                manual: false,
            }
        );
    }
    state
        .tasks
        .iter_mut()
        .find(|t| t.kind == ScheduledTaskKind::NaturalApFarm)
        .unwrap()
        .enabled = false;
    let refresh = now + HUD_FRESHNESS_SECS + 1;
    assert!(matches!(pick_next_decision(&state, now+3, None),
        SchedulerDecision::SleepUntil { wake_at, .. } if wake_at == refresh));
    assert_eq!(
        pick_next_decision(&state, refresh, None),
        SchedulerDecision::RunNow {
            task_id: "terminal_hud_check".into(),
            manual: false,
        }
    );
}

#[test]
fn scheduler_pending_activity_precedes_p10_and_recovers_only_the_submitted_run() {
    use super::runtime::BattlePlan;
    let now = 1_796_700_000;
    let mut state = SchedulerState::default();
    state.tasks[1] = pod_task(Some(1));
    let recover = SchedulerDecision::RunNow {
        task_id: "storm_pod_clear".into(),
        manual: false,
    };
    let refresh = SchedulerDecision::RunNow {
        task_id: "terminal_hud_check".into(),
        manual: false,
    };
    for hud in [
        None,
        Some(make_hud(now - HUD_FRESHNESS_SECS - 1, 0, 149, Some(0))),
        Some(make_hud(now, 0, 149, Some(0))),
    ] {
        state.hud = hud;
        assert_eq!(pick_next_decision(&state, now, Some(700)), recover);
        assert_eq!(pick_next_decision(&state, now, Some(701)), refresh);
        assert_eq!(pick_next_decision(&state, now, None), refresh);
    }
    let project =
        crate::commands::projects::new_project("普通".into(), false, crate::GrandClass::Caster);
    let config = super::runtime::build_scheduled_battle_config(
        &project,
        &state.tasks[1],
        BattlePlan::RecoverEntry.runs(),
        false,
    )
    .unwrap();
    assert_eq!(config.max_mission_runs, Some(1));
    assert!(!config.repeat_mission && config.scheduler_zero_spend);
    state.tasks[0].next_run_at = Some(now + 900);
    state.hud = None;
    assert_eq!(pick_next_decision(&state, now, None), refresh);
    apply_task_outcome(
        &mut state,
        "storm_pod_clear",
        TaskOutcome::Failed {
            reason: "未核对到助战页".into(),
        },
        now,
    );
    assert!(matches!(pick_next_decision(&state, now + 1, Some(700)),
        SchedulerDecision::SleepUntil { wake_at, .. } if wake_at == now + 300));
    assert_eq!(pick_next_decision(&state, now + 300, Some(700)), recover);
    state.tasks[1] = pod_task(None);
    assert_eq!(pick_next_decision(&state, now, Some(700)), refresh);
}

#[test]
fn scheduler_fresh_missing_ap_and_pods_allows_two_lower_priority_rounds() {
    let now = 1_796_700_000;
    let mut state = SchedulerState::default();
    for task in &mut state.tasks {
        task.enabled = true;
        match task.kind {
            ScheduledTaskKind::StormPodClear => *task = pod_task(Some(1)),
            ScheduledTaskKind::NaturalApFarm => {
                task.config.project_id = Some("ordinary".into());
                task.config.quest_id = Some(93040401);
            }
            ScheduledTaskKind::ZeroApChapterClear => {
                task.config.project_id = Some("story".into());
                task.config.chapter_id = Some(9135);
            }
            _ => {}
        }
    }
    let mut hud = make_hud(now, 0, 149, None);
    hud.ap_current = None;
    hud.ap_max = None;
    state.hud = Some(hud);
    let finish = |state: &mut SchedulerState, id, at| {
        apply_task_outcome(
            state,
            id,
            TaskOutcome::Succeeded {
                message: "完成".into(),
                next_run_at: Some(now + 900),
            },
            at,
        )
    };
    finish(&mut state, "terminal_hud_check", now);
    for (at, id) in [
        (now + 1, "zero_ap_chapter_clear"),
        (now + 2, "daily_friend_summon"),
    ] {
        assert_eq!(
            pick_next_decision(&state, at, None),
            SchedulerDecision::RunNow {
                task_id: id.into(),
                manual: false
            }
        );
        finish(&mut state, id, at);
    }
    let refresh = now + HUD_FRESHNESS_SECS + 1;
    assert!(matches!(pick_next_decision(&state, now + 3, None),
        SchedulerDecision::SleepUntil { wake_at, .. } if wake_at == refresh));
    assert_eq!(
        pick_next_decision(&state, refresh, None),
        SchedulerDecision::RunNow {
            task_id: "terminal_hud_check".into(),
            manual: false
        }
    );
}

#[test]
fn friend_summon_inventory_defers_without_tripping_global_breaker_and_syncs_pod_wait_reason() {
    use super::engine::sync_waiting_task_messages;

    let now = 1_797_480_800i64;
    let outcome = friend_summon_outcome(Ok(DailyResult::InventoryFull { return_error: None }), now);
    assert!(matches!(&outcome, TaskOutcome::Deferred { wake_at, reason }
        if *wake_at == now + 3600 && reason.contains("仓库已满") && reason.contains("1 小时")));
    let mut state = SchedulerState::default();
    state.phase = SchedulerPhase::Running;
    state.hud = Some(TerminalHudSnapshot {
        serial: Some("A".into()),
        selection_revision: Some(1),
        captured_at: now,
        on_terminal: true,
        ap_current: Some(150),
        ap_max: Some(150),
        storm_pods: None,
        storm_pods_max: None,
        storm_pods_slot_state: Default::default(),
        master_level: None,
        master_level_cap: None,
        estimated_ap_full_at: Some(now),
        evidence: "终端 HUD：AP 150/150".into(),
    });
    if let Some(hud_task) = state.tasks.iter_mut().find(|t| t.id == "terminal_hud_check") {
        hud_task.last_message = "终端 HUD：AP 150/150".into();
    }
    if let Some(pod) = state.tasks.iter_mut().find(|t| t.id == "storm_pod_clear") {
        pod.enabled = true;
        pod.config.project_id = Some("rider".into());
        pod.config.quest_id = Some(94149837);
        pod.config.activity_storm_pods = Some(1);
    }

    state.tasks.iter_mut().find(|t| t.id == "daily_friend_summon").unwrap().enabled = true;
    apply_task_outcome(&mut state, "daily_friend_summon", outcome, now);
    assert_eq!(state.consecutive_global_failures, 0);
    assert_eq!(state.phase, SchedulerPhase::Running);
    let summon = state.tasks.iter().find(|t| t.id == "daily_friend_summon").unwrap();
    assert_eq!(summon.consecutive_failures, 0);
    assert_eq!(summon.next_run_at, Some(now + 3600));

    sync_waiting_task_messages(&mut state, now);
    let summon = state.tasks.iter().find(|t| t.id == "daily_friend_summon").unwrap();
    assert!(summon.last_message.contains("仓库已满"));
    let pod = state.tasks.iter().find(|t| t.id == "storm_pod_clear").unwrap();
    assert!(pod.last_message.contains("风暴罐"), "unexpected pod message: {}", pod.last_message);
    let hud_task = state.tasks.iter().find(|t| t.id == "terminal_hud_check").unwrap();
    assert_eq!(hud_task.last_message, "终端 HUD：AP 150/150");

    // Genuine device/transport error still counts as Failed.
    let fatal = friend_summon_outcome(Err("ADB 设备已断开".into()), now);
    assert!(matches!(fatal, TaskOutcome::Failed { .. }));
}

#[test]
fn free_friend_reset_is_strictly_next_0005_in_utc8() {
    let at = |s| chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp();
    let today = at("2026-12-08T00:05:00+08:00");
    let tomorrow = at("2026-12-09T00:05:00+08:00");
    for now in [
        at("2026-12-07T23:59:00+08:00"),
        at("2026-12-08T00:01:00+08:00"),
        today - 1,
    ] {
        assert_eq!(next_cn_midnight_reset(now), today);
    }
    for now in [today, at("2026-12-08T00:06:00+08:00")] {
        assert_eq!(next_cn_midnight_reset(now), tomorrow);
    }
}

#[test]
fn free_friend_success_sleeps_until_reset_and_failures_do_not_claim_success() {
    let now = 1_797_480_800;
    for (claimed, already_claimed, expected) in [
        (2, 0, "已领取 2 个"),
        (0, 2, "均已领取"),
        (1, 1, "另有 1 个"),
    ] {
        let outcome = friend_summon_outcome(
            Ok(DailyResult::Completed {
                claimed,
                already_claimed,
            }),
            now,
        );
        let reset = next_cn_midnight_reset(now);
        assert!(
            matches!(&outcome, TaskOutcome::Succeeded { message, next_run_at }
            if message.contains(expected) && message.contains("00:05") && *next_run_at == Some(reset))
        );
        let mut state = SchedulerState::default();
        state.phase = SchedulerPhase::Running;
        for task in &mut state.tasks {
            task.enabled = task.kind == ScheduledTaskKind::DailyFriendSummon;
        }
        apply_task_outcome(&mut state, "daily_friend_summon", outcome, now);
        assert!(matches!(pick_next_decision(&state, reset - 1, None),
            SchedulerDecision::SleepUntil { wake_at, .. } if wake_at == reset));
        assert_eq!(
            pick_next_decision(&state, reset, None),
            SchedulerDecision::RunNow {
                task_id: "daily_friend_summon".into(),
                manual: false
            }
        );
    }
    for failed in [
        Ok(DailyResult::Completed {
            claimed: 0,
            already_claimed: 0,
        }),
        Err("请确认游戏位于终端或召唤页".into()),
        Err("操作已停止".into()),
    ] {
        assert!(matches!(
            friend_summon_outcome(failed, now),
            TaskOutcome::Failed { .. }
        ));
    }
}

#[test]
fn free_friend_normalization_migrates_only_exact_legacy_copy() {
    fn task(state: &mut SchedulerState) -> &mut super::model::ScheduledTaskEntry {
        state
            .tasks
            .iter_mut()
            .find(|t| t.id == "daily_friend_summon")
            .unwrap()
    }
    let mut state = SchedulerState::default();
    let defaults = task(&mut state).clone();
    assert!(
        defaults.description.contains("终端")
            && defaults.description.contains("限时")
            && defaults.description.contains("免费 10 连")
            && defaults.description.contains("零花石")
    );
    assert!(defaults.last_message.contains("00:05"));
    let old = task(&mut state);
    old.enabled = true;
    old.next_run_at = Some(12345);
    old.description =
        "停留在国服友情点抽取主页时执行（为防误触圣晶石卡池，不从终端自动进入召唤页）".into();
    old.last_message = "需停留在国服友情点抽取主页后执行".into();
    state.normalize();
    let migrated = task(&mut state);
    assert_eq!(migrated.description, defaults.description);
    assert_eq!(migrated.last_message, defaults.last_message);
    assert!(migrated.enabled);
    assert_eq!(migrated.next_run_at, Some(12345));

    migrated.description = "每日 04:00（UTC+8）刷新后自动运行一次友情点召唤流程".into();
    migrated.last_message = "启用后按国服每日 04:00 刷新排程".into();
    state.normalize();
    assert_eq!(task(&mut state).description, defaults.description);
    assert_eq!(task(&mut state).last_message, defaults.last_message);
    task(&mut state).last_message =
        "当前不在友情点抽取主页（为防误触圣晶石卡池，请手动进入友情点页面后点「立即执行」）".into();
    state.normalize();
    assert_eq!(task(&mut state).last_message, defaults.last_message);
    task(&mut state).last_message = "每日友情点召唤已完成，等待次日 04:00 刷新".into();
    state.normalize();
    assert!(!task(&mut state).last_message.contains("04:00"));

    task(&mut state).description = "自定义友情点抽取主页说明".into();
    task(&mut state).last_message = "需停留在国服友情点抽取主页后执行（历史记录）".into();
    state.normalize();
    assert_eq!(task(&mut state).description, "自定义友情点抽取主页说明");
    assert_eq!(
        task(&mut state).last_message,
        "需停留在国服友情点抽取主页后执行（历史记录）"
    );
}

#[test]
fn friend_summon_unconfirmed_inventory_exit_pauses_before_the_next_hud_check() {
    let now = 1_797_480_800;
    let mut state = SchedulerState::default();
    state.phase = SchedulerPhase::Running;
    let p10 = "terminal_hud_check";
    let p50 = "daily_friend_summon";
    for task in &mut state.tasks {
        task.enabled = task.id == p10 || task.id == p50;
        if task.id == p50 {
            task.status = TaskStatus::Running;
        }
    }
    state.active_task_id = Some(p50.into());
    let next_hud = SchedulerDecision::RunNow {
        task_id: p10.into(),
        manual: false,
    };
    assert_eq!(pick_next_decision(&state, now, None), next_hud);
    let mut safe_exit = state.clone();
    let deferred =
        friend_summon_outcome(Ok(DailyResult::InventoryFull { return_error: None }), now);
    apply_task_outcome(&mut safe_exit, p50, deferred, now);
    assert_eq!(pick_next_decision(&safe_exit, now + 1, None), next_hud);

    let outcome = friend_summon_outcome(
        Ok(DailyResult::InventoryFull {
            return_error: Some("未能定位仓库提示的「关闭」".into()),
        }),
        now,
    );
    assert!(matches!(&outcome, TaskOutcome::FatalSafetyPause { reason }
        if reason.contains("仓库已满") && reason.contains("返回终端") && reason.contains("关闭")));
    apply_task_outcome(&mut state, p50, outcome, now);
    // Safety pauses share the stopped phase with the failure breaker but
    // bypass its failure counters and prevent the next P10 dispatch.
    assert_eq!(state.active_task_id, None);
    assert_eq!(state.next_wake_at, None);
    assert_eq!(state.consecutive_global_failures, 0);
    assert!(state.message.contains("安全闸") && !state.message.contains("连续失败"));
    for at in [now + 1, now + 3600] {
        assert!(matches!(
            pick_next_decision(&state, at, None),
            SchedulerDecision::CircuitBroken(_)
        ));
    }
    for task in state.tasks.iter().filter(|t| t.id == p10 || t.id == p50) {
        assert_eq!(task.consecutive_failures, 0);
        assert!(task.enabled);
        if task.id == p10 {
            assert_eq!(task.last_run_at, None);
        }
    }
}

#[test]
fn p50_submits_one_gesture_under_the_same_lock_as_scheduler_stop() {
    use crate::device_operation::OperationCancellation;
    use std::sync::atomic::Ordering;
    let store = super::SchedulerStore::default();
    let lease = OperationCancellation::default();
    let stop = store.0.lock().unwrap().cancel.clone();
    let mut taps = 0;
    store
        .input_if_active(&stop, &lease, || {
            assert!(matches!(
                store.0.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ));
            taps += 1;
            Ok(())
        })
        .unwrap();
    store
        .0
        .lock()
        .unwrap()
        .cancel
        .store(true, Ordering::Relaxed);
    assert!(!lease.is_cancelled());
    assert!(store
        .input_if_active(&stop, &lease, || {
            taps += 1;
            Ok(())
        })
        .is_err());
    assert_eq!(taps, 1);
}

#[test]
fn p25_migration_priority_and_waiting_leave_p40_and_p50_runnable() {
    let now = 1_796_700_000;
    let mut old = SchedulerState::default();
    old.tasks.retain(|t| t.kind != ScheduledTaskKind::StoryPush);
    old.tasks[1].config.project_id = Some("original".into());
    old.tasks[1].total_runs = 42;
    old.tasks[1].consecutive_failures = 2;
    let mut raw = serde_json::to_value(old).unwrap();
    for task in raw["tasks"].as_array_mut().unwrap() {
        task["config"]
            .as_object_mut()
            .unwrap()
            .remove("storyUniversalAuto");
    }
    let mut state: SchedulerState = serde_json::from_value(raw).unwrap();
    state.normalize();
    state.normalize();
    assert_eq!(
        state.tasks.iter().map(|t| t.priority).collect::<Vec<_>>(),
        [10, 20, 25, 30, 40, 50]
    );
    assert_eq!(
        state.tasks[1].config.project_id.as_deref(),
        Some("original")
    );
    assert_eq!(
        (
            state.tasks[1].total_runs,
            state.tasks[1].consecutive_failures
        ),
        (42, 2)
    );
    let mut task = state.tasks[2].clone();
    assert_eq!(task.id, "main_story_push");
    assert!(!task.enabled && !task.config.story_universal_auto);
    assert_eq!(task.config.pause_on_special_quests, Some(true));
    state.select_device(Some("A".into()), 1);
    task.enabled = true;
    assert!(matches!(
        evaluate_task_readiness(&task, &state, now),
        TaskReadiness::Blocked(_)
    ));
    task.config.project_id = Some("team".into());
    for chapter in [None, Some(0), Some(311), Some(9000)] {
        task.config.chapter_id = chapter;
        assert!(matches!(
            evaluate_task_readiness(&task, &state, now),
            TaskReadiness::Blocked(_)
        ));
    }
    task.config.chapter_id = Some(108);
    task.config.ap_reserve = 5;
    task.story_next_ap = Some(15);
    assert_eq!(
        evaluate_task_readiness(&task, &state, now),
        TaskReadiness::NeedsHudRefresh
    );
    state.tasks[0].next_run_at = Some(now + 3600);
    state.tasks[2] = task;
    state.tasks[2].manual_run_requested = true;
    assert_eq!(
        pick_next_decision(&state, now, None),
        SchedulerDecision::RunNow {
            task_id: state.tasks[0].id.clone(),
            manual: false,
        }
    );
    state.tasks[2].manual_run_requested = false;
    state.tasks[3].enabled = true;
    state.tasks[3].config.project_id = Some("farm".into());
    state.tasks[3].config.quest_id = Some(1);
    state.tasks[4].enabled = true;
    state.tasks[4].config.project_id = Some("clean".into());
    state.tasks[4].config.chapter_id = Some(9135);
    state.tasks[5].enabled = true;
    state.hud = Some(make_hud(now, 50, 144, Some(0)));
    let run = |id: &str| SchedulerDecision::RunNow {
        task_id: id.into(),
        manual: false,
    };
    assert_eq!(
        pick_next_decision(&state, now, None),
        run("main_story_push")
    );
    state.hud = Some(make_hud(now, 16, 144, Some(0)));
    assert!(
        matches!(evaluate_task_readiness(&state.tasks[2], &state, now + 390),
        TaskReadiness::WaitUntil { wake_at, .. } if wake_at == now + 1200)
    );
    assert_eq!(
        pick_next_decision(&state, now, None),
        run("zero_ap_chapter_clear")
    );
    state.tasks[4].next_run_at = Some(now + 2000);
    assert_eq!(
        pick_next_decision(&state, now, None),
        run("daily_friend_summon")
    );
    assert_eq!(
        evaluate_task_readiness(&state.tasks[2], &state, now + 1200),
        TaskReadiness::NeedsHudRefresh
    );
}

#[test]
fn p25_waiting_workflow_identity_and_defer_are_independent_of_p40_and_breakers() {
    use crate::commands::automation::{ChapterClearWorkflow, ChapterClearStage};
    use super::runtime::{bound_story_push, map_chapter_clear_pause_outcome};
    let mut state = SchedulerState::default();
    let now = 1_796_700_000;
    let mut wf: ChapterClearWorkflow = serde_json::from_value(serde_json::json!({
        "mode":"storyPush", "id":"bound", "chapterId":108, "chapterName":"终局",
        "stage":"waitingAp", "projectId":"team", "allowNaturalAp":true, "quests":[],
        "waitingAp":{"neededAp":15,"observedAp":10,"wakeAt":now+1500,"reason":"等体力"},
        "currentQuestId":null,"completedQuests":0,"skippedQuests":0,"totalQuests":0,"battleRuns":0,"message":"等体力"
    })).unwrap();
    let task = &mut state.tasks[2];
    task.active_workflow_id = Some("bound".into());
    task.config.project_id = Some("team".into());
    task.config.chapter_id = Some(108);
    task.config.story_universal_auto = true;
    task.consecutive_failures = 2;
    let view = |workflow| crate::commands::automation::cn_chapter_clear::ScheduledView {
        workflow,
        start_from_quest_id: None,
        story_universal_auto: true,
        pause_on_special_quests: true,
    };
    assert!(bound_story_push(task, &view(wf.clone())));
    task.config.start_from_quest_id = Some(10802);
    assert!(!bound_story_push(task, &view(wf.clone())));
    task.config.start_from_quest_id = None;
    task.config.story_universal_auto = false;
    assert!(!bound_story_push(task, &view(wf.clone())));
    task.config.story_universal_auto = true;
    task.config.pause_on_special_quests = Some(false);
    assert!(!bound_story_push(task, &view(wf.clone())));
    task.config.pause_on_special_quests = Some(true);
    for field in ["id", "chapterId", "projectId", "mode"] {
        let mut wrong = serde_json::to_value(&wf).unwrap();
        wrong[field] = match field {
            "mode" => "storyChapter".into(),
            "chapterId" => 107.into(),
            _ => "other".into(),
        };
        assert!(!bound_story_push(
            task,
            &view(serde_json::from_value(wrong).unwrap())
        ));
    }
    assert!(!bound_story_push(&state.tasks[4], &view(wf.clone())));
    let outcome = map_chapter_clear_pause_outcome(&wf, now);
    assert!(matches!(outcome, TaskOutcome::Deferred { wake_at, .. } if wake_at == now+1500));
    apply_task_outcome(&mut state, "main_story_push", outcome, now);
    assert_eq!(state.tasks[2].consecutive_failures, 2);
    assert_eq!(state.consecutive_global_failures, 0);
    assert_eq!(state.tasks[2].status, TaskStatus::Waiting);
    assert_ne!(state.phase, SchedulerPhase::CircuitBroken);
    wf.stage = ChapterClearStage::Paused;
    wf.message = "败北，禁止续关".into();
    assert!(matches!(
        map_chapter_clear_pause_outcome(&wf, now),
        TaskOutcome::FatalSafetyPause { .. }
    ));
}

#[test]
fn p25_on_device_b_requires_a_new_hud_even_for_run_now_or_an_aba_switch() {
    let now = 1_796_700_000;
    let mut state = SchedulerState::default();
    state.tasks[0].next_run_at = Some(now + 3600);
    let task = &mut state.tasks[2];
    task.enabled = true;
    task.config.project_id = Some("team".into());
    task.config.chapter_id = Some(108);
    task.story_next_ap = Some(15);
    state.select_device(Some("A".into()), 1);
    let a = make_hud(now, 80, 144, None);
    state.hud = Some(a.clone());
    assert_eq!(
        evaluate_task_readiness(&state.tasks[2], &state, now),
        TaskReadiness::Ready
    );
    for (serial, revision) in [("B", 2), ("A", 3)] {
        state.select_device(Some(serial.into()), revision);
        assert!(state.hud.is_none());
        state.hud = Some(a.clone()); // a late result from the old selection
        for manual in [false, true] {
            state.tasks[2].manual_run_requested = manual;
            assert_eq!(
                pick_next_decision(&state, now, None),
                SchedulerDecision::RunNow {
                    task_id: "terminal_hud_check".into(),
                    manual: false,
                }
            );
            assert!(state.story_hud(now).is_none());
        }
    }
    let mut legacy = serde_json::to_value(&a).unwrap();
    legacy.as_object_mut().unwrap().remove("serial");
    legacy.as_object_mut().unwrap().remove("selectionRevision");
    state.hud = Some(serde_json::from_value(legacy).unwrap());
    state.select_device(Some("A".into()), 1);
    assert!(state.hud.is_none());
}

#[test]
fn p25_normalizes_only_missing_special_pause_and_preserves_explicit_opt_out() {
    let mut state = SchedulerState::default();
    assert!(!state.tasks[2].config.story_universal_auto);
    assert_eq!(state.tasks[2].config.pause_on_special_quests, Some(true));
    state.tasks[2].config.pause_on_special_quests = Some(false);
    for universal in [false, true] {
        state.tasks[2].config.story_universal_auto = universal;
        let mut raw = serde_json::to_value(&state).unwrap();
        assert_eq!(raw["tasks"][2]["config"]["storyUniversalAuto"], universal);
        let mut loaded: SchedulerState = serde_json::from_value(raw.clone()).unwrap();
        loaded.normalize();
        loaded.normalize();
        assert_eq!(loaded.tasks[2].config.story_universal_auto, universal);
        assert_eq!(loaded.tasks[2].config.pause_on_special_quests, Some(false));

        raw["tasks"][2]["config"]
            .as_object_mut()
            .unwrap()
            .remove("pauseOnSpecialQuests");
        let mut migrated: SchedulerState = serde_json::from_value(raw).unwrap();
        migrated.normalize();
        assert_eq!(migrated.tasks[2].config.pause_on_special_quests, Some(true));
        assert_eq!(migrated.tasks[2].config.story_universal_auto, universal);
        assert_eq!(migrated.tasks[4].config.pause_on_special_quests, None);
    }
    let mut legacy = serde_json::to_value(state).unwrap();
    legacy["tasks"][2]["config"]
        .as_object_mut()
        .unwrap()
        .remove("storyUniversalAuto");
    let mut migrated: SchedulerState = serde_json::from_value(legacy).unwrap();
    migrated.normalize();
    assert!(!migrated.tasks[2].config.story_universal_auto);
    assert_eq!(
        migrated.tasks[2].config.pause_on_special_quests,
        Some(false)
    );
}

#[test]
fn foreground_chapter_ownership_defers_without_counting_business_failures() {
    let mut state = SchedulerState::default();
    for now in 1..=8 {
        let outcome = super::runtime::chapter_start_error(
            crate::commands::automation::cn_chapter_clear::CHAPTER_BUSY.into(),
            now,
        );
        assert!(matches!(outcome, TaskOutcome::Deferred { .. }));
        apply_task_outcome(&mut state, "main_story_push", outcome, now);
    }
    assert_eq!(state.tasks[2].consecutive_failures, 0);
    assert_eq!(state.consecutive_global_failures, 0);
    assert_eq!(state.tasks[2].status, TaskStatus::Waiting);
}

#[test]
fn set_webhook_url_validates_persists_and_clears_the_shared_policy() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("scheduler.json");
    let mut state = SchedulerState::default();
    let save = |state: &mut SchedulerState, url: &str| {
        let patch = super::PolicyPatch {
            webhook_url: Some(url.into()),
            ..Default::default()
        };
        super::save_policy(state, patch, |next| {
            crate::storage::write_json_atomic(&path, next, "自动调度状态")
        })
    };
    save(&mut state, "  https://example.org/hook  ").unwrap();
    let expected = Some("https://example.org/hook".to_owned());
    assert_eq!(state.policy.webhook_url, expected);
    assert_eq!(
        super::read_scheduler_state(&path)
            .unwrap()
            .policy
            .webhook_url,
        expected
    );
    let saved = std::fs::read(&path).unwrap();
    assert!(save(&mut state, "javascript:bad").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    assert_eq!(state.policy.webhook_url, expected);
    let patch = super::PolicyPatch {
        webhook_url: Some("http://localhost".into()),
        ..Default::default()
    };
    assert!(super::save_policy(&mut state, patch, |_| Err("写入失败".into())).is_err());
    assert_eq!(state.policy.webhook_url, expected);
    save(&mut state, "  ").unwrap();
    assert_eq!(state.policy.webhook_url, None);
    assert_eq!(
        super::read_scheduler_state(&path)
            .unwrap()
            .policy
            .webhook_url,
        None
    );
}

#[test]
fn webhook_settings_commands_return_sendable_futures() {
    use std::future::Future;
    fn check<Args, Output, F: Future<Output = Result<Output, String>> + Send>(
        _command: impl Fn(Args) -> F,
    ) {
    }
    check(super::get_webhook_url);
    check(|(app, url)| super::set_webhook_url(app, url));
    check(|(app, patch)| super::update_cn_scheduler_policy(app, patch));
}

#[test]
fn manual_chapter_stop_preserves_progress_without_breaker_retry_or_alert() {
    for kind in [
        ScheduledTaskKind::StoryPush,
        ScheduledTaskKind::ZeroApChapterClear,
    ] {
        let mut state = SchedulerState::default();
        let task = state.tasks.iter_mut().find(|t| t.kind == kind).unwrap();
        task.status = TaskStatus::Running;
        task.manual_run_requested = true;
        task.active_workflow_id = Some("resume-me".into());
        let id = task.id.clone();
        state.phase = SchedulerPhase::Running;
        state.active_task_id = Some(id.clone());
        state.policy.webhook_url = Some("https://example.org/hook".into());
        apply_task_outcome(&mut state, &id, TaskOutcome::ManualChapterStop, 100);
        assert!(super::runtime::exit_alert(&state, false).is_none());
        assert_eq!(state.phase, SchedulerPhase::Stopped);
        assert_eq!(state.consecutive_global_failures, 0);
        assert!(state.active_task_id.is_none());
        let task = state.tasks.iter().find(|t| t.id == id).unwrap();
        assert_eq!(task.active_workflow_id.as_deref(), Some("resume-me"));
        assert_eq!(task.status, TaskStatus::Idle);
        assert_eq!(task.consecutive_failures, 0);
        assert!(!task.manual_run_requested);
        assert!(task.next_run_at.is_none());
    }
}

#[test]
fn scheduler_pause_uses_safe_summaries_and_skips_cancelled_sessions() {
    let mut state = SchedulerState::default();
    state.policy.webhook_url = Some("https://example.org/hook".into());
    state.message = "识别失败：['adb', '-s', 'USB_XY7'] /Volumes/My Disk/log".into();
    for phase in [SchedulerPhase::CircuitBroken, SchedulerPhase::Paused] {
        state.phase = phase;
        let (_, text) = super::runtime::exit_alert(&state, false).unwrap();
        assert!(text.contains("自动调度已暂停"));
        assert!(!text.contains("USB_XY7") && !text.contains("Volumes"));
        assert!(super::runtime::exit_alert(&state, true).is_none());
    }
}

#[test]
fn raid_depletion_pauses_only_the_bound_p20_and_ocr_failures_remain_retryable() {
    use super::runtime::activity_stop;
    use crate::commands::automation::cn_activity::RAID_DEPLETED;
    let mut state = SchedulerState {
        tasks: vec![pod_task(Some(0))],
        ..Default::default()
    };
    let outcome = activity_stop(700, RAID_DEPLETED.into());
    apply_task_outcome(&mut state, "storm_pod_clear", outcome.clone(), 100);
    assert!(!state.tasks[0].enabled);
    assert!(state.tasks[0].last_message.contains("决断战"));
    assert_eq!(state.consecutive_global_failures, 0);
    state.tasks[0] = pod_task(Some(0));
    state.tasks[0].config.quest_id = Some(701);
    apply_task_outcome(&mut state, "storm_pod_clear", outcome, 101);
    assert!(state.tasks[0].enabled);
    let unreadable = activity_stop(701, "无法核实柱子战列表".into());
    assert!(matches!(unreadable, TaskOutcome::Failed { .. }));
    apply_task_outcome(&mut state, "storm_pod_clear", unreadable, 102);
    assert!(state.tasks[0].enabled);
    assert_eq!(state.consecutive_global_failures, 1);
}

#[test]
fn dock_token_survives_repeated_loads_but_changes_on_the_next_interruption() {
    for phase in [SchedulerPhase::Running, SchedulerPhase::Sleeping] {
        let mut state: SchedulerState = serde_json::from_value(serde_json::json!({
            "phase": phase
        }))
        .unwrap();
        assert_eq!(state.state_revision, 0);
        assert!(mark_interrupted_on_load(&mut state));
        let first = state.dock_summary().unwrap();
        assert_eq!(state.state_revision, 1);
        assert_eq!(
            serde_json::to_value(&first).unwrap()["dockToken"],
            first.dock_token
        );
        for _ in 0..3 {
            state = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
            assert!(!mark_interrupted_on_load(&mut state));
            assert_eq!(state.dock_summary().unwrap(), first);
        }
        state.set_phase(SchedulerPhase::Stopped);
        assert!(state.dock_summary().is_none());
        state.set_phase(SchedulerPhase::Running);
        assert!(mark_interrupted_on_load(&mut state));
        let next = state.dock_summary().unwrap();
        assert_eq!(next.message, first.message);
        assert_ne!(next.dock_token, first.dock_token);
        assert_eq!(state.state_revision, 4);
    }
}

#[test]
fn repeated_safety_breaks_have_distinct_tokens_even_for_the_same_reason() {
    let mut state = SchedulerState::default();
    let mut trip = || {
        state.set_phase(SchedulerPhase::Running);
        apply_task_outcome(
            &mut state,
            "natural_ap_farm",
            TaskOutcome::FatalSafetyPause {
                reason: "需要核对".into(),
            },
            100,
        );
        assert_eq!(state.phase, SchedulerPhase::CircuitBroken);
        assert!(!mark_interrupted_on_load(&mut state));
        state.dock_summary().unwrap()
    };
    let first = trip();
    let second = trip();
    assert_eq!(first.message, second.message);
    assert_ne!(first.dock_token, second.dock_token);
}

#[test]
fn inventory_full_defers_scheduled_farming_and_pauses_without_charging_failures() {
    let mut state = SchedulerState {
        tasks: vec![pod_task(Some(0))],
        ..Default::default()
    };
    state.policy.webhook_url = Some("https://example.org/test".into());
    let reason = format!("{}。请手动核对", crate::runner::inventory_full::PAUSED);
    let result = super::runtime::activity_stop(700, reason);
    assert!(matches!(result, TaskOutcome::InventoryFull { .. }));
    apply_task_outcome(&mut state, "storm_pod_clear", result, 100);
    assert_eq!(state.phase, SchedulerPhase::Paused);
    assert_eq!(state.tasks[0].next_run_at, Some(3700));
    assert_eq!(state.consecutive_global_failures, 0);
    assert!(state.tasks[0].enabled);
    assert!(state.hud.is_none());
    let (_, message) = super::runtime::exit_alert(&state, false).unwrap();
    assert!(message.contains("仓库已满") && message.contains("未自动强化"));
    assert!(super::runtime::exit_alert(&state, true).is_none());
}

#[test]
fn manual_stop_followed_by_two_wrong_pages_keeps_the_schedule_running() {
    // 2026-12-23: these three stops tripped the breaker for the whole day.
    let mut state = SchedulerState::default();
    state.phase = SchedulerPhase::Running;
    let mut settle = |kind, reason: &str| {
        let id = state.tasks.iter().find(|t| t.kind == kind).unwrap().id.clone();
        apply_task_outcome(&mut state, &id, super::runtime::activity_stop(1, reason.into()), 1000);
        (state.phase, state.consecutive_global_failures)
    };
    use ScheduledTaskKind::*;
    let running = SchedulerPhase::Running;
    assert_eq!(settle(StormPodClear, super::runtime::BATTLE_STOPPED), (running, 0));
    assert_eq!(settle(DailyFriendSummon, "未能进入国服灵基召唤"), (running, 1));
    assert_eq!(settle(StormPodClear, "当前已在助战页"), (running, 2));
    // Three real failures in a row still protect the account.
    assert_eq!(
        settle(DailyFriendSummon, "未能进入国服灵基召唤"),
        (SchedulerPhase::CircuitBroken, 3)
    );
}

#[test]
fn manual_battle_stop_leaves_the_device_alone_for_five_minutes() {
    use ScheduledTaskKind::*;
    let mut state = SchedulerState::default();
    state.phase = SchedulerPhase::Running;
    for task in &mut state.tasks {
        task.enabled = matches!(task.kind, StormPodClear | NaturalApFarm | DailyFriendSummon);
        task.config.project_id = Some("team".into());
        task.config.quest_id = Some(1);
    }
    let id = |state: &SchedulerState, kind| {
        state.tasks.iter().find(|t| t.kind == kind).unwrap().id.clone()
    };
    let stopped = id(&state, StormPodClear);
    apply_task_outcome(&mut state, &stopped, TaskOutcome::ManualBattleStop, 1000);
    // Neither the other farm, its forced patrol nor the summon may tap yet.
    for now in [1000, 1299] {
        assert!(matches!(
            pick_next_decision(&state, now, None),
            SchedulerDecision::SleepUntil { wake_at: 1300, .. }
        ));
    }
    // Then the balance is read again. A failed patrol keeps its own backoff
    // instead of burning through the breaker in seconds.
    let patrol = id(&state, TerminalHudCheck);
    assert_eq!(
        pick_next_decision(&state, 1300, None),
        SchedulerDecision::RunNow { task_id: patrol.clone(), manual: false }
    );
    let failed = TaskOutcome::Failed { reason: "当前不在终端".into() };
    apply_task_outcome(&mut state, &patrol, failed, 1300);
    assert!(matches!(
        pick_next_decision(&state, 1301, None),
        SchedulerDecision::SleepUntil { wake_at: 1600, .. }
    ));
}

#[test]
fn a_failed_farm_discards_the_balance_it_may_have_spent() {
    for (kind, kept) in [
        (ScheduledTaskKind::StormPodClear, false),
        (ScheduledTaskKind::NaturalApFarm, false),
        (ScheduledTaskKind::DailyFriendSummon, true),
    ] {
        let mut state = SchedulerState::default();
        state.phase = SchedulerPhase::Running;
        state.hud = serde_json::from_value(serde_json::json!({
            "onTerminal": true, "serial": "A", "selectionRevision": 1, "capturedAt": 900,
            "apCurrent": 80, "apMax": 149, "stormPods": 3, "evidence": "terminal"
        }))
        .unwrap();
        let id = state.tasks.iter().find(|t| t.kind == kind).unwrap().id.clone();
        let failed = TaskOutcome::Failed { reason: "识别失败".into() };
        apply_task_outcome(&mut state, &id, failed, 1000);
        assert_eq!(state.hud.is_some(), kept, "{kind:?}");
    }
}

#[test]
fn manual_story_run_gets_one_patrol_attempt_per_request() {
    use ScheduledTaskKind::*;
    let mut state = SchedulerState::default();
    state.phase = SchedulerPhase::Running;
    for task in &mut state.tasks {
        task.enabled = false;
        task.manual_run_requested = task.kind == StoryPush;
    }
    let patrol = state.tasks.iter().find(|t| t.kind == TerminalHudCheck).unwrap().id.clone();
    assert_eq!(
        pick_next_decision(&state, 1000, None),
        SchedulerDecision::RunNow { task_id: patrol.clone(), manual: false }
    );
    let failed = TaskOutcome::Failed { reason: "当前不在终端".into() };
    apply_task_outcome(&mut state, &patrol, failed, 1000);
    assert!(!matches!(pick_next_decision(&state, 1001, None), SchedulerDecision::RunNow { .. }));
    assert_eq!((state.phase, state.consecutive_global_failures), (SchedulerPhase::Running, 1));
    let story = state.tasks.iter().find(|t| t.kind == StoryPush).unwrap();
    assert!(story.last_message.contains("已取消本次立即执行"));
}
