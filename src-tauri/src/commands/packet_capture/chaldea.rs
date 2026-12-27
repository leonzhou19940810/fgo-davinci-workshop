//! One Android capture transaction, followed by an allowlisted local projection.
use crate::sync_util::MutexExt;
use super::operation::CaptureOperation;
use crate::chaldea_account::{
    AccountResourceCounts, AccountSnapshot, AccountStore, ImportMetadata,
};
use crate::device_operation::{DeviceOperation, OperationCancellation};
use crate::packet_capture::{
    self, CaptureClientContext, CapturePreflight, HistoryStore, ResponseStore,
};
use crate::packet_capture::manual_import::{self, ManualImportOutcome};
use crate::profiles::shared_resources::ProfileWork;
use crate::{operation_log, runner::LogLevel, ProfileApp, Server};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

#[derive(Clone, Default, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Phase {
    #[default]
    Idle,
    Checking,
    SetupRequired,
    Configuring,
    Waiting,
    Synced,
    Error,
    Stopping,
}
impl Phase {
    fn active(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Configuring | Self::Waiting | Self::Stopping
        )
    }
}
#[derive(Default)]
struct Control {
    generation: u64,
    phase: Phase,
    message: String,
    warnings: Vec<String>,
    compatibility: Option<CapturePreflight>,
    owns_capture: bool,
    cancellation: Option<OperationCancellation>,
    worker_done: Arc<AtomicBool>,
}
#[derive(Default)]
pub(crate) struct ChaldeaSyncStore(Mutex<Control>);
impl ChaldeaSyncStore {
    fn begin(&self, cancellation: OperationCancellation) -> Result<u64, String> {
        let mut state = self.0.lock_or_recover();
        if state.phase.active() || state.owns_capture {
            return Err("账号同步仍在进行，请先停止或等待完成".into());
        }
        state.generation += 1;
        state.phase = Phase::Checking;
        state.message = "正在检查本地登录缓存与模拟器…".into();
        state.warnings.clear();
        state.compatibility = None;
        state.cancellation = Some(cancellation);
        state.worker_done = Arc::new(AtomicBool::new(false));
        Ok(state.generation)
    }
    fn current(&self, generation: u64) -> bool {
        let state = self.0.lock_or_recover();
        state.generation == generation
            && state.phase != Phase::Stopping
            && !state
                .cancellation
                .as_ref()
                .is_some_and(OperationCancellation::is_cancelled)
    }
    fn claim_capture(&self, generation: u64) -> Result<(), String> {
        let mut state = self.0.lock_or_recover();
        if state.generation != generation
            || state.phase == Phase::Stopping
            || state
                .cancellation
                .as_ref()
                .is_some_and(OperationCancellation::is_cancelled)
        {
            return Err("同步已取消，未启动抓包".into());
        }
        // Cancellation sees ownership before any device-side setup or start.
        state.owns_capture = true;
        state.phase = Phase::Configuring;
        Ok(())
    }
    fn edit(&self, generation: u64, change: impl FnOnce(&mut Control)) {
        let mut state = self.0.lock_or_recover();
        if state.generation == generation && state.phase != Phase::Stopping {
            change(&mut state);
        }
    }
    fn enter_setup_required(&self, generation: u64, message: impl Into<String>) {
        self.edit(generation, |s| {
            s.phase = Phase::SetupRequired;
            s.owns_capture = false;
            s.message = message.into();
            s.cancellation = None;
        });
    }
    fn record_preflight_and_prompt_if_needed(
        &self,
        generation: u64,
        report: CapturePreflight,
        approved: bool,
    ) -> bool {
        let prompt = if !report.reqable_installed {
            Some("模拟器尚未安装 Reqable。请先安装官方 Android 版本，再检测并配置。")
        } else if report.certificate_installed != Some(true) && !approved {
            Some("首次同步需要配置模拟器的抓包证书与仅 FGO 的 VPN。确认后继续。")
        } else {
            None
        };
        self.edit(generation, |s| {
            s.warnings = report.warnings.clone();
            s.compatibility = Some(report);
        });
        if let Some(message) = prompt {
            self.enter_setup_required(generation, message);
        }
        prompt.is_some()
    }
    fn commit_if_current<T>(
        &self,
        generation: u64,
        commit: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let state = self.0.lock_or_recover();
        if state.generation != generation
            || state.phase == Phase::Stopping
            || state
                .cancellation
                .as_ref()
                .is_some_and(OperationCancellation::is_cancelled)
        {
            return Err("同步已取消，未更新本地快照".into());
        }
        // Keep the lock through atomic persistence; cancellation cannot pass between
        // the generation check and the write.
        commit()
    }
}

