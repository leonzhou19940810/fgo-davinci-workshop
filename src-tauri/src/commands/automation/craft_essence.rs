//! Craft Essence enhancement automation commands and startup lifecycle handling.

use crate::sync_util::MutexExt;
use super::*;

fn apply_ce_lifecycle_event(
    state: &Arc<Mutex<CraftEssenceEnhancementRunnerState>>,
    event: CeLifecycleEvent,
) {
    let mut guard = state.lock_or_recover();
    *guard = ce_lifecycle_transition(guard.clone(), event);
}

fn emit_ce_enhancement_status(
    app: &crate::ProfileApp,
    state: &Arc<Mutex<CraftEssenceEnhancementRunnerState>>,
    screen: &str,
    message: &str,
) {
    let (state_str, status) = {
        let state = state.lock_or_recover();
        (format!("{:?}", *state), state.status())
    };
    crate::recognition_diagnostics::logs::record(app, screen, message);
    let _ = app.emit(
        CE_EVENT_NAME,
        CraftEssenceEnhancementAutomationEvent {
            state: state_str,
            status,
            current_screen: screen.into(),
            message: message.into(),
            level: LogLevel::Info,
        },
    );
}

fn fail_ce_enhancement_start(
    app: &crate::ProfileApp,
    state: &Arc<Mutex<CraftEssenceEnhancementRunnerState>>,
    message: String,
) {
    apply_ce_lifecycle_event(
        state,
        CeLifecycleEvent::Failed {
            message: message.clone(),
        },
    );
    emit_ce_enhancement_status(app, state, "", &format!("启动失败: {message}"));
}

fn stop_ce_enhancement_start(
    app: &crate::ProfileApp,
    state: &Arc<Mutex<CraftEssenceEnhancementRunnerState>>,
) {
    apply_ce_lifecycle_event(state, CeLifecycleEvent::StopRequested);
    emit_ce_enhancement_status(app, state, "", "概念礼装强化自动化已停止");
}

#[tauri::command]
pub(crate) fn start_craft_essence_enhancement_automation(
    app: crate::ProfileApp,
    handle_state: crate::ProfileState<Mutex<CraftEssenceEnhancementRunnerHandle>>,
    coordinator: crate::ProfileState<DeviceOperationCoordinator>,
    debug_state: crate::ProfileState<debug::DebugSidecar>,
    mode: Option<CraftEssenceEnhancementMode>,
) -> Result<(), String> {
    let automation_lease = coordinator.reserve(DeviceOperation::Automation(
        AutomationKind::CraftEssenceEnhancement,
    ))?;

    let server = *app.state::<Mutex<Server>>().lock_or_recover();
    if !ce_server_supported(server) {
        return Err("当前仅支持国服概念礼装强化自动化".into());
    }
    let selected_adb_serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    let state = Arc::new(Mutex::new(CraftEssenceEnhancementRunnerState::Starting));
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut handle = handle_state.lock_or_recover();
        handle.state = state.clone();
        handle.cancel = cancel.clone();
    }

    let debug_sidecar = debug_state.0.clone();
    let mode = mode.unwrap_or_default();
    std::thread::spawn(move || {
        let panic_app = app.clone();
        let panic_state = state.clone();
        crate::sync_util::run_isolated_worker(
            "ce-enhancement",
            move || {
                let automation_lease = automation_lease;
                emit_ce_enhancement_status(&app, &state, "", "正在前往概念礼装强化页…");
                let opened = {
                    let _link = crate::device_operation::CancellationLink::new(
                        Some(cancel.clone()),
                        automation_lease.cancellation(),
                    );
                    cn_enhancement_entry::open_cn_craft_essence_enhancement(
                        &app,
                        selected_adb_serial.clone(),
                        &automation_lease,
                    )
                };
                if cancel.load(Ordering::Relaxed) {
                    stop_ce_enhancement_start(&app, &state);
                    return;
                }
                if let Err(message) = opened {
                    fail_ce_enhancement_start(&app, &state, message);
                    return;
                }
                let Some(AutomationSession {
                    adb: adb_dev,
                    sidecar,
                    input_size,
                    ..
                }) = prepare_automation_session(
                    &app,
                    server,
                    selected_adb_serial,
                    &automation_lease,
                    &debug::DebugSidecar(debug_sidecar.clone()),
                    &cancel,
                    StartupFeedback {
                        scope: "ce-enhancement",
                        progress: &|message| emit_ce_enhancement_status(&app, &state, "", message),
                        failed: &|message| fail_ce_enhancement_start(&app, &state, message),
                        cancelled: &|| stop_ce_enhancement_start(&app, &state),
                    },
                    |_| Ok(()),
                )
                else {
                    return;
                };
                let runner = CraftEssenceEnhancementRunner::new(
                    adb_dev,
                    sidecar,
                    app,
                    state,
                    cancel,
                    input_size,
                    Some(debug_sidecar),
                    mode,
                );
                runner.run();
            },
            move |msg| {
                fail_ce_enhancement_start(
                    &panic_app,
                    &panic_state,
                    format!("礼装强化线程发生内部异常，已安全停止：{msg}"),
                );
            },
        );
    });
    Ok(())
}

#[tauri::command]
pub(crate) fn stop_craft_essence_enhancement_automation(
    handle_state: crate::ProfileState<Mutex<CraftEssenceEnhancementRunnerHandle>>,
) -> Result<(), String> {
    let handle = handle_state.lock_or_recover();
    handle.cancel.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub(crate) fn get_craft_essence_enhancement_automation_status(
    handle_state: crate::ProfileState<Mutex<CraftEssenceEnhancementRunnerHandle>>,
) -> Result<CraftEssenceEnhancementRunnerState, String> {
    let handle = handle_state.lock_or_recover();
    let state = handle.state.lock_or_recover().clone();
    Ok(state)
}
