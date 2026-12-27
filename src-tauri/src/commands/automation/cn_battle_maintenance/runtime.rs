//! Device adapters and continuation lifecycle for the persisted maintenance task.
use super::super::battle::MaintenanceCompletionOutcome;
use super::super::{
    cn_activity, cn_bond_workflow, cn_chapter, cn_daily, cn_enhancement_entry, cn_storm_pod_shop,
};
use super::purchase::{transact, ShopGame};
use super::{
    adb, emit_automation_status, locked, read, save, screen, selected_serial,
    start_battle_with_completion, Arc, BattleCompletion, BattleRunHandle, BattleStart, BondRoute,
    DeviceOperationCoordinator, MaintenancePhase, MaintenanceTask, Mutex, Ordering, Path,
    PurchaseQuote, RunnerHandle, RunnerState, ShopQuote, SubmitFailure,
};
use crate::sync_util::MutexExt;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

struct NativeShop<'a> {
    app: &'a crate::ProfileApp,
    cv: &'a mut screen::SidecarClient,
    frame: &'a Path,
    device: &'a adb::Adb,
    cancel: &'a crate::device_operation::OperationCancellation,
}
impl ShopGame for NativeShop<'_> {
    fn read(&mut self) -> Result<ShopQuote, String> {
        cn_storm_pod_shop::read_quote_with(self.app, self.cv, self.frame, self.device, self.cancel)
    }
    fn prepare(&mut self, n: u32) -> Result<PurchaseQuote, String> {
        cn_storm_pod_shop::prepare_purchase_with(
            self.app,
            self.cv,
            self.frame,
            self.device,
            self.cancel,
            n,
        )
    }
    fn confirm(&mut self, q: &PurchaseQuote) -> Result<(), SubmitFailure> {
        cn_storm_pod_shop::confirm_once_with(
            self.app,
            self.cv,
            self.frame,
            self.device,
            self.cancel,
            q,
        )
    }
    fn verified(&mut self, q: &PurchaseQuote) -> Result<bool, String> {
        cn_storm_pod_shop::verify_purchase_with(
            self.app,
            self.cv,
            self.frame,
            self.device,
            self.cancel,
            q,
        )
    }
    fn exit(&mut self) -> Result<(), String> {
        cn_storm_pod_shop::exit_to_terminal_with(self.cv, self.frame, self.device, self.cancel)
    }
    fn check(&self) -> Result<(), String> {
        self.cancel.check()
    }
}

pub(super) struct MaintenanceActivityGuard(pub(super) Arc<BattleRunHandle>);
impl Drop for MaintenanceActivityGuard {
    fn drop(&mut self) {
        self.0.maintenance_active.store(false, Ordering::Release);
    }
}
pub(super) fn claim_activity(
    run: &Arc<BattleRunHandle>,
) -> Result<MaintenanceActivityGuard, String> {
    run.maintenance_active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "当前补给或轮换尚在执行，请等待结束".to_string())?;
    Ok(MaintenanceActivityGuard(run.clone()))
}
pub(super) fn resumable_phase(task: &MaintenanceTask, current_run_id: &str) -> bool {
    if task.pending_auto_dreamfire_workflow_id.is_some() || task.pending_digest_batch.is_some() {
        return false;
    }
    matches!(
        task.summary.phase,
        MaintenancePhase::RestockPending
            | MaintenancePhase::Submitted
            | MaintenancePhase::Returning
            | MaintenancePhase::Paused
    ) || (task.summary.phase == MaintenancePhase::Running && task.run_id != current_run_id)
}
pub(super) fn retry_on_current_party(task: &MaintenanceTask) -> bool {
    !task.restock_requested
        && task.purchase.is_none()
        && matches!(
            task.summary.phase,
            MaintenancePhase::Paused | MaintenancePhase::Running
        )
}
pub(super) fn requires_shop(task: &MaintenanceTask) -> bool {
    task.purchase.is_some() || (task.restock_requested && task.per_run_pods > 0)
}

pub(super) fn resume_status_message(task: &MaintenanceTask) -> &'static str {
    if task.summary.phase == MaintenancePhase::Returning {
        "正在返回终端并核对已绑定关卡"
    } else if requires_shop(task) {
        "正在核对风暴罐补给"
    } else {
        "正在返回已绑定关卡继续剩余场数"
    }
}