struct WorkerCompletion(Arc<AtomicBool>);
impl Drop for WorkerCompletion {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChaldeaWorkspace {
    phase: Phase,
    message: String,
    warnings: Vec<String>,
    compatibility: Option<CapturePreflight>,
    snapshot: Option<AccountSnapshot>,
    /// Also true after a failed capture stop; the UI must retain its stop action.
    active: bool,
}
fn workspace(app: &ProfileApp) -> Result<ChaldeaWorkspace, String> {
    let snapshot = app.state::<AccountStore>().snapshot()?;
    let store = app.state::<ChaldeaSyncStore>();
    let state = store.0.lock_or_recover();
    Ok(ChaldeaWorkspace {
        phase: state.phase.clone(),
        message: state.message.clone(),
        warnings: state.warnings.clone(),
        compatibility: state.compatibility.clone(),
        snapshot,
        active: state.phase.active() || state.owns_capture,
    })
}
fn announce(app: &ProfileApp) {
    if let Ok(view) = workspace(app) {
        let _ = app.emit("chaldea-sync-progress", view);
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct SetupConsent {
    server: Server,
    serial: String,
    package: String,
}
fn consent_path(app: &ProfileApp) -> std::path::PathBuf {
    crate::paths::profile_data_dir(app).join("chaldea-capture-setup.json")
}
fn has_consent(app: &ProfileApp, target: &super::operation::CaptureTarget) -> Result<bool, String> {
    let saved: Option<SetupConsent> =
        crate::storage::read_json_or_default(&consent_path(app), "账号同步环境授权")?;
    Ok(saved
        == Some(SetupConsent {
            server: target.server,
            serial: target.serial.clone(),
            package: target.package.clone(),
        }))
}
fn import(
    app: &ProfileApp,
    server: Server,
    generation: u64,
    capture: packet_capture::AccountCapture,
) -> Result<(), String> {
    let _work = app.state::<ProfileWork>().reserve_io()?;
    let mut catalog = crate::commands::catalog::account_catalog(server).unwrap_or_default();
    if let Err(error) = crate::commands::catalog::enrich_account_metadata(app, server, &mut catalog)
    {
        operation_log::emit(
            app,
            LogLevel::Warn,
            format!("账号数据仍会保存，部分名称暂显示标准 ID：{error}"),
        );
    }
    // Serialize cancellation against the final commit, after optional metadata I/O.
    let sync = app.state::<ChaldeaSyncStore>();
    sync.commit_if_current(generation, || {
        app.state::<AccountStore>().import_snapshot(
            &capture.body,
            server,
            ImportMetadata {
                capture_id: capture.capture_id,
                captured_at: capture.captured_at,
            },
            &catalog,
        )
    })?;
    Ok(())
}
fn require_workflows_idle(app: &ProfileApp) -> Result<(), String> {
    if app
        .state::<crate::commands::automation::EmberWorkflowStore>()
        .is_running()
        || app
            .state::<crate::commands::automation::ServantFeedStore>()
            .is_running()
        || app
            .state::<crate::commands::automation::ChapterClearWorkflowStore>()
            .is_running()
    {
        return Err("养成或章节任务正在运行，请等待任务结束后再同步账号".into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn get_chaldea_workspace(app: ProfileApp) -> Result<ChaldeaWorkspace, String> {
    tauri::async_runtime::spawn_blocking(move || workspace(&app))
        .await
        .map_err(|_| "读取本地迦勒底数据失败".to_string())?
}

#[tauri::command]
pub(crate) async fn get_account_resource_counts(
    app: ProfileApp,
) -> Result<AccountResourceCounts, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let server = *app.state::<Mutex<Server>>().lock_or_recover();
        app.state::<AccountStore>().resource_counts(server)
    })
    .await
    .map_err(|_| "读取账号资源余量失败".to_string())?
}

#[tauri::command]
pub(crate) async fn sync_chaldea(
    app: ProfileApp,
    client_context: Option<CaptureClientContext>,
    refresh: Option<bool>,
    allow_setup: Option<bool>,
) -> Result<ChaldeaWorkspace, String> {
    require_workflows_idle(&app)?;
    // Reserve before declaring ownership, so a failed start can never stop another capture.
    let operation = CaptureOperation::reserve(&app, DeviceOperation::StartPacketCapture)?;
    let generation = app
        .state::<ChaldeaSyncStore>()
        .begin(operation.cancellation.clone())?;
    let worker_done = app
        .state::<ChaldeaSyncStore>()
        .0
        .lock_or_recover()
        .worker_done
        .clone();
    let view_app = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _completion = WorkerCompletion(worker_done);
        let result = synchronize(
            &app,
            &operation,
            generation,
            client_context.as_ref(),
            refresh.unwrap_or(false),
            allow_setup.unwrap_or(false),
        );
        if let Err(error) = &result {
            let needs_stop = operation.responses.interrupted_stop_target().is_some()
                || app
                    .state::<crate::device_operation::DeviceOperationCoordinator>()
                    .capture_needs_stop();
            app.state::<ChaldeaSyncStore>().edit(generation, |state| {
                state.phase = Phase::Error;
                state.message = error.clone();
                // Never claim a pre-existing standalone packet-capture stop
                // target when this sync run never claimed capture ownership.
                state.owns_capture = state.owns_capture && needs_stop;
                state.cancellation = None;
            });
            operation_log::emit(&app, LogLevel::Warn, error);
        }
        drop(operation);
        announce(&app);
        result
    })
    .await
    .map_err(|_| "账号同步任务异常结束".to_string())?;
    // A recoverable setup/start error is rendered alongside the previous snapshot.
    let _ = result;
    workspace(&view_app)
}

fn synchronize(
    app: &ProfileApp,
    operation: &CaptureOperation,
    generation: u64,
    context: Option<&CaptureClientContext>,
    refresh: bool,
    allow_setup: bool,
) -> Result<(), String> {
    let target = operation.prepare(context)?;
    let state = app.state::<ChaldeaSyncStore>();
    if !state.current(generation) {
        return Err("同步已取消".into());
    }
    if !refresh {
        if let Some(capture) = app.state::<Arc<HistoryStore>>().latest_account_capture(
            target.server,
            &target.serial,
            &target.package,
        )? {
            operation.cancellation.check()?;
            import(app, target.server, generation, capture)?;
            state.edit(generation, |s| {
                s.phase = Phase::Synced;
                s.message = "已读取本机登录缓存；数量以采集时间为准，可重新同步获取新数据".into();
                s.cancellation = None;
            });
            return Ok(());
        }
    }
    let report = packet_capture::diagnose(
        target.server,
        &target.package,
        &operation.adb_path,
        Some(&target.serial),
        &operation.cancellation,
    )?;
    let needs_setup = report.certificate_installed != Some(true);
    let approved = allow_setup || (report.reqable_installed && has_consent(app, &target)?);
    if state.record_preflight_and_prompt_if_needed(generation, report, approved) {
        return Ok(());
    }
    let mut ran_setup = false;
    if needs_setup && approved {
        ran_setup = true;
        state.claim_capture(generation)?;
        state.edit(generation, |s| {
            s.message = "正在配置此模拟器的 Reqable…".into();
        });
        announce(app);
        let result = packet_capture::setup(
            target.server,
            &target.package,
            &operation.adb_path,
            Some(&target.serial),
            &mut |level, message| {
                operation_log::emit(app, level, message);
                state.edit(generation, |s| s.message = message.into());
                announce(app);
            },
            &operation.cancellation,
        )?;
        operation.cancellation.check()?;
        crate::storage::write_json_atomic(
            &consent_path(app),
            &SetupConsent {
                server: target.server,
                serial: target.serial.clone(),
                package: target.package.clone(),
            },
            "账号同步环境授权",
        )?;
        state.edit(generation, |s| s.warnings.extend(result.warnings.clone()));
    }
    operation.cancellation.check()?;
    require_workflows_idle(app)?;
    state.claim_capture(generation)?;
    state.edit(generation, |s| {
        s.message = "正在启动 Reqable 采集；首次出现 VPN 提示时，请在模拟器内允许连接。".into();
    });
    announce(app);
    let keys = packet_capture::ApiKeyStore::new(
        crate::paths::profile_data_dir(app).join("packet-capture/api-keys.json"),
    );
    let jar = crate::resolve_scrcpy_jar(app).unwrap_or_default();
    let authorization = app.state::<packet_capture::AuthorizationStore>();
    let start_once = || {
        packet_capture::start_capture_preserving_game(
            target.server,
            &target.package,
            &operation.adb_path,
            Some(&target.serial),
            &operation.cancellation,
            &keys,
            &jar,
            &authorization,
            &mut |message| {
                state.edit(generation, |s| s.message = message.into());
                announce(app);
            },
            &mut |message| operation_log::emit_debug(app, operation_log::DebugSource::App, message),
        )
    };
    let started = match start_once() {
        Ok(started) => started,
        Err(error) => match decide_chaldea_capture_config_recovery(ran_setup, approved, &error) {
            ChaldeaConfigRecovery::PromptSetup => {
                operation.cancellation.check()?;
                state.enter_setup_required(
                    generation,
                    "首次同步需要配置模拟器的 Reqable 仅抓所选 FGO 客户端规则。确认后继续。",
                );
                return Ok(());
            }
            ChaldeaConfigRecovery::AutoConfigureAndRetry => {
                operation.cancellation.check()?;
                state.edit(generation, |s| {
                    s.message = "正在配置此模拟器的 Reqable 仅抓所选 FGO 客户端…".into();
                });
                announce(app);
                let configured = packet_capture::configure(
                    target.server,
                    &target.package,
                    &operation.adb_path,
                    Some(&target.serial),
                    &operation.cancellation,
                )?;
                operation.cancellation.check()?;
                crate::storage::write_json_atomic(
                    &consent_path(app),
                    &SetupConsent {
                        server: target.server,
                        serial: target.serial.clone(),
                        package: target.package.clone(),
                    },
                    "账号同步环境授权",
                )?;
                state.edit(generation, |s| {
                    s.warnings.extend(configured.warnings.clone());
                    s.message =
                        "正在启动 Reqable 采集；首次出现 VPN 提示时，请在模拟器内允许连接。".into();
                });
                announce(app);
                match start_once() {
                    Ok(started) => started,
                    Err(retry_error) => {
                        operation.retain_if_stop_unconfirmed(
                            DeviceOperation::StartPacketCapture,
                            &target.serial,
                            &retry_error,
                        );
                        return Err(retry_error.message);
                    }
                }
            }
            ChaldeaConfigRecovery::PropagateError => {
                operation.retain_if_stop_unconfirmed(
                    DeviceOperation::StartPacketCapture,
                    &target.serial,
                    &error,
                );
                return Err(error.message);
            }
        },
    };
    operation.cancellation.check()?;
    let capture_generation = started.begin_response_watch(
        &operation.responses,
        Some(operation.lease.begin_capture_session()?),
    );
    state.edit(generation, |s| {
        s.phase = Phase::Waiting;
        s.message =
            "正在等待登录数据。请在游戏内正常重新登录；达·芬奇工房不会重启游戏或修改登录状态。".into();
    });
    watch(
        app.clone(),
        target.server,
        target.package,
        generation,
        capture_generation,
    );
    Ok(())
}

fn watch(
    app: ProfileApp,
    server: Server,
    package: String,
    generation: u64,
    capture_generation: u64,
) {
    let responses = app.state::<ResponseStore>().inner().clone();
    let history = app.state::<Arc<HistoryStore>>().inner().clone();
    let adb = crate::adb::resolve_adb_path(&app);
    tauri::async_runtime::spawn(async move {
        while let Some(poll_lease) = responses.begin_watch_poll(capture_generation) {
            let app = app.clone();
            let responses = responses.clone();
            let history = history.clone();
            let adb = adb.clone();
            let package = package.clone();
            let poll = tauri::async_runtime::spawn_blocking(move || {
                let _poll = poll_lease;
                let state = app.state::<ChaldeaSyncStore>();
                if !state.current(generation) {
                    return None;
                }
                let captured = responses.poll(capture_generation, &adb, &mut |message| {
                    operation_log::emit_debug(&app, operation_log::DebugSource::App, message)
                });
                let saved = history.sync_for_client(&captured, &package);
                if let Some(capture) = captured.account_capture(server) {
                    let result = saved
                        .map(|_| ())
                        .and_then(|_| import(&app, server, generation, capture));
                    state.edit(generation, |s| {
                        let stopped = !app
                            .state::<crate::device_operation::DeviceOperationCoordinator>()
                            .capture_needs_stop();
                        s.owns_capture = !stopped;
                        s.warnings = captured.warnings.clone();
                        match result {
                            Ok(()) if stopped => {
                                s.phase = Phase::Synced;
                                s.message = "迦勒底数据已同步到当前配置档".into();
                                s.cancellation = None;
                            }
                            Ok(()) => {
                                s.phase = Phase::Error;
                                s.message =
                                    format!("数据已保存，但抓包未停止：{}", captured.message);
                            }
                            Err(error) => {
                                s.phase = Phase::Error;
                                s.message = error;
                                if stopped {
                                    s.cancellation = None;
                                }
                            }
                        }
                    });
                    announce(&app);
                    return None;
                }
                let delay = responses.watch_delay(capture_generation);
                if delay.is_none() {
                    state.edit(generation, |s| {
                        s.phase = Phase::Error;
                        s.message = captured.message;
                        s.owns_capture = app
                            .state::<crate::device_operation::DeviceOperationCoordinator>()
                            .capture_needs_stop();
                        if !s.owns_capture {
                            s.cancellation = None;
                        }
                    });
                    announce(&app);
                }
                delay
            })
            .await;
            match poll {
                Ok(Some(delay)) => tokio::time::sleep(delay).await,
                _ => break,
            }
        }
    });
}

#[tauri::command]
pub(crate) async fn cancel_chaldea_sync(app: ProfileApp) -> Result<ChaldeaWorkspace, String> {
    let (owns_capture, token, worker_done) = {
        let store = app.state::<ChaldeaSyncStore>();
        let mut state = store.0.lock_or_recover();
        if (!state.phase.active() && !state.owns_capture) || state.phase == Phase::Stopping {
            drop(state);
            return workspace(&app);
        }
        state.phase = Phase::Stopping;
        state.message = "正在停止账号同步…".into();
        (
            state.owns_capture,
            state.cancellation.clone(),
            state.worker_done.clone(),
        )
    };
    // Acquire interrupted-capture handoff under the coordinator lock before
    // signalling cancellation, without holding the ChaldeaSyncStore lock.
    if let Some(token) = token {
        if owns_capture {
            app.state::<crate::device_operation::DeviceOperationCoordinator>()
                .interrupt_capture_setup(&token);
        } else {
            token.cancel();
        }
    }
    announce(&app);
    let result = if owns_capture {
        super::stop_packet_capture(app.clone()).await
    } else {
        // A local-cache or diagnostic cancellation sends no Reqable stop command.
        while !worker_done.load(Ordering::Acquire) {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        Ok(())
    };
    {
        let store = app.state::<ChaldeaSyncStore>();
        let mut state = store.0.lock_or_recover();
        state.generation += 1;
        state.cancellation = None;
        match result {
            Ok(()) => {
                state.phase = Phase::Idle;
                state.message = "同步已停止，原有账号快照保留".into();
                state.owns_capture = false;
            }
            Err(error) => {
                state.phase = Phase::Error;
                state.message = error;
                state.owns_capture = true;
            }
        }
    }
    announce(&app);
    workspace(&app)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChaldeaConfigRecovery {
    PromptSetup,
    AutoConfigureAndRetry,
    PropagateError,
}

fn is_capture_config_setup_error(error: &packet_capture::StartCaptureError) -> bool {
    !error.stop_unconfirmed
        && (error.message.contains("请先点击环境配置")
            || error.message.contains("Reqable 未开启 VPN 模式")
            || error.message.contains("Reqable 应用筛选未覆盖所选客户端")
            || error.message.contains("Reqable VPN 未覆盖所选客户端"))
}

fn decide_chaldea_capture_config_recovery(
    ran_setup: bool,
    approved: bool,
    error: &packet_capture::StartCaptureError,
) -> ChaldeaConfigRecovery {
    if ran_setup || !is_capture_config_setup_error(error) {
        return ChaldeaConfigRecovery::PropagateError;
    }
    if approved {
        ChaldeaConfigRecovery::AutoConfigureAndRetry
    } else {
        ChaldeaConfigRecovery::PromptSetup
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_response_picker_accepts_php_and_previous_formats() {
        for extension in ["json", "har", "txt", "php"] {
            assert!(MANUAL_CAPTURE_FILE_EXTENSIONS.contains(&extension));
        }
    }

    #[test]
    fn silent_pm_path_exit_one_prompts_for_reqable_even_with_setup_consent() {
        for approved in [false, true] {
            let store = ChaldeaSyncStore::default();
            let cancellation = OperationCancellation::default();
            let generation = store.begin(cancellation.clone()).unwrap();
            let report = packet_capture::diagnose_using(
                Server::Cn,
                "com.bilibili.fatego",
                Some("device"),
                &cancellation,
                &mut |args| match args {
                    ["devices", "-l"] => Ok(b"List of devices attached\ndevice device\n".to_vec()),
                    [.., "getprop ro.build.version.sdk"] => Ok(b"33".to_vec()),
                    [.., "pm path com.reqable.android"] => {
                        Err("ADB 命令异常退出（exit status: 1）".into())
                    }
                    [.., script] if script.contains("id -u") => Ok(b"2000".to_vec()),
                    _ => panic!("unexpected command: {args:?}"),
                },
            )
            .unwrap();
            assert!(store.record_preflight_and_prompt_if_needed(generation, report, approved));
            let state = store.0.lock().unwrap();
            assert_eq!(state.phase, Phase::SetupRequired);
            assert!(state.message.contains("尚未安装 Reqable"));
            assert!(!state.compatibility.as_ref().unwrap().reqable_installed);
            assert!(!state.owns_capture);
        }
    }

    #[test]
    fn missing_reqable_capture_config_recovers_instead_of_trapping_chaldea_sync() {
        let missing = packet_capture::StartCaptureError {
            message: "请先点击环境配置，将 Reqable 设置为仅抓所选国服 FGO 客户端".into(),
            stop_unconfirmed: false,
        };
        assert_eq!(
            decide_chaldea_capture_config_recovery(false, false, &missing),
            ChaldeaConfigRecovery::PromptSetup
        );
        assert_eq!(
            decide_chaldea_capture_config_recovery(false, true, &missing),
            ChaldeaConfigRecovery::AutoConfigureAndRetry
        );
        // Bounded to one attempt: if setup already ran, propagate instead of looping.
        assert_eq!(
            decide_chaldea_capture_config_recovery(true, true, &missing),
            ChaldeaConfigRecovery::PropagateError
        );
        // Confirmed-stopped VpnScope::ExcludesGame also enters the same bounded recovery path.
        let excludes_game = packet_capture::StartCaptureError {
            message: "Reqable VPN 未覆盖所选客户端，请重新进行环境配置后重试；抓包已关闭".into(),
            stop_unconfirmed: false,
        };
        assert_eq!(
            decide_chaldea_capture_config_recovery(false, false, &excludes_game),
            ChaldeaConfigRecovery::PromptSetup
        );
        assert_eq!(
            decide_chaldea_capture_config_recovery(false, true, &excludes_game),
            ChaldeaConfigRecovery::AutoConfigureAndRetry
        );
        assert_eq!(
            decide_chaldea_capture_config_recovery(
                false,
                true,
                &packet_capture::StartCaptureError {
                    message: excludes_game.message.clone(),
                    stop_unconfirmed: true,
                }
            ),
            ChaldeaConfigRecovery::PropagateError
        );
        // Transient config-read error must NOT trigger Reqable stop/rewrite.
        let transient_read = packet_capture::StartCaptureError {
            message: "读取 Reqable 配置失败，请确认模拟器连接正常后重试".into(),
            stop_unconfirmed: false,
        };
        assert_eq!(
            decide_chaldea_capture_config_recovery(false, true, &transient_read),
            ChaldeaConfigRecovery::PropagateError
        );
        // Never treat unconfirmed stop or unrelated errors as setup prompts.
        let unconfirmed = packet_capture::StartCaptureError {
            message: missing.message.clone(),
            stop_unconfirmed: true,
        };
        assert_eq!(
            decide_chaldea_capture_config_recovery(false, false, &unconfirmed),
            ChaldeaConfigRecovery::PropagateError
        );
        let other = packet_capture::StartCaptureError {
            message: "未能连接 Reqable 控制接口".into(),
            stop_unconfirmed: false,
        };
        assert_eq!(
            decide_chaldea_capture_config_recovery(false, true, &other),
            ChaldeaConfigRecovery::PropagateError
        );
        // Production enter_setup_required helper must release owns_capture so confirming setup can begin.
        let store = ChaldeaSyncStore::default();
        let generation = store.begin(OperationCancellation::default()).unwrap();
        store.claim_capture(generation).unwrap();
        assert!(store.0.lock().unwrap().owns_capture);
        store.enter_setup_required(generation, "需要重新配置");
        assert_eq!(store.0.lock().unwrap().phase, Phase::SetupRequired);
        assert!(!store.0.lock().unwrap().owns_capture);
        assert!(store.begin(OperationCancellation::default()).is_ok());
    }

    #[test]
    fn cancellation_before_capture_claim_cannot_start_device_setup() {
        let store = ChaldeaSyncStore::default();
        let token = OperationCancellation::default();
        let generation = store.begin(token.clone()).unwrap();
        store.0.lock().unwrap().phase = Phase::Stopping;
        let start = || -> Result<(), String> {
            store.claim_capture(generation)?;
            panic!("cancelled worker must never reach device setup");
        };
        assert!(start().is_err());
        assert!(!store.0.lock().unwrap().owns_capture);
        store.0.lock().unwrap().phase = Phase::Idle;
        token.cancel();
        assert!(!store.current(generation));
        assert!(start().is_err());
        let next = store.begin(OperationCancellation::default()).unwrap();
        assert!(start().is_err());
        store.claim_capture(next).unwrap();
        assert!(store.0.lock().unwrap().owns_capture);
    }

    #[test]
    fn cancelling_a_metadata_wait_preserves_the_old_account_file() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("account.json");
        std::fs::write(&path, "previous-account").unwrap();
        let store = ChaldeaSyncStore::default();
        let token = OperationCancellation::default();
        let generation = store.begin(token.clone()).unwrap();
        // The same token is cancelled by window-close, even before phase changes.
        token.cancel();
        let result = store.commit_if_current(generation, || {
            crate::storage::write_bytes_atomic(&path, b"late-new-account", "fixture")
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous-account");
        store.edit(generation, |state| state.phase = Phase::Idle);
        let next = store.begin(OperationCancellation::default()).unwrap();
        assert!(store
            .commit_if_current::<()>(generation, || panic!("old worker must not commit"))
            .is_err());
        store
            .commit_if_current(next, || {
                crate::storage::write_bytes_atomic(&path, b"current-account", "fixture")
            })
            .unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "current-account");
    }

    #[test]
    fn cache_and_preflight_do_not_claim_reqable_cleanup_but_a_failed_stop_stays_active() {
        let store = ChaldeaSyncStore::default();
        let generation = store.begin(OperationCancellation::default()).unwrap();
        assert!(!store.0.lock().unwrap().owns_capture);
        store.edit(generation, |state| {
            state.phase = Phase::SetupRequired;
        });
        assert!(!store.0.lock().unwrap().owns_capture);
        let next = store.begin(OperationCancellation::default()).unwrap();
        store.edit(next, |state| {
            state.phase = Phase::Error;
            state.owns_capture = true;
        });
        assert!(store.begin(OperationCancellation::default()).is_err());
    }

    #[test]
    fn rejected_sync_never_claims_a_standalone_packet_capture_stop_target() {
        let store = ChaldeaSyncStore::default();
        let generation = store.begin(OperationCancellation::default()).unwrap();
        // Sync failed before claim_capture (e.g., ResponseStore already held
        // an unconfirmed stop target from standalone PacketCapturePage).
        let external_needs_stop = true;
        store.edit(generation, |state| {
            state.phase = Phase::Error;
            state.message = "请先停止抓包，再选择客户端或配置环境".into();
            state.owns_capture = state.owns_capture && external_needs_stop;
            state.cancellation = None;
        });
        let inner = store.0.lock().unwrap();
        assert!(
            !inner.owns_capture,
            "sync must not claim ownership of another capture's stop target"
        );
        assert!(inner.cancellation.is_none());
    }

    #[test]
    fn worker_completion_is_signalled_during_early_unwind() {
        let done = Arc::new(AtomicBool::new(false));
        let cloned = done.clone();
        let _ = std::panic::catch_unwind(move || {
            let _done = WorkerCompletion(cloned);
            panic!("synthetic worker failure");
        });
        assert!(done.load(Ordering::Acquire));
    }
}

pub(crate) const MANUAL_CAPTURE_FILE_EXTENSIONS: &[&str] = &["json", "har", "txt", "php"];

#[tauri::command]
pub(crate) async fn pick_manual_capture_file(app: ProfileApp) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.file_dialog()
            .set_title("选择登录抓包")
            .add_filter("登录响应", MANUAL_CAPTURE_FILE_EXTENSIONS)
            .blocking_pick_file()
            .map(|file| {
                file.into_path()
                    .map(|p| p.to_string_lossy().into_owned())
                    .map_err(|_| "无法读取所选文件路径".to_owned())
            })
            .transpose()
    })
    .await
    .map_err(|_| "打开文件对话框失败")?
}

async fn import_manual(
    app: ProfileApp,
    read: impl FnOnce() -> Result<String, String> + Send + 'static,
    expected_confirmation_token: Option<String>,
) -> Result<ManualImportOutcome, String> {
    let work = app.state::<ProfileWork>().reserve_io()?;
    let server = *app.state::<Mutex<Server>>().lock_or_recover();
    tauri::async_runtime::spawn_blocking(move || {
        let _work = work;
        let input = manual_import::parse(&read()?, server)?;
        // The live metadata enrichment can fetch and write a cache. A manual
        // import (including the confirmation preview) stays entirely local.
        let catalog = crate::commands::catalog::account_catalog(server).unwrap_or_default();
        let result = {
            // Share the live sync's commit lock so two simultaneous first imports
            // cannot both bypass the missing-time confirmation.
            let sync = app.state::<ChaldeaSyncStore>();
            let mut state = sync.0.lock_or_recover();
            if server != *app.state::<Mutex<Server>>().lock_or_recover() {
                return Err("服区已切换，请重新导入".into());
            }
            let outcome = input.commit(
                &app.state::<AccountStore>(),
                &app.state::<Arc<HistoryStore>>(),
                &catalog,
                expected_confirmation_token.as_deref(),
                chrono::Utc::now().timestamp_millis() as u64,
            )?;
            if outcome.snapshot.is_some() && !state.phase.active() && !state.owns_capture {
                state.phase = Phase::Synced;
                state.message.clone_from(&outcome.message);
                state.warnings.clone_from(&outcome.warnings);
                state.compatibility = None;
            }
            outcome
        };
        if result.snapshot.is_some() {
            for warning in &result.warnings {
                operation_log::emit(&app, LogLevel::Warn, warning.clone());
            }
            announce(&app);
        }
        Ok(result)
    })
    .await
    .map_err(|_| "本地导入任务失败")?
}

#[tauri::command]
pub(crate) async fn import_manual_capture_file(
    app: ProfileApp,
    path: String,
    expected_confirmation_token: Option<String>,
) -> Result<ManualImportOutcome, String> {
    import_manual(
        app,
        move || manual_import::read_file(path),
        expected_confirmation_token,
    )
    .await
}

#[tauri::command]
pub(crate) async fn import_manual_capture_text(
    app: ProfileApp,
    text: String,
    expected_confirmation_token: Option<String>,
) -> Result<ManualImportOutcome, String> {
    import_manual(app, move || Ok(text), expected_confirmation_token).await
}
