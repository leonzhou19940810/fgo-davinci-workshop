use crate::sync_util::MutexExt;
use super::shared_resources::ProfileWork;
use crate::commands::{automation, debug, packet_capture, settings::AdbDeviceSettings};
use crate::device_operation::DeviceOperationCoordinator;
use crate::packet_capture::{ResponseStore, StopIntent};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Manager, RunEvent, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub(crate) fn request_quit(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let profiles = app
            .state::<super::windows::ProfileWindows>()
            .begin_quit(&app);
        if profiles.is_empty() {
            app.exit(0);
        } else {
            for profile in profiles {
                request(profile);
            }
        }
    });
}

pub(crate) fn handle_event(app: &tauri::AppHandle, event: &RunEvent) {
    let Some(windows) = app.try_state::<super::windows::ProfileWindows>() else {
        return;
    };
    match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Focused(true),
            ..
        } => windows.record_focus(label),
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if super::windows::is_account_window(label) => {
            if let Some(profile) = windows.find(app, label) {
                api.prevent_close();
                request(profile);
            }
        }
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Destroyed,
            ..
        } => {
            windows.remove(label);
            if super::windows::is_account_window(label) && windows.quit_is_drained() {
                app.exit(0);
            }
        }
        RunEvent::ExitRequested {
            code: None, api, ..
        } => {
            let profiles = windows.all(app);
            if !profiles.is_empty() {
                api.prevent_exit();
                for profile in profiles {
                    request(profile);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn begin_profile_close(
    coordinator: &DeviceOperationCoordinator,
    chapters: &automation::ChapterClearWorkflowStore,
    battle: &Mutex<crate::runner::RunnerHandle>,
) -> bool {
    // Signal synchronously. Scheduler cleanup can block on the journal
    // while an apple confirmation is still deciding whether to dispatch.
    automation::signal_profile_stop(chapters, battle);
    coordinator.begin_close()
}

fn request(app: crate::ProfileApp) {
    let coordinator = app.state::<DeviceOperationCoordinator>();
    if begin_profile_close(&coordinator, &app.state(), &app.state()) {
        app.state::<Mutex<AdbDeviceSettings>>()
            .lock_or_recover()
            .set_selection_closing(true);
        app.state::<ProfileWork>().set_closing(true);
        let _ = crate::commands::assets::cancel_resource_downloads(app.command_state());
        let coordinator = coordinator.inner().clone();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let responses = app.state::<ResponseStore>().inner().clone();
            let mut abandon_capture = false;
            // A start command may still be publishing its runner handle when
            // close is requested. Signal it again until its lease is released.
            loop {
                automation::stop_all_for_profile(&app);
                if !abandon_capture
                    && (coordinator.capture_needs_stop()
                        || (coordinator.is_drained()
                            && responses.interrupted_stop_target().is_some()))
                {
                    if let Err(error) =
                        packet_capture::stop_capture(app.clone(), StopIntent::Shutdown).await
                    {
                        let message = format!("未能确认当前账号的抓包已停止。{error}");
                        let dialog = app.dialog().message(message).title("抓包停止失败").buttons(
                            MessageDialogButtons::OkCancelCustom(
                                "仍然关闭".into(),
                                "返回重试".into(),
                            ),
                        );
                        let dialog =
                            crate::platform::with_message_dialog_parent(dialog, app.window());
                        let close =
                            tauri::async_runtime::spawn_blocking(move || dialog.blocking_show())
                                .await
                                .unwrap_or(false);
                        if !close {
                            app.state::<Mutex<AdbDeviceSettings>>()
                                .lock_or_recover()
                                .set_selection_closing(false);
                            coordinator.abort_close();
                            app.state::<ProfileWork>().set_closing(false);
                            app.global()
                                .state::<super::windows::ProfileWindows>()
                                .cancel_quit();
                            return;
                        }
                        // Invalidate the old watcher without claiming Reqable stopped.
                        // An in-flight poll still owns its lease until its work ends.
                        responses.reset();
                        abandon_capture = true;
                    }
                }
                if coordinator.is_drained()
                    && !responses.has_watch_polls()
                    && !app.state::<ProfileWork>().is_busy()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let debug = app.state::<debug::DebugSidecar>().0.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                let sidecar = debug.lock_or_recover().take();
                drop(sidecar);
            })
            .await;
            let _ = crate::mcp::stop_mcp_server(app.command_state()).await;
            let _ = tauri::async_runtime::spawn_blocking(move || {
                super::windows::close_account_windows(&app);
            })
            .await;
        });
    }
}

#[test]
fn profile_close_cancels_the_published_runner_before_story_binding() {
    use crate::runner::{BattleRunHandle, RunnerHandle, RunnerState};
    use std::sync::{atomic::Ordering, Arc};

    let run = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Running,
        Some(1),
    ));
    let mut battle = RunnerHandle::new_idle();
    battle.replace_current(run.clone(), false);
    assert!(begin_profile_close(
        &DeviceOperationCoordinator::default(),
        &automation::ChapterClearWorkflowStore::default(),
        &Mutex::new(battle),
    ));
    assert!(run.cancel.load(Ordering::Acquire));
}
