use super::*;
use crate::scheduler::read_scheduler_state;
use crate::storage::write_json_atomic;
use std::cell::Cell;

fn selected() -> (Option<String>, u64) {
    (Some("A".into()), 1)
}

fn hud(ap: u32, pods: u32) -> TerminalHudSnapshot {
    serde_json::from_value(serde_json::json!({
        "onTerminal": true, "serial": "A", "selectionRevision": 1,
        "capturedAt": 100, "apCurrent": ap, "apMax": 149,
        "stormPods": pods, "evidence": "terminal"
    }))
    .unwrap()
}

fn running(
    store: &SchedulerStore,
    kind: ScheduledTaskKind,
) -> (ScheduledTaskEntry, Arc<AtomicBool>) {
    let mut ctrl = store.0.lock_or_recover();
    ctrl.state.set_phase(SchedulerPhase::Running);
    ctrl.state.select_device(Some("A".into()), 1);
    let entry = ctrl
        .state
        .tasks
        .iter_mut()
        .find(|t| t.kind == kind)
        .unwrap();
    entry.enabled = true;
    entry.status = TaskStatus::Running;
    let task = entry.clone();
    ctrl.state.active_task_id = Some(task.id.clone());
    (task, ctrl.cancel.clone())
}

fn success() -> TaskOutcome {
    TaskOutcome::Succeeded {
        message: "已完成".into(),
        next_run_at: None,
    }
}

fn chapter(mode: ChapterClearMode, stage: ChapterClearStage) -> ChapterClearWorkflow {
    let completed = u32::from(stage == ChapterClearStage::Completed);
    serde_json::from_value(serde_json::json!({
        "id": "wf", "mode": mode, "chapterId": 404, "chapterName": "奏章",
        "projectId": "team", "stage": stage,
        "quests": [{"questId": 1, "spot": "甲", "title": "甲",
            "status": if completed == 1 { "completed" } else { "paused" },
            "completedRuns": completed, "message": ""}],
        "pausedByActivityEnd": stage == ChapterClearStage::Paused,
        "completedQuests": completed, "skippedQuests": 0, "totalQuests": 1,
        "battleRuns": completed, "message": "完成"
    }))
    .unwrap()
}

#[test]
fn only_ledger_skips_finish_p40_without_returning_from_a_menu() {
    let mut wf = serde_json::to_value(chapter(
        ChapterClearMode::FreeQueue,
        ChapterClearStage::Completed,
    ))
    .unwrap();
    wf["quests"] = serde_json::json!([
        {"questId": 1, "spot": "甲", "title": "甲", "status": "skipped",
         "skipReason": "claimedLedger", "completedRuns": 0, "message": ""},
        {"questId": 2, "spot": "乙", "title": "乙", "status": "skipped",
         "skipReason": "claimedLedger", "completedRuns": 0, "message": ""}
    ]);
    wf["totalQuests"] = 2.into();
    wf["battleRuns"] = 0.into();
    wf["completedQuests"] = 0.into();
    wf["skippedQuests"] = 2.into();
    for (reason, needs_return) in [
        ("claimedLedger", false),
        ("alreadyClaimed", true),
        ("locked", true),
    ] {
        wf["quests"][1]["skipReason"] = reason.into();
        let workflow = serde_json::from_value(wf.clone()).unwrap();
        let settlement = TaskSettlement::chapter(&workflow, success());
        assert!(matches!(settlement.outcome, TaskOutcome::Succeeded { .. }));
        assert_eq!(settlement.return_to_terminal, needs_return, "{reason}");
    }
}

