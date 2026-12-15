//! Battle startup transaction, including reservation, callbacks and finish guard scope.

use crate::sync_util::MutexExt;
use super::*;

pub(super) fn resolve_effective_verify_skill_activation(
    chapter_clear: bool,
    settings: &RecognitionSettings,
) -> bool {
    chapter_clear || settings.verify_skill_activation
}

pub(crate) fn start_battle_with_completion(
    app: &crate::ProfileApp,
    start: BattleStart,
    completion: Option<BattleCompletion>,
    route_token: Option<String>,
) -> Result<String, String> {
    start_battle_with_attempt(app, start, completion, route_token, None)
}

pub(super) fn start_battle_with_attempt(
    app: &crate::ProfileApp,
    start: BattleStart,
    completion: Option<BattleCompletion>,
    route_token: Option<String>,
    attempt: Option<crate::runner::checkpoint::AttemptSession>,
) -> Result<String, String> {
    let automation_lease = app
        .state::<DeviceOperationCoordinator>()
        .reserve(DeviceOperation::Automation(AutomationKind::Battle))?;

    let started_by_mcp = matches!(start, BattleStart::Mcp { .. });
    let (mut config, mut project, scenes, advanced_scenes) = match start {
        // This is the exact project and command snapshot validated before navigation.
        BattleStart::Scheduled { config, snapshot } => (
            config,
            snapshot.project,
            snapshot.battle_scenes,
            snapshot.advanced_battle_scenes,
        ),
        BattleStart::Desktop(mut config) => {
            let project = read_projects(app)?
                .into_iter()
                .find(|project| project.id == config.project_id)
                .ok_or("未找到当前编队项目")?;
            let (scenes, advanced_scenes) = if config.story_support_only {
                (crate::runner::story_support_only_scenes(), Vec::new())
            } else if project.advanced_mode {
                validate_grand_lineup(&mut config)?;
                (
                    Vec::new(),
                    load_advanced_battle_scenes(app.clone(), config.project_id.clone())?,
                )
            } else {
                (
                    crate::runner::sanitize_scenes_for_run_config(
                        &config,
                        load_battle_scenes(app.clone(), config.project_id.clone())?,
                    ),
                    Vec::new(),
                )
            };
            (config, project, scenes, advanced_scenes)
        }
        BattleStart::Mcp { project_id } => {
            let snapshot = read_config_snapshot(app, &project_id)?;
            let mut config = RunConfig::from_project(&snapshot.project);
            if snapshot.project.advanced_mode {
                validate_grand_lineup(&mut config)?;
            }
            (
                config,
                snapshot.project,
                snapshot.battle_scenes,
                snapshot.advanced_battle_scenes,
            )
        }
    };
    let maintenance_resume = config.maintenance_id.is_some();
    let server = *app.state::<Mutex<Server>>().lock_or_recover();
    let selected_activity = cn_activity_start::selected(&config, route_token.as_deref(), server)?;
    let mut bond_route = if attempt.as_ref().is_some_and(|a| a.is_resume()) {
        // Never consume a pending route or run a new entry during a takeover.
        if route_token.is_some()
            || selected_activity.is_some()
            || maintenance_resume
            || !config.chapter_clear
            || config.story_clear
            || project.advanced_mode
            || cn_bond_workflow::get_pending_bond_route(app.clone())?.is_some()
        {
            return Err(crate::runner::checkpoint::UNPROVEN.into());
        }
        None
    } else {
        cn_bond_workflow::take_route(app, route_token.as_deref())?
    };
    if bond_route.is_none() {
        if let Some(id) = config.maintenance_id.as_deref() {
            bond_route = cn_battle_maintenance::stored_route(app, id)?;
        }
    }
    let entry_preflight = cn_battle_maintenance::preview_entry(&config, bond_route.as_ref())?;
    let selected_adb_serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    let advanced_mode = !config.story_support_only && project.advanced_mode;
    let recognition_settings = effective_recognition_settings(
        *app.state::<Mutex<RecognitionSettings>>().lock_or_recover(),
        project.recognition_settings,
    );
    config.support_ce_threshold = recognition_settings.support_ce_threshold;
    config.support_ce_full_gate_threshold = recognition_settings.support_ce_full_gate_threshold;
    config.support_mlb_icon_threshold = recognition_settings.support_mlb_icon_threshold;
    config.support_bond_icon_threshold = recognition_settings.support_bond_icon_threshold;
    config.noble_phantasm_detection_mode = if config.story_support_only {
        crate::commands::settings::NoblePhantasmDetectionMode::Card
    } else {
        recognition_settings.noble_phantasm_detection_mode
    };
    config.stop_on_bond_level_up = recognition_settings.stop_on_bond_level_up;
    config.stop_on_bond_max_level =
        recognition_settings.stop_on_bond_max_level || config.chapter_clear;
    config.auto_capture_bond_level_up = recognition_settings.auto_capture_bond_level_up;
    config.verify_skill_activation =
        resolve_effective_verify_skill_activation(config.chapter_clear, &recognition_settings);
    config.enable_extra_class_filter = recognition_settings.enable_extra_class_filter;
    if !config.story_support_only && config.support_class_filter.is_none() {
        config.support_class_filter = project.support_class_filter.clone();
    }
    config.support_class_filter_mode = project
        .recognition_settings
        .and_then(|settings| settings.support_class_filter_mode)
        .unwrap_or_default();
    config.support_full_list_ocr_fallback = recognition_settings.support_full_list_ocr_fallback;
    config.unknown_screen_timeout_count = recognition_settings.unknown_screen_timeout_count;
    config.ap_recovery_confirm_wait_ms = recognition_settings.ap_recovery_confirm_wait_ms;
    let debug_settings = *app.state::<Mutex<DebugSettings>>().lock_or_recover();
    config.auto_capture_battle_before_attack = debug_settings.auto_capture_battle_before_attack;
    config.auto_capture_battle_result_loot = debug_settings.auto_capture_battle_result_loot;
    config.auto_friend_request = recognition_settings.auto_friend_request;
    config.auto_capture_skill_use_probe = debug_settings.auto_capture_skill_use_probe;
    config.auto_capture_unrecognized_critical_chance =
        debug_settings.auto_capture_unrecognized_critical_chance;
    config.prefer_higher_critical_chance =
        !config.story_support_only && project.prefer_higher_critical_chance;
    let mystic_code_item_templates = config
        .mystic_code_id
        .and_then(|id| {
            resolve_mystic_code_assets_dir(app).map(|dir| mystic_code_item_templates(&dir, id))
        })
        .unwrap_or_default();

    cn_battle_maintenance::prepare_run(app, &mut config, &mut project, bond_route.clone())?;
    let maintenance_id = config.maintenance_id.clone();
    let team_check_targets = build_team_check_targets(
        &project,
        resolve_servant_assets_dir(app).as_deref(),
        resolve_ce_assets_dir(app).as_deref(),
        server,
    )?;
    let mystic_code_name = config.mystic_code_id.and_then(|id| {
        crate::commands::catalog::get_mystic_codes(app.clone())
            .ok()?
            .into_iter()
            .find(|code| code.id == id)
            .map(|code| code.name)
    });
    let run_id = uuid::Uuid::new_v4();
    cn_battle_maintenance::bind_run(app, &config, &run_id.to_string())?;
    let run = Arc::new(BattleRunHandle::new(
        run_id,
        RunnerState::Starting,
        config.max_mission_runs,
    ));
    run.maintenance_active
        .store(maintenance_id.is_some(), Ordering::Release);
    let app = app.clone();
    let run_recorder = match BattleRunRecorder::start(&app, config.max_mission_runs, run_id) {
        Ok(recorder) => Some(recorder),
        Err(err) => {
            eprintln!("[battle-statistics] {err}");
            None
        }
    };

    app.state::<Mutex<RunnerHandle>>()
        .lock_or_recover()
        .replace_current(run.clone(), started_by_mcp);

    if started_by_mcp {
        let _ = app.emit("mcp-battle-started", config.max_mission_runs);
    }
    let debug_sidecar = app.state::<debug::DebugSidecar>().0.clone();
    std::thread::spawn(move || {
        let panic_app = app.clone();
        let panic_state = run.state.clone();
        let complete_app = app.clone();
        let complete_run = run.clone();
        crate::sync_util::run_isolated_worker(
            "battle-automation",
            move || {
                let work = || {
            let automation_lease = automation_lease;
            let _run_finish_guard = BattleRunFinishGuard {
                recorder: run_recorder.clone(),
                state: run.state.clone(),
            };
            let selected_quest = match selected_activity
                .as_ref()
                .map(|target| cn_activity_start::resolve(&app, target))
                .transpose()
            {
                Ok(quest) => quest,
                Err(error) => {
                    cn_battle_maintenance::discard_unentered_activity_start(&app, &config);
                    fail_automation_start(&app, &run.state, error);
                    return;
                }
            };
            if entry_preflight {
                *run.state.lock_or_recover() = RunnerState::Finished;
                return;
            }
            let Some(AutomationSession {
                adb: adb_dev,
                mut sidecar,
                mut input_size,
                mut frame_size,
            }) = prepare_automation_session(
                &app,
                server,
                selected_adb_serial,
                &automation_lease,
                &debug::DebugSidecar(debug_sidecar.clone()),
                &run.cancel,
                StartupFeedback {
                    scope: "runner",
                    progress: &|message| emit_automation_status(&app, &run.state, "", message),
                    failed: &|message| fail_automation_start(&app, &run.state, message),
                    cancelled: &|| stop_automation_start(&app, &run.state),
                },
                |sidecar| {
                    sidecar
                        .set_digit_recognition_mode(
                            debug_settings
                                .image_recognition_debug_mode
                                .as_sidecar_value(),
                        )
                        .map_err(|error| format!("配置图像识别调试模式失败: {error}"))?;
                    sidecar
                        .set_sequence_recognition_mode(
                            debug_settings
                                .sequence_recognition_debug_mode
                                .as_sidecar_value(),
                        )
                        .map_err(|error| format!("配置序列识别调试模式失败: {error}"))
                },
            )
            else {
                cn_battle_maintenance::discard_unentered_activity_start(&app, &config);
                return;
            };
            if let Some(quest) = selected_quest {
                let cancel = automation_lease.cancellation();
                let _link = crate::device_operation::CancellationLink::new(
                    Some(run.cancel.clone()),
                    cancel.clone(),
                );
                emit_automation_status(
                    &app,
                    &run.state,
                    "",
                    &format!("正在前往「{}」并核对入场费用…", quest.title),
                );
                let result = cn_activity_start::enter(
                    &app,
                    quest,
                    config.storm_pod_restock.as_ref().is_some_and(|s| s.enabled),
                    &mut sidecar,
                    &adb_dev,
                    cn_activity_start::EntrySession::Battle(input_size),
                    &cancel,
                )
                .and_then(|entry| {
                    let route = cn_activity_start::consume_route(&app, &entry)?;
                    config.activity_quest = None; // The verified route now owns all continuations.
                    cn_battle_maintenance::bind_initial_route(&app, &config, route.clone())?;
                    bond_route = Some(route);
                    Ok(entry.needs_restock())
                });
                match result {
                    Ok(true) => {
                        *run.state.lock_or_recover() = RunnerState::Finished;
                        return; // Drops Battle lease before existing replenishment continuation.
                    }
                    Ok(false) => {
                        // Activity navigation may have recovered the sidecar or fallen back to ADB
                        // after a dead stream. Re-verify/restore the live stream and battle CV
                        // settings before entering Runner::run without discarding the already-
                        // verified SupportSelect arrival if stream recovery fails.
                        let stream_ok = sidecar.is_healthy()
                            && sidecar
                                .stream_matches_device(adb_dev.serial(), adb_dev.display_id())
                            && sidecar.get_frame_jpeg(0.0).is_ok();
                        if !stream_ok {
                            let Some(jar) = resolve_scrcpy_jar(&app) else {
                                fail_automation_start(
                                    &app,
                                    &run.state,
                                    "已到达助战页，但缺少 scrcpy-server.jar 无法恢复战斗视频流".into(),
                                );
                                return;
                            };
                            if !sidecar.is_healthy() {
                                match spawn_configured_sidecar(&app, server) {
                                    Ok(fresh) => sidecar = fresh,
                                    Err(err) => {
                                        fail_automation_start(
                                            &app,
                                            &run.state,
                                            format!("已到达助战页，但战斗 CV 进程恢复失败: {err}"),
                                        );
                                        return;
                                    }
                                }
                            }
                            let restore = sidecar
                                .start_stream(&app, &adb_dev, &jar, Some(&run.cancel))
                                .map_err(|e| e.to_string())
                                .and_then(|(w, h)| {
                                    crate::commands::stream::validate_stream_resolution(
                                        &app,
                                        &mut sidecar,
                                        &adb_dev,
                                        (w, h),
                                    )?;
                                    sidecar
                                        .set_digit_recognition_mode(
                                            debug_settings
                                                .image_recognition_debug_mode
                                                .as_sidecar_value(),
                                        )
                                        .map_err(|e| format!("配置图像识别调试模式失败: {e}"))?;
                                    sidecar
                                        .set_sequence_recognition_mode(
                                            debug_settings
                                                .sequence_recognition_debug_mode
                                                .as_sidecar_value(),
                                        )
                                        .map_err(|e| format!("配置序列识别调试模式失败: {e}"))?;
                                    Ok((w, h))
                                });
                            match restore {
                                Ok(new_frame_size) => {
                                    frame_size = new_frame_size;
                                    input_size =
                                        input_size_for_taps(adb_dev.screen_size(), frame_size);
                                }
                                Err(err) => {
                                    if run.cancel.load(Ordering::Relaxed) {
                                        stop_automation_start(&app, &run.state);
                                    } else {
                                        fail_automation_start(
                                            &app,
                                            &run.state,
                                            format!("已到达所选关卡助战页，但恢复战斗视频流失败: {err}"),
                                        );
                                    }
                                    return;
                                }
                            }
                        }
                        emit_automation_status(
                            &app,
                            &run.state,
                            "",
                            "已到达所选关卡助战页，开始战斗流程",
                        );
                    }
                    Err(error) => {
                        cn_battle_maintenance::discard_unentered_activity_start(&app, &config);
                        if run.cancel.load(Ordering::Relaxed) {
                            stop_automation_start(&app, &run.state);
                        } else {
                            fail_automation_start(&app, &run.state, error);
                        }
                        return;
                    }
                }
            }
            let screen_size = Some(input_size);
            let frame_size = Some(frame_size);
            let assets_dir = resolve_servant_assets_dir(&app);
            let ce_assets_dir = resolve_ce_assets_dir(&app);
            let live_serial = adb_dev.serial().map(str::to_owned);
            let mut runner = Runner::new(
                adb_dev,
                sidecar,
                config,
                scenes,
                advanced_mode,
                advanced_scenes,
                app.clone(),
                run.state.clone(),
                run.cancel.clone(),
                run.stop_after_current.clone(),
                screen_size,
                frame_size,
                assets_dir,
                ce_assets_dir,
                mystic_code_item_templates,
                server,
                Some(debug_sidecar),
                run_recorder,
                run.progress.clone(),
                run.team_verification.clone(),
                team_check_targets,
                mystic_code_name,
                #[cfg(dev)]
                run_id,
            );
            if let Some(session) = attempt {
                let selection = app
                    .state::<Mutex<AdbDeviceSettings>>()
                    .lock_or_recover()
                    .clone();
                let generation =
                    app.state::<DeviceOperationCoordinator>().game_generation();
                if selection.selection_closing
                    || selection.selected_adb_serial != live_serial
                {
                    fail_automation_start(
                        &app,
                        &run.state,
                        crate::runner::checkpoint::UNPROVEN.into(),
                    );
                    return;
                }
                if let Err(message) = runner.attach_attempt(
                    session,
                    live_serial.as_deref(),
                    selection.selection_revision,
                    generation,
                ) {
                    fail_automation_start(&app, &run.state, message);
                    return;
                }
            }
            runner.set_bond_route(bond_route);
            runner.require_maintenance_start_page(maintenance_resume);
            runner.run();
                };
                work();
            },
            move |msg| {
                fail_automation_start(
                    &panic_app,
                    &panic_state,
                    format!("战斗线程发生内部异常，已安全停止：{msg}"),
                );
            },
        );
        crate::sync_util::run_isolated_worker(
            "battle-maintenance-complete",
            move || {
                cn_battle_maintenance::complete_run(
                    complete_app,
                    complete_run,
                    maintenance_id,
                    completion,
                );
            },
            |_| {},
        );
    });

    Ok(run_id.to_string())
}