pub(super) fn retry_available(app: &crate::ProfileApp, task: &MaintenanceTask) -> bool {
    let run = app
        .state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .current
        .clone();
    let id = run.team_verification.lock_or_recover().run_id().to_owned();
    !run.maintenance_active.load(Ordering::Acquire)
        && resumable_phase(task, &id)
        && app
            .state::<DeviceOperationCoordinator>()
            .require_idle()
            .is_ok()
}

pub(super) fn current_run(app: &crate::ProfileApp, run: &Arc<BattleRunHandle>) -> bool {
    Arc::ptr_eq(
        &app.state::<Mutex<RunnerHandle>>().lock_or_recover().current,
        run,
    )
}
pub(super) fn check_run(app: &crate::ProfileApp, run: &Arc<BattleRunHandle>) -> Result<(), String> {
    if !current_run(app, run)
        || !run.maintenance_active.load(Ordering::Acquire)
        || run.cancel.load(Ordering::Acquire)
        || run.stop_after_current.load(Ordering::Relaxed)
    {
        Err("刷本任务已停止，未继续补购".into())
    } else {
        Ok(())
    }
}
struct CancelWatcher {
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for CancelWatcher {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
fn watch(
    app: crate::ProfileApp,
    run: Arc<BattleRunHandle>,
    cancel: crate::device_operation::OperationCancellation,
) -> CancelWatcher {
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    let thread = std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            if check_run(&app, &run).is_err() {
                cancel.cancel();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    CancelWatcher {
        done,
        thread: Some(thread),
    }
}

fn watch_route(
    app: crate::ProfileApp,
    run: Arc<BattleRunHandle>,
) -> (Arc<AtomicBool>, CancelWatcher) {
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    let done = Arc::new(AtomicBool::new(false));
    let finished = done.clone();
    let thread = std::thread::spawn(move || {
        while !finished.load(Ordering::Acquire) {
            if check_run(&app, &run).is_err() {
                signal.store(true, Ordering::Release);
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    });
    (
        cancel,
        CancelWatcher {
            done,
            thread: Some(thread),
        },
    )
}

pub(super) fn prepare_return(
    state: &mut MaintenanceTask,
    projects: impl FnOnce() -> Result<Vec<super::Project>, String>,
    protected_slots: impl FnOnce(&super::Project) -> Result<super::BTreeSet<String>, String>,
    mut shop: impl FnMut(&mut MaintenanceTask) -> Result<(), String>,
    persist: impl FnOnce(&MaintenanceTask) -> Result<(), String>,
) -> Result<(), String> {
    // A sent exchange must be reconciled first. transact never buys again
    // while verifying a receipt. A later pause must not reopen that order.
    let verifying = state.purchase.is_some() || state.summary.phase == MaintenancePhase::Submitted;
    let exiting_shop = state.summary.phase == MaintenancePhase::Returning && requires_shop(state);
    if verifying || exiting_shop {
        shop(state)?;
        if state.pending_successors.is_empty() {
            return Ok(());
        }
        state.restock_requested = false;
    }
    if !state.pending_successors.is_empty() && state.rotation_record.is_none() {
        state.refresh_successor_list(&projects()?)?;
        if let Err(error) = state.recheck_successors(protected_slots) {
            persist(state)?;
            return Err(error);
        }
    }
    if requires_shop(state) {
        return shop(state);
    }
    state.summary.phase = MaintenancePhase::Returning;
    persist(state)
}

pub(super) fn prepare_arrived_resume(
    state: &mut MaintenanceTask,
    projects: impl FnOnce() -> Result<Vec<super::Project>, String>,
    protected_slots: impl FnOnce(&super::Project) -> Result<super::BTreeSet<String>, String>,
    persist: impl FnOnce(&MaintenanceTask) -> Result<(), String>,
) -> Result<(), String> {
    if state.summary.remaining_runs == Some(0) {
        return Err("原定场数已完成".into());
    }
    if state.purchase.is_some() || state.summary.phase == MaintenancePhase::Submitted {
        return Err("存在未核销的补购记录，请重新核对并继续".into());
    }
    if state.pending_successors.is_empty()
        || state.rotation_record.is_some()
        || state.summary.needs_verification
    {
        return Ok(());
    }
    let prior_phase = state.summary.phase;
    state.refresh_successor_list(&projects()?)?;
    let validation = state.recheck_successors(protected_slots);
    if validation.is_err() && prior_phase == MaintenancePhase::Returning {
        // Keep Returning so a subsequent retry after fixing settings still
        // reuses the arrived support-page token instead of re-entering.
        state.summary.phase = MaintenancePhase::Returning;
    }
    persist(state)?;
    validation
}

fn recheck_arrived_successors(
    app: &crate::ProfileApp,
    run: &Arc<BattleRunHandle>,
) -> Result<(), String> {
    check_run(app, run)?;
    locked(app, |state| {
        if state.serial != selected_serial(app)? {
            return Err("设备与原刷本任务不一致".into());
        }
        if state.route.is_none() {
            return Err("原任务没有关卡返回记录".into());
        }
        prepare_arrived_resume(
            state,
            || super::read_projects(app),
            |project| super::rotation::protected_slots(app, project),
            |task| save(app, task),
        )
    })
}

fn native_transaction(app: &crate::ProfileApp, run: &Arc<BattleRunHandle>) -> Result<(), String> {
    check_run(app, run)?;
    locked(app, |state| {
        if state.serial != selected_serial(app)? {
            return Err("设备与原刷本任务不一致".into());
        }
        if state.route.is_none() {
            return Err(
                "原任务没有绑定关卡，已暂停补购；请从国服关卡资料定位并绑定关卡后开始新任务".into(),
            );
        }
        if state.summary.remaining_runs == Some(0) {
            return Err("原定场数已完成".into());
        }
        prepare_return(
            state,
            || super::read_projects(app),
            |project| super::rotation::protected_slots(app, project),
            |task| native_shop(app, run, task),
            |task| save(app, task),
        )
    })
}

fn native_shop(
    app: &crate::ProfileApp,
    run: &Arc<BattleRunHandle>,
    state: &mut MaintenanceTask,
) -> Result<(), String> {
    let app_copy = app.clone();
    let run = run.clone();
    let mut task = state.clone();
    let result = tauri::async_runtime::block_on(cn_enhancement_entry::with_cn_menu(
        app.clone(),
        move |cv, frame, device, cancel| {
            let _watch = watch(app_copy.clone(), run, cancel.clone());
            let mut game = NativeShop {
                app: &app_copy,
                cv,
                frame,
                device,
                cancel,
            };
            transact(&mut task, &mut game, &mut |s| save(&app_copy, s))?;
            Ok(task)
        },
    ));
    *state = result?;
    Ok(())
}

fn mark_failure(app: &crate::ProfileApp, run: &Arc<BattleRunHandle>, error: String) {
    let _ = locked(app, |state| {
        if state.run_id != run.team_verification.lock_or_recover().run_id()
            || matches!(
                state.summary.phase,
                MaintenancePhase::Cancelled | MaintenancePhase::Finished
            )
        {
            return Ok(());
        }
        // Never clear a submitted receipt or selecting record after an error.
        if state.purchase.is_none() && state.summary.phase != MaintenancePhase::Returning {
            state.summary.phase = MaintenancePhase::Paused;
        }
        state.summary.message = error.clone();
        save(app, state)
    });
    if current_run(app, run) {
        *run.state.lock_or_recover() = RunnerState::Error {
            message: error.clone(),
        };
        emit_automation_status(app, &run.state, "BattleMaintenance", &error);
    }
}

pub(super) fn reuse_arrival(previous: &BondRoute, next: &BondRoute) -> bool {
    previous.quest_id == next.quest_id
        && !next.awaiting_entry
        && !next.token.is_empty()
        && previous.token != next.token
}

pub(super) fn can_reuse_arrival(state: &MaintenanceTask, next: &BondRoute) -> bool {
    // The dialog may belong to another quest by now. Entering again is free.
    !next.refill_dialog
        && state.purchase.is_none()
        && state.summary.phase != MaintenancePhase::Submitted
        && state
            .route
            .as_ref()
            .is_some_and(|prior| reuse_arrival(prior, next))
}

pub(super) fn should_reenter_route_on_paused_retry(
    screen: screen::Screen,
    terminal_menu_visible: bool,
    has_route: bool,
) -> bool {
    has_route
        && terminal_menu_visible
        && matches!(
            screen,
            screen::Screen::Unknown | screen::Screen::InterludeList | screen::Screen::InterludeMap
        )
}

pub(super) fn resume_paused_or_return(
    app: crate::ProfileApp,
    run: Arc<BattleRunHandle>,
    config: crate::runner::RunConfig,
) {
    if let Err(error) = check_run(&app, &run) {
        mark_failure(&app, &run, error);
        return;
    }
    *run.state.lock_or_recover() = RunnerState::Starting;
    emit_automation_status(
        &app,
        &run.state,
        "BattleMaintenance",
        "正在核对当前游戏画面",
    );
    let app_probe = app.clone();
    let run_probe = run.clone();
    let should_return = match tauri::async_runtime::block_on(cn_enhancement_entry::with_cn_menu(
        app.clone(),
        move |cv, frame, _device, cancel| {
            let _watch = watch(app_probe, run_probe, cancel.clone());
            cancel.check()?;
            let detected = cv.detect(Some(frame)).unwrap_or(screen::Screen::Unknown);
            let terminal_menu = cv
                .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")
                .is_ok_and(|m| m.found);
            Ok(should_reenter_route_on_paused_retry(
                detected,
                terminal_menu,
                true,
            ))
        },
    )) {
        Ok(value) => value,
        Err(error) => {
            mark_failure(&app, &run, error);
            return;
        }
    };
    if let Err(error) = check_run(&app, &run) {
        mark_failure(&app, &run, error);
        return;
    }
    if should_return {
        emit_automation_status(
            &app,
            &run.state,
            "BattleMaintenance",
            "检测到当前位于终端/菜单，自动返回已绑定关卡继续剩余场数",
        );
        resume_task(app, run, None);
        return;
    }
    if let Err(error) = start_battle_with_completion(&app, BattleStart::Desktop(config), None, None)
    {
        mark_failure(&app, &run, error);
    }
}

pub(super) fn resume_task(
    app: crate::ProfileApp,
    run: Arc<BattleRunHandle>,
    completion: Option<BattleCompletion>,
) {
    let _ = resume_with_result(app, run, completion);
}

fn resume_with_result(
    app: crate::ProfileApp,
    run: Arc<BattleRunHandle>,
    completion: Option<BattleCompletion>,
) -> Result<(), String> {
    let result = (|| {
        check_run(&app, &run)?;
        *run.state.lock_or_recover() = RunnerState::Starting;
        check_run(&app, &run)?;
        let before = read(&app)?.ok_or("补给任务记录丢失")?;
        emit_automation_status(
            &app,
            &run.state,
            "BattleMaintenance",
            resume_status_message(&before),
        );
        if before.serial != selected_serial(&app)? {
            return Err("设备与原刷本任务不一致".into());
        }
        if before.route.is_none() {
            return Err("原任务没有关卡返回记录".into());
        }
        let arrived = cn_bond_workflow::get_pending_bond_route(app.clone())?
            .is_some_and(|next| can_reuse_arrival(&before, &next));
        // A fresh verified support-page token survives a crash between ingress
        // and starting the next runner. Never leave and pay that ingress again,
        // but still refresh and recheck pending 15-bond seats before resuming.
        if arrived {
            recheck_arrived_successors(&app, &run)?;
        } else {
            // The battle may have closed a moment ago. Shop and quest routes
            // both start from the map. An open receipt is settled in the shop.
            if before.purchase.is_none() {
                let (cancel, _watch) = watch_route(app.clone(), run.clone());
                let relogin = before.returns_from_refused_start();
                tauri::async_runtime::block_on(cn_enhancement_entry::with_cn_menu_linked(
                    app.clone(),
                    Some(cancel),
                    move |cv, frame, device, cancel| {
                        cn_chapter::wait_for_map_after_battle(cv, frame, device, cancel, relogin)
                    },
                ))?;
            }
            native_transaction(&app, &run)?;
        }
        check_run(&app, &run)?;
        let state = read(&app)?.ok_or("补给任务记录丢失")?;
        let route = state.route.as_ref().ok_or("原任务没有关卡返回记录")?;
        let (route_cancel, _route_watch) = watch_route(app.clone(), run.clone());
        if !arrived {
            let returning_msg = "正在返回原关卡，核对入场页面";
            let _ = locked(&app, |task| {
                if task.summary.id == state.summary.id {
                    task.summary.message = returning_msg.into();
                    save(&app, task)?;
                }
                Ok(())
            });
            emit_automation_status(&app, &run.state, "BattleMaintenance", returning_msg);
            if let Some(activity) = &route.activity {
                tauri::async_runtime::block_on(cn_activity::return_to_activity_controlled(
                    app.clone(),
                    route.quest_id,
                    route.ap,
                    activity.storm_pods,
                    route_cancel.clone(),
                    state.config.may_refill_ap(),
                ))?;
            } else if route.ember {
                tauri::async_runtime::block_on(cn_daily::enter_cn_ember_quest_controlled(
                    app.clone(),
                    route.quest_id,
                    route.ap,
                    route_cancel.clone(),
                ))?;
            } else {
                tauri::async_runtime::block_on(cn_chapter::return_to_cn_chapter_quest_controlled(
                    app.clone(),
                    route.quest_id,
                    route.ap,
                    route_cancel.clone(),
                ))?;
            }
        }
        check_run(&app, &run)?;
        let returned = cn_bond_workflow::get_pending_bond_route(app.clone())?
            .filter(|r| r.quest_id == route.quest_id && !r.awaiting_entry)
            .ok_or("返回关卡绑定已变化")?;
        let token = returned.token.clone();
        locked(&app, |task| {
            if task.summary.id != state.summary.id {
                return Err("补给任务已变化".into());
            }
            task.route = Some(returned);
            task.restock_requested = false;
            task.summary.phase = MaintenancePhase::Paused;
            task.summary.message = "已返回原关卡，准备继续剩余场数".into();
            save(&app, task)
        })?;
        let mut config = state.config;
        config.maintenance_id = Some(state.summary.id);
        config.max_mission_runs = state.summary.remaining_runs;
        start_battle_with_completion(&app, BattleStart::Desktop(config), completion, Some(token))
            .map(|_| ())
    })();
    if let Err(error) = &result {
        mark_failure(&app, &run, error.clone());
    }
    result
}

pub(super) fn ready_for_auto_dreamfire(
    task: &MaintenanceTask,
    run: &BattleRunHandle,
    current: bool,
    managed_externally: bool,
) -> bool {
    current
        && !managed_externally
        && task.summary.phase == MaintenancePhase::Running
        && task.pending_auto_dreamfire_workflow_id.is_some()
        && run.team_verification.lock_or_recover().run_id() == task.run_id
        && matches!(*run.state.lock_or_recover(), RunnerState::Finished)
        && !run.cancel.load(Ordering::Acquire)
        && !run.stop_after_current.load(Ordering::Acquire)
}

fn continuation_outcome(
    run: &BattleRunHandle,
    completed_runs: u32,
    result: Result<(), String>,
) -> MaintenanceCompletionOutcome {
    use MaintenanceCompletionOutcome::*;
    if run.cancel.load(Ordering::Acquire) || run.stop_after_current.load(Ordering::Acquire) {
        return Cancelled;
    }
    match result {
        Ok(()) => HandedOff,
        Err(message) => Failed {
            completed_runs,
            message,
        },
    }
}

#[test]
fn entry_continuation_distinguishes_launch_failure_from_handoff_and_stop() {
    use MaintenanceCompletionOutcome::*;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Finished, Some(3));
    assert!(matches!(continuation_outcome(&run, 1, Ok(())), HandedOff));
    assert!(
        matches!(continuation_outcome(&run, 1, Err("补购失败".into())),
        Failed { completed_runs: 1, message } if message == "补购失败")
    );
    run.cancel.store(true, Ordering::Release);
    assert!(matches!(
        continuation_outcome(&run, 1, Err("停止".into())),
        Cancelled
    ));
}

// An unreadable journal cannot be updated safely. Keep it intact and surface
// the failure on the current run, even when Finished was only an entry marker.
fn completion_record(
    run: &BattleRunHandle,
    id: &str,
    record: Result<Option<MaintenanceTask>, String>,
    is_current: impl FnOnce() -> bool,
) -> Result<Option<MaintenanceTask>, MaintenanceCompletionOutcome> {
    use MaintenanceCompletionOutcome::*;
    let reason = match record {
        Ok(Some(state)) => return Ok((state.summary.id == id).then_some(state)),
        Ok(None) => "记录缺失".to_owned(),
        Err(error) => error,
    };
    if !is_current()
        || run.cancel.load(Ordering::Acquire)
        || run.stop_after_current.load(Ordering::Acquire)
    {
        return Err(Cancelled);
    }
    let message = format!("读取补给任务记录失败，请核对补给进度：{reason}");
    *run.state.lock_or_recover() = RunnerState::Error {
        message: message.clone(),
    };
    Err(RecordUnavailable { message })
}

#[test]
fn unreadable_entry_record_surfaces_an_error_without_rewriting_or_resuming() {
    use MaintenanceCompletionOutcome::*;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(super::JOURNAL);
    std::fs::write(&path, b"{broken").unwrap();
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Finished, Some(4));
    let read_record = || crate::storage::read_json_or_default(&path, "刷本补给与轮换");
    assert!(matches!(
        completion_record(&run, "task", read_record(), || true),
        Err(RecordUnavailable { message }) if message.contains("格式错误")
    ));
    assert!(
        matches!(&*run.state.lock_or_recover(), RunnerState::Error { message } if message.contains("补给任务记录"))
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
    let stopped = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Finished, Some(4));
    assert!(matches!(
        completion_record(&stopped, "task", Ok(None), || false),
        Err(Cancelled)
    ));
    stopped.cancel.store(true, Ordering::Release);
    assert!(matches!(
        completion_record(&stopped, "task", read_record(), || true),
        Err(Cancelled)
    ));
    assert_eq!(*stopped.state.lock_or_recover(), RunnerState::Finished);
}

/// Called after the runner and its battle lease have dropped. The original
/// completion callback follows the whole task, rather than each detour.
pub(crate) fn complete_run(
    app: crate::ProfileApp,
    run: Arc<BattleRunHandle>,
    maintenance_id: Option<String>,
    completion: Option<BattleCompletion>,
) -> MaintenanceCompletionOutcome {
    use MaintenanceCompletionOutcome::*;
    let _activity = MaintenanceActivityGuard(run.clone());
    let mut outcome = NotManaged;
    if let Some(id) = maintenance_id {
        let state = match completion_record(&run, &id, read(&app), || current_run(&app, &run)) {
            Ok(state) => state,
            Err(failure) => {
                if let RecordUnavailable { message } = &failure {
                    emit_automation_status(&app, &run.state, "BattleMaintenance", message);
                }
                outcome = failure;
                None
            }
        };
        if let Some(state) = state {
            let completed_runs = state.summary.completed_runs.max(
                state
                    .segment_base
                    .saturating_add(run.progress.lock_or_recover().completed_runs),
            );
            let stopped = run.cancel.load(Ordering::Acquire)
                || run.stop_after_current.load(Ordering::Acquire);
            outcome = match &*run.state.lock_or_recover() {
                _ if stopped => Cancelled,
                RunnerState::Error { message } => Failed {
                    completed_runs,
                    message: message.clone(),
                },
                RunnerState::Finished
                    if state.summary.phase == MaintenancePhase::Running
                        && !state.summary.needs_verification =>
                {
                    Finished { completed_runs }
                }
                _ => Cancelled,
            };
            if let Some(ticket) = &state.pending_auto_dreamfire_workflow_id {
                let ready = {
                    let handle = app.state::<Mutex<RunnerHandle>>();
                    let handle = handle.lock_or_recover();
                    let mcp = handle
                        .latest_mcp
                        .as_ref()
                        .is_some_and(|r| Arc::ptr_eq(r, &run));
                    ready_for_auto_dreamfire(
                        &state,
                        &run,
                        Arc::ptr_eq(&handle.current, &run),
                        completion.is_some() || mcp,
                    )
                };
                if ready {
                    let (cancel, _watch) = watch_route(app.clone(), run.clone());
                    outcome = match cn_bond_workflow::execute_auto_dreamfire(&app, ticket, cancel) {
                        Ok(workflow) if workflow.remaining_runs == Some(0) => {
                            Finished { completed_runs }
                        }
                        Ok(_) => HandedOff,
                        Err(error) => {
                            mark_failure(&app, &run, error.clone());
                            continuation_outcome(&run, completed_runs, Err(error))
                        }
                    };
                } else {
                    if matches!(outcome, Finished { .. }) {
                        outcome = Cancelled;
                    }
                    let _ = locked(&app, |task| {
                        if task.run_id == run.team_verification.lock_or_recover().run_id()
                            && task.pending_auto_dreamfire_workflow_id.as_ref() == Some(ticket)
                        {
                            task.summary.phase = MaintenancePhase::Paused;
                            task.summary.message =
                                "本段已停止或由其他流程接管，未自动使用梦火，请手动核对".into();
                            save(&app, task)?;
                        }
                        Ok(())
                    });
                }
                if let Some(done) = completion {
                    done(app, run);
                }
                return outcome;
            }
            if state.summary.phase == MaintenancePhase::EnhancePending {
                let current = check_run(&app, &run).is_ok()
                    && matches!(*run.state.lock_or_recover(), RunnerState::Finished)
                    && state.run_id == run.team_verification.lock_or_recover().run_id()
                    && completion.is_none();
                if current {
                    *run.state.lock_or_recover() = RunnerState::Starting;
                    let (stop, watch) = watch_route(app.clone(), run.clone());
                    let result = super::enhance::execute(&app, &run, stop);
                    drop(watch);
                    if let Err(error) = result {
                        mark_failure(&app, &run, error.clone());
                        return continuation_outcome(&run, completed_runs, Err(error));
                    }
                    let result = resume_with_result(app, run.clone(), None);
                    return continuation_outcome(&run, completed_runs, result);
                }
                let _ = locked(&app, |task| {
                    if task.summary.id == id
                        && task.summary.phase == MaintenancePhase::EnhancePending
                    {
                        task.summary.phase = MaintenancePhase::Paused;
                        task.summary.message = "本段已停止或由其他流程接管，未开始满仓强化".into();
                        save(&app, task)?;
                    }
                    Ok(())
                });
            }
            if state.summary.phase == MaintenancePhase::RestockPending
                && matches!(*run.state.lock_or_recover(), RunnerState::Finished)
                && check_run(&app, &run).is_ok()
            {
                let result = resume_with_result(app, run.clone(), completion);
                return continuation_outcome(&run, completed_runs, result);
            }
            let _ = locked(&app, |state| {
                if state.summary.id != id {
                    return Ok(());
                }
                if state.summary.phase == MaintenancePhase::Running {
                    state.summary.phase = if !state.summary.needs_verification
                        && matches!(*run.state.lock_or_recover(), RunnerState::Finished)
                    {
                        MaintenancePhase::Finished
                    } else {
                        MaintenancePhase::Paused
                    };
                    state.summary.message = segment_end_message(
                        state.summary.phase == MaintenancePhase::Finished,
                        &run.state.lock_or_recover(),
                        run.progress.lock_or_recover().stop_reason,
                    );
                    save(&app, state)?;
                }
                Ok(())
            });
        }
    }
    if let Some(done) = completion {
        done(app, run);
    }
    outcome
}

/// The task card is what stays on screen, so it carries the reason.
fn segment_end_message(finished: bool, state: &RunnerState, reason: Option<&str>) -> String {
    match (finished, state, reason) {
        (true, _, Some(reason)) => format!("刷本任务已结束：{reason}"),
        (true, _, None) => "刷本任务已结束".into(),
        (false, RunnerState::Error { message }, _) => format!("刷本已停止：{message}"),
        (false, ..) => "刷本已停止，可核对当前页面后处理".into(),
    }
}

#[test]
fn the_task_card_says_why_a_segment_ended() {
    let error = RunnerState::Error {
        message: "画面长时间未更新".into(),
    };
    for (finished, state, reason, text) in [
        (true, &RunnerState::Finished, None, "刷本任务已结束"),
        (
            true,
            &RunnerState::Finished,
            Some("从者满绊"),
            "刷本任务已结束：从者满绊",
        ),
        (false, &error, None, "刷本已停止：画面长时间未更新"),
        (
            false,
            &RunnerState::Idle,
            None,
            "刷本已停止，可核对当前页面后处理",
        ),
    ] {
        assert_eq!(segment_end_message(finished, state, reason), text);
    }
}