async fn stop_during_return(kind: ScheduledTaskKind, recovering: bool, waiting: bool) {
    use ScheduledTaskKind::*;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scheduler.json");
    let store = SchedulerStore::default();
    let (task, cancel) = running(&store, kind);
    // RecoverEntry discarded the stale HUD before dispatch.
    let initial = (!recovering).then(|| hud(120, 3));
    store.0.lock_or_recover().state.hud = initial.clone();
    let result = match kind {
        StormPodClear if recovering => TaskSettlement::new(kind, success(), None),
        StormPodClear => {
            let (outcome, updated) = finish_pod_runs(
                &task,
                initial.as_ref().unwrap(),
                120,
                BattleResult {
                    completed: 2,
                    ap_cost: 40,
                    pods_per_run: 1,
                },
                100,
            );
            TaskSettlement::new(kind, outcome, Some(updated))
        }
        NaturalApFarm => TaskSettlement::new(kind, success(), Some(hud(80, 3))),
        StoryPush | ZeroApChapterClear => {
            let (mode, pause) = if kind == StoryPush {
                (ChapterClearMode::StoryPush, ChapterClearStage::WaitingAp)
            } else {
                (ChapterClearMode::FreeQueue, ChapterClearStage::Paused)
            };
            if waiting {
                TaskSettlement::chapter(
                    &chapter(mode, pause),
                    TaskOutcome::Deferred {
                        wake_at: 500,
                        reason: "等待".into(),
                    },
                )
            } else {
                TaskSettlement::chapter(&chapter(mode, ChapterClearStage::Completed), success())
            }
        }
        _ => unreachable!(),
    };
    let saved = |state: &SchedulerState| write_json_atomic(&path, state, "调度测试");
    let verify = |phase| {
        let state = read_scheduler_state(&path).unwrap();
        let entry = state.tasks.iter().find(|t| t.id == task.id).unwrap();
        assert_eq!(state.phase, phase);
        assert!(state.active_task_id.is_none());
        assert!(entry.last_run_at.is_some());
        assert_eq!(entry.total_runs, if waiting { 0 } else { 1 });
        if waiting {
            assert_eq!(entry.status, TaskStatus::Waiting);
            assert_eq!(entry.next_run_at, Some(500));
        }
        let balance = state
            .hud
            .map(|h| (h.ap_current.unwrap(), h.storm_pods.unwrap()));
        assert_eq!(
            balance,
            match kind {
                StormPodClear if recovering => None,
                StormPodClear => Some((40, 1)),
                NaturalApFarm => Some((80, 3)),
                StoryPush => None,
                ZeroApChapterClear => Some((120, 3)),
                _ => unreachable!(),
            }
        );
        assert!(!state.logs.iter().any(|log| log.level == "warn"));
    };
    let run = TaskRun {
        store: &store,
        generation: 0,
        cancel: &cancel,
        task: &task,
    };
    let should_exit = run
        .settle(result, selected, saved, || async {
            verify(SchedulerPhase::Running);
            let mut ctrl = store.0.try_lock().expect("navigation holds the stop lock");
            ctrl.cancel.store(true, Ordering::Release);
            ctrl.generation += 1;
            ctrl.state.set_phase(SchedulerPhase::Stopped);
            ctrl.state.message = "已手动停止自动调度".into();
            saved(&ctrl.state)?;
            Err("操作已停止".into())
        })
        .await;
    assert!(should_exit);
    verify(SchedulerPhase::Stopped);
    assert_eq!(
        store.0.lock_or_recover().state.message,
        "已手动停止自动调度"
    );
}

#[tokio::test]
async fn p20_new_and_recovery_are_saved_before_stop_during_return() {
    for recovering in [false, true] {
        stop_during_return(ScheduledTaskKind::StormPodClear, recovering, false).await;
    }
}

#[tokio::test]
async fn p30_ap_is_saved_before_stop_during_return() {
    stop_during_return(ScheduledTaskKind::NaturalApFarm, false, false).await;
}

#[tokio::test]
async fn p25_and_p40_completion_and_wait_are_saved_before_stop_during_return() {
    for kind in [
        ScheduledTaskKind::StoryPush,
        ScheduledTaskKind::ZeroApChapterClear,
    ] {
        for waiting in [false, true] {
            stop_during_return(kind, false, waiting).await;
        }
    }
}

#[tokio::test]
async fn terminal_return_error_warns_only_while_scheduler_is_active() {
    for (cancelled, replaced) in [(false, false), (true, false), (false, true)] {
        let store = SchedulerStore::default();
        let (task, cancel) = running(&store, ScheduledTaskKind::StormPodClear);
        let run = TaskRun {
            store: &store,
            generation: 0,
            cancel: &cancel,
            task: &task,
        };
        let writes = Cell::new(0);
        let result = TaskSettlement::new(task.kind, success(), Some(hud(80, 2)));
        run.settle(
            result,
            selected,
            |_| {
                writes.set(writes.get() + 1);
                Ok(())
            },
            || async {
                if replaced {
                    let mut ctrl = store.0.lock_or_recover();
                    ctrl.generation += 1;
                    ctrl.state.message = "新调度".into();
                }
                cancel.store(cancelled, Ordering::Release);
                Err("未核实返回按钮".into())
            },
        )
        .await;
        let ctrl = store.0.lock_or_recover();
        let warnings: Vec<_> = ctrl
            .state
            .logs
            .iter()
            .filter(|l| l.level == "warn")
            .collect();
        if cancelled || replaced {
            assert!(warnings.is_empty());
            assert_eq!(writes.get(), 1);
            if replaced {
                assert_eq!(ctrl.state.message, "新调度");
            }
        } else {
            assert_eq!(writes.get(), 2);
            assert_eq!(warnings.len(), 1);
            assert_eq!(warnings[0].task_id.as_ref(), Some(&task.id));
            assert_eq!(
                warnings[0].message,
                "下一次巡检前请核对终端画面。未核实返回按钮"
            );
            assert_eq!(ctrl.state.hud, Some(hud(80, 2)));
            assert_eq!(ctrl.state.consecutive_global_failures, 0);
        }
    }
}

#[tokio::test]
async fn failed_save_or_manual_stop_never_starts_navigation() {
    for manual in [false, true] {
        let store = SchedulerStore::default();
        let (task, cancel) = running(&store, ScheduledTaskKind::StoryPush);
        let run = TaskRun {
            store: &store,
            generation: 0,
            cancel: &cancel,
            task: &task,
        };
        let outcome = if manual {
            TaskOutcome::ManualChapterStop
        } else {
            success()
        };
        let result = TaskSettlement::chapter(
            &chapter(ChapterClearMode::StoryPush, ChapterClearStage::Completed),
            outcome,
        );
        let exit = run
            .settle(
                result,
                selected,
                |_| {
                    if manual {
                        Ok(())
                    } else {
                        Err("write failed".into())
                    }
                },
                || async { panic!("unexpected navigation") },
            )
            .await;
        assert_eq!(exit, manual);
    }
}

#[tokio::test]
async fn failed_task_returns_to_terminal_unless_an_entry_is_pending() {
    use ScheduledTaskKind::*;
    for kind in [
        TerminalHudCheck,
        StormPodClear,
        NaturalApFarm,
        DailyFriendSummon,
    ] {
        for (pending, navigates) in [
            (Ok(None), true),
            (Ok(Some(1)), false),
            (Err("回执读取失败".to_owned()), false),
        ] {
            let store = SchedulerStore::default();
            let (task, cancel) = running(&store, kind);
            let run = TaskRun {
                store: &store,
                generation: 0,
                cancel: &cancel,
                task: &task,
            };
            let failed = TaskOutcome::Failed {
                reason: "未能进入目标页面".into(),
            };
            let result =
                TaskSettlement::new(kind, failed, None).keep_page_for_pending_entry(&pending);
            let visited = Cell::new(false);
            let exit = run
                .settle(result, selected, |_| Ok(()), || async {
                    visited.set(true);
                    Ok(())
                })
                .await;
            assert!(!exit);
            assert_eq!(visited.get(), navigates, "{kind:?} {pending:?}");
        }
    }
}

#[tokio::test]
async fn manual_battle_stop_neither_navigates_nor_counts() {
    let store = SchedulerStore::default();
    let (task, cancel) = running(&store, ScheduledTaskKind::StormPodClear);
    store.0.lock_or_recover().state.hud = Some(hud(120, 3));
    let run = TaskRun {
        store: &store,
        generation: 0,
        cancel: &cancel,
        task: &task,
    };
    let outcome = activity_stop(1, BATTLE_STOPPED.into());
    let result = TaskSettlement::new(task.kind, outcome, None);
    let exit = run
        .settle(result, selected, |_| Ok(()), || async {
            panic!("the player has the device")
        })
        .await;
    assert!(!exit);
    let ctrl = store.0.lock_or_recover();
    let entry = ctrl.state.tasks.iter().find(|t| t.id == task.id).unwrap();
    assert_eq!(entry.consecutive_failures, 0);
    assert_eq!(ctrl.state.consecutive_global_failures, 0);
    assert_eq!(entry.status, TaskStatus::Waiting);
    assert!(entry.enabled && entry.next_run_at.is_some());
    // Finished battles before the stop make the old balance unusable.
    assert!(ctrl.state.hud.is_none());
}
