//! Battle startup transaction, including reservation, callbacks and finish guard scope.

use crate::sync_util::MutexExt;
use super::*;
use crate::commands::projects::ConfigExportEntry;
use crate::models::{Action, AdvancedAction};
use crate::runner::{advanced_turn_actions, uses_advanced_strategy_flow};

pub(super) fn resolve_effective_verify_skill_activation(
    chapter_clear: bool,
    settings: &RecognitionSettings,
) -> bool {
    chapter_clear || settings.verify_skill_activation
}

pub(super) fn apply_team_verification_setting(
    config: &mut RunConfig,
    recognition_settings: &RecognitionSettings,
) {
    config.skip_static_team_verification = recognition_settings.skip_team_verification;
}

// AP recovery policy does not cover command spells scripted as battle actions.
// Read the same normalized turns and active advanced branch as the battle starter.
pub(crate) fn check_scheduled_commands(snapshot: &ConfigExportEntry) -> Result<(), String> {
    let is_spell = |action: &Action| matches!(action, Action::CommandSpell { .. });
    let uses_spell = snapshot
        .battle_scenes
        .iter()
        .flat_map(|scene| &scene.turns)
        .any(|turn| turn.preparation_actions.iter().any(is_spell))
        || snapshot.advanced_battle_scenes.iter().any(|scene| {
            if uses_advanced_strategy_flow(scene) {
                scene.control_actions.iter().any(is_spell)
                    || (0..scene.turns.len().max(1)).any(|i| {
                        advanced_turn_actions(scene, i)
                            .is_some_and(|actions| actions.iter().any(is_spell))
                    })
            } else {
                scene
                    .rules
                    .iter()
                    .flat_map(|rule| &rule.actions)
                    .any(|action| matches!(action, AdvancedAction::CommandSpell { .. }))
            }
        });
    if uses_spell {
        return Err("队伍指令包含令咒，请移除令咒指令或更换队伍后重新启动调度".into());
    }
    Ok(())
}

pub(super) enum RunInstallation {
    Started,
    Stopped(Arc<BattleRunHandle>),
}

/// Called with the same RunnerHandle lock as both stop commands. Persisting a
/// new segment and replacing its handle must agree on which run owns the UI.
pub(super) fn install_run(
    handle: &mut RunnerHandle,
    previous: Option<Arc<BattleRunHandle>>,
    run: Arc<BattleRunHandle>,
    started_by_mcp: bool,
    persist: impl FnOnce() -> Result<(), String>,
) -> Result<RunInstallation, String> {
    if let Some(previous) = previous {
        if !Arc::ptr_eq(&handle.current, &previous) {
            return Err("续刷任务已变化".into());
        }
        if previous.cancel.load(Ordering::Acquire) {
            if apply_runner_lifecycle_event(&previous.state, RunnerLifecycleEvent::StopRequested) {
                return Ok(RunInstallation::Stopped(previous));
            }
            // A completed dreamfire segment must never issue a launch receipt for a cancelled run.
            return Err("任务已停止，未自动续刷".into());
        }
        if previous.stop_after_current.load(Ordering::Acquire) {
            run.stop_after_current.store(true, Ordering::Release);
        }
    }
    persist()?;
    handle.replace_current(run, started_by_mcp);
    Ok(RunInstallation::Started)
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
    start_battle_transaction(app, start, completion, route_token, attempt, None)
}

pub(super) fn start_battle_transaction(
    app: &crate::ProfileApp,
    start: BattleStart,
    completion: Option<BattleCompletion>,
    route_token: Option<String>,
    attempt: Option<crate::runner::checkpoint::AttemptSession>,
    manual_retry: Option<cn_battle_maintenance::ManualRetry<'_>>,
) -> Result<String, String> {
    let automation_lease = app
        .state::<DeviceOperationCoordinator>()
        .reserve(DeviceOperation::Automation(AutomationKind::Battle))?;

    let manual_desktop = matches!(start, BattleStart::Desktop(_)) && completion.is_none();
    let started_by_mcp = matches!(start, BattleStart::Mcp { .. });
    let mut chapter_owner = None;
    let (mut config, mut project, scenes, advanced_scenes) = match start {
        BattleStart::ChapterClear {
            mut config,
            project,
            owner,
        } => {
            cn_battle_maintenance::apply_formation(&mut config, &project);
            let scenes = crate::runner::sanitize_scenes_for_run_config(
                &config,
                load_battle_scenes(app.clone(), project.id.clone())?,
            );
            chapter_owner = owner;
            (config, *project, scenes, Vec::new())
        }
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
            let (scenes, advanced_scenes) = if let Some(scenes) = config.story_auto_scenes() {
                (scenes, Vec::new())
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
    config.inventory_enhance &= manual_desktop && !config.scheduler_zero_spend;
    let maintenance_resume = config.maintenance_id.is_some();
    let server = *app.state::<Mutex<Server>>().lock_or_recover();
    let mut selected_activity =
        cn_activity_start::selected(&config, route_token.as_deref(), server)?;
    // Before a maintenance task exists, so that a refusal leaves nothing behind.
    cn_activity_start::check_unsettled_entry(selected_activity.as_ref(), || {
        cn_activity::pending_scheduled_quest(app)
    })?;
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
        cn_bond_workflow::route_for_use(app, route_token.as_deref(), Some(&config))?
    };
    let refill_dialog = bond_route
        .as_mut()
        .is_some_and(|r| std::mem::take(&mut r.refill_dialog));
    let raid_preview = bond_route.take_if(|r| r.zero_pod_raid_preview());
    if let Some(preview) = raid_preview.as_ref() {
        selected_activity = Some(cn_activity_start::select_raid_preview(
            &mut config,
            preview,
            server,
        )?);
    }
    if bond_route.is_none() {
        if let Some(id) = config.maintenance_id.as_deref() {
            bond_route = cn_battle_maintenance::stored_route(app, id)?;
        }
    }
    if bond_route
        .as_ref()
        .is_some_and(cn_bond_workflow::BondRoute::is_raid)
    {
        config.use_storm_pod = false;
    }
    let entry_preflight = cn_battle_maintenance::preview_entry(&config, bond_route.as_ref())?;
    let selected_adb_serial = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    let advanced_mode = !config.story_auto_battle() && project.advanced_mode;
    let recognition_settings = effective_recognition_settings(
        *app.state::<Mutex<RecognitionSettings>>().lock_or_recover(),
        project.recognition_settings,
    );
    config.support_ce_threshold = recognition_settings.support_ce_threshold;
    config.support_ce_full_gate_threshold = recognition_settings.support_ce_full_gate_threshold;
    config.support_mlb_icon_threshold = recognition_settings.support_mlb_icon_threshold;
    config.support_bond_icon_threshold = recognition_settings.support_bond_icon_threshold;
    config.noble_phantasm_detection_mode = if config.story_auto_battle() {
        crate::commands::settings::NoblePhantasmDetectionMode::Card
    } else {
        recognition_settings.noble_phantasm_detection_mode
    };
    config.stop_on_bond_level_up = recognition_settings.stop_on_bond_level_up;
    config.stop_on_bond_max_level = recognition_settings.stop_on_bond_max_level;
    config.auto_capture_bond_level_up = recognition_settings.auto_capture_bond_level_up;
    config.verify_skill_activation =
        resolve_effective_verify_skill_activation(config.chapter_clear, &recognition_settings);
    apply_team_verification_setting(&mut config, &recognition_settings);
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
        !config.story_auto_battle() && project.prefer_higher_critical_chance;
    let mystic_code_item_templates = config
        .mystic_code_id
        .and_then(|id| {
            resolve_mystic_code_assets_dir(app).map(|dir| mystic_code_item_templates(&dir, id))
        })
        .unwrap_or_default();

    let previous = cn_battle_maintenance::prepare_run(
        app,
        &mut config,
        &mut project,
        bond_route.clone(),
        manual_retry.as_ref(),
    )?;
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
    let run = Arc::new(BattleRunHandle::new(
        run_id,
        RunnerState::Starting,
        config.max_mission_runs,
    ));
    let standalone = is_standalone_battle(&config, completion.as_ref());
    run.maintenance_active
        .store(maintenance_id.is_some(), Ordering::Release);
    if let Some(id) = maintenance_id.as_deref() {
        if let RunInstallation::Stopped(previous) = cn_battle_maintenance::bind_run(
            app,
            id,
            previous,
            manual_retry.as_ref(),
            run.clone(),
            started_by_mcp,
        )? {
            let previous_id = previous
                .team_verification
                .lock_or_recover()
                .run_id()
                .to_owned();
            emit_automation_status(app, &previous.state, "", "自动化已停止");
            drop(automation_lease);
            if let Some(done) = completion {
                done(app.clone(), previous);
            }
            return Ok(previous_id);
        }
    } else {
        app.state::<Mutex<RunnerHandle>>()
            .lock_or_recover()
            .replace_current(run.clone(), started_by_mcp);
    }
    let app = app.clone();
    let run_recorder = match BattleRunRecorder::start(&app, config.max_mission_runs, run_id) {
        Ok(recorder) => Some(recorder),
        Err(err) => {
            eprintln!("[battle-statistics] {err}");
            None
        }
    };

    if started_by_mcp {
        let _ = app.emit("mcp-battle-started", config.max_mission_runs);
    }
    let debug_sidecar = app.state::<debug::DebugSidecar>().0.clone();
    std::thread::spawn(move || {
        let panic_app = app.clone();
        let panic_state = run.state.clone();
        let complete_app = app.clone();
        let complete_run = run.clone();
        let mut entry_handoff = false;
        crate::sync_util::run_isolated_worker(
            "battle-automation",
            || {
                let work = || {
            let automation_lease = automation_lease;
            let _run_finish_guard = BattleRunFinishGuard {
                recorder: run_recorder.clone(),
                state: run.state.clone(),
            };
            let selected_quest = match selected_activity
                .as_ref()
                .map(|target| {
                    let quest = cn_activity_start::resolve(&app, target)?;
                    if let Some(preview) = raid_preview.as_ref() {
                        cn_activity_start::check_raid_preview(preview, &quest)?;
                    }
                    Ok::<_, String>(quest)
                })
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
                entry_handoff = true;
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
                if let Some(preview) = raid_preview.as_ref() {
                    let valid = cn_bond_workflow::get_pending_bond_route(app.clone())
                        .is_ok_and(|r| r.is_some_and(|r| r.token == preview.token
                            && cn_activity_start::check_raid_preview(&r, &quest).is_ok()));
                    if !valid {
                        cn_battle_maintenance::discard_unentered_activity_start(&app, &config);
                        fail_automation_start(&app, &run.state, "柱子战预览或设备已变化，请重新核对关卡".into());
                        return;
                    }
                }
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
                let result: Result<cn_activity_start::EntryResult, String> = (|| {
                    // A submitted ingress may only observe arrival, never navigate the map.
                    if quest.kind == "raid" && !cn_activity::has_pending_ingress(&app)? {
                        let zero_spend = config.scheduler_zero_spend;
                        let allow_ap_dismiss = !zero_spend && !config.ap_recovery_items.is_empty();
                        cn_activity::locate_raid_in_battle_session(
                            &app, &quest, &mut sidecar, &adb_dev, &cancel,
                            allow_ap_dismiss, zero_spend,
                        )?;
                    }
                    let free_quest = quest.kind == "free";
                    let entry = if free_quest {
                        cn_activity_start::enter_free(
                            &app,
                            quest,
                            &mut sidecar,
                            &adb_dev,
                            &cancel,
                            !config.scheduler_zero_spend,
                        )?
                    } else { cn_activity_start::enter(
                        &app,
                        quest,
                        config.storm_pod_restock.as_ref().is_some_and(|s| s.enabled),
                        &mut sidecar,
                        &adb_dev,
                        cn_activity_start::EntrySession::Battle {
                            input_size,
                            allow_ap_recovery_handoff: !config.scheduler_zero_spend,
                            allow_inventory_enhance: config.inventory_enhance && config.maintenance_id.is_some()
                                && !config.scheduler_zero_spend,
                        },
                        &cancel,
                    )? };
                    let route = cn_activity_start::consume_route(&app, &entry, free_quest)?;
                    if route.is_raid() {
                        config.use_storm_pod = false;
                    }
                    config.activity_quest = None; // The verified route now owns all continuations.
                    cn_battle_maintenance::bind_initial_route(&app, &config, route.clone(),entry.inventory_full())?;
                    bond_route = Some(route);
                    Ok(entry)
                })();
                match result {
                    Ok(cn_activity_start::EntryResult::Restock(_) | cn_activity_start::EntryResult::InventoryFull(_)) => {
                        entry_handoff = true;
                        *run.state.lock_or_recover() = RunnerState::Finished;
                        return; // Drops Battle lease before existing replenishment continuation.
                    }
                    Ok(cn_activity_start::EntryResult::Arrived(arrival)) => {
                        // Activity navigation may have recovered the sidecar or fallen back to ADB
                        // after a dead stream. Re-verify/restore the live stream and battle CV
                        // settings before entering Runner::run without discarding the already-
                        // verified activity route if stream recovery fails.
                        let stream_ok = sidecar.is_healthy()
                            && sidecar
                                .stream_matches_device(adb_dev.serial(), adb_dev.display_id())
                            && sidecar.get_frame_jpeg(0.0).is_ok();
                        if !stream_ok {
                            let Some(jar) = resolve_scrcpy_jar(&app) else {
                                fail_automation_start(
                                    &app,
                                    &run.state,
                                    format!("{}。缺少 scrcpy-server.jar，无法恢复战斗视频流", arrival.message),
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
                                            format!("{}。战斗 CV 进程恢复失败: {err}", arrival.message),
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
                                            format!("{}。恢复战斗视频流失败: {err}", arrival.message),
                                        );
                                    }
                                    return;
                                }
                            }
                        }
                        emit_automation_status(&app, &run.state, "", &arrival.message);
                    }
                    Err(error) => {
                        cn_battle_maintenance::discard_unentered_activity_start(&app, &config);
                        if error == cn_activity::RAID_DEPLETED {
                            run.progress.lock_or_recover().raid_depleted = true;
                            *run.state.lock_or_recover() = RunnerState::Finished;
                            emit_automation_status(&app, &run.state, "RaidMap", cn_activity::RAID_DEPLETED);
                        } else if run.cancel.load(Ordering::Relaxed) {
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
            runner.chapter_rotation = chapter_owner;
            runner.set_bond_route(bond_route);
            runner.require_maintenance_start_page(maintenance_resume, refill_dialog);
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
                let outcome = cn_battle_maintenance::complete_run(
                    complete_app.clone(),
                    complete_run.clone(),
                    maintenance_id,
                    completion,
                );
                notify_battle_end(&complete_run, outcome, entry_handoff, standalone, |event, title, message| {
                    crate::webhook::notify_async(&complete_app, event, title, message)
                });
                if entry_handoff {
                    let handle = complete_app.state::<Mutex<RunnerHandle>>();
                    let handle = handle.lock_or_recover();
                    if finish_unclaimed_entry(&handle.current, &complete_run) {
                        emit_automation_status(
                            &complete_app,
                            &complete_run.state,
                            "",
                            "自动化已停止",
                        );
                    }
                }
            },
            |_| {},
        );
    });

    Ok(run_id.to_string())
}

fn is_standalone_battle(config: &RunConfig, completion: Option<&BattleCompletion>) -> bool {
    completion.is_none() && !config.chapter_clear && !config.scheduler_zero_spend
}

pub(crate) enum MaintenanceCompletionOutcome {
    NotManaged,
    RecordUnavailable {
        message: String,
    },
    HandedOff,
    Finished {
        completed_runs: u32,
    },
    Failed {
        completed_runs: u32,
        message: String,
    },
    Cancelled,
}

fn notify_battle_end(
    run: &BattleRunHandle,
    outcome: MaintenanceCompletionOutcome,
    entry_handoff: bool,
    standalone: bool,
    send: impl FnOnce(&'static str, &'static str, String),
) {
    if standalone || run.progress.lock_or_recover().raid_depleted {
        if let Some((event, title, message)) = battle_end_notification(run, outcome, entry_handoff)
        {
            send(event, title, message);
        }
    }
}

fn battle_end_notification(
    run: &BattleRunHandle,
    outcome: MaintenanceCompletionOutcome,
    entry_handoff: bool,
) -> Option<(&'static str, &'static str, String)> {
    use MaintenanceCompletionOutcome::*;
    if run.progress.lock_or_recover().raid_depleted {
        return Some((
            "battle_completed",
            "柱子战已安全停止",
            cn_activity::RAID_DEPLETED.into(),
        ));
    }
    match outcome {
        HandedOff | Cancelled => None,
        RecordUnavailable { message } => {
            if run.cancel.load(Ordering::Acquire) || run.stop_after_current.load(Ordering::Acquire)
            {
                return None;
            }
            Some((
                "battle_error",
                "编队战斗异常停止",
                crate::webhook::error_summary(&message).into(),
            ))
        }
        Failed {
            completed_runs,
            message,
        } => battle_notification(run, &RunnerState::Error { message }, completed_runs),
        Finished { completed_runs } => {
            battle_notification(run, &RunnerState::Finished, completed_runs)
        }
        // A pre-entry Finished marker has no victory or successor of its own.
        NotManaged if entry_handoff => None,
        NotManaged => {
            let state = run.state.lock_or_recover().clone();
            let completed = run.progress.lock_or_recover().completed_runs;
            battle_notification(run, &state, completed)
        }
    }
}

fn battle_notification(
    run: &BattleRunHandle,
    state: &RunnerState,
    completed: u32,
) -> Option<(&'static str, &'static str, String)> {
    if run.cancel.load(Ordering::Relaxed) || run.stop_after_current.load(Ordering::Relaxed) {
        return None;
    }
    match state {
        RunnerState::Error { message } => Some((
            "battle_error",
            "编队战斗异常停止",
            format!(
                "{}；原因：{}",
                match completed {
                    0 => "没有记录到已完成的场次".to_owned(),
                    _ => format!("已完成 {completed} 场"),
                },
                crate::webhook::error_summary(message)
            ),
        )),
        RunnerState::Finished => {
            let reason = run.progress.lock_or_recover().stop_reason;
            Some(match (reason, completed) {
                (Some(reason), 0) => (
                    "battle_stopped",
                    "编队战斗未开始",
                    format!("一场未打；原因：{reason}"),
                ),
                (Some(reason), _) => (
                    "battle_stopped",
                    "编队战斗已停止",
                    format!("已完成 {completed} 场；原因：{reason}"),
                ),
                (None, 0) => (
                    "battle_stopped",
                    "编队战斗已结束",
                    "没有记录到已完成的场次，请在本机核对游戏画面".into(),
                ),
                (None, _) => (
                    "battle_completed",
                    "编队战斗已完成",
                    format!("累计完成 {completed} 场战斗"),
                ),
            })
        }
        _ => None,
    }
}

#[test]
fn raid_depletion_notifies_even_when_maintenance_or_stop_would_suppress_completion() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Finished, Some(1));
    run.progress.lock_or_recover().completed_runs = 1;
    run.progress.lock_or_recover().raid_depleted = true;
    run.stop_after_current.store(true, Ordering::Release);
    for standalone in [true, false] {
        let mut notices = vec![];
        notify_battle_end(
            &run,
            MaintenanceCompletionOutcome::Cancelled,
            false,
            standalone,
            |event, title, message| {
                notices.push((event, title, message));
            },
        );
        assert_eq!(notices.len(), 1);
        let (event, title, message) = &notices[0];
        assert_eq!(*event, "battle_completed");
        assert!(title.contains("柱子战") && message.contains("决断战") && message.contains("切换"));
    }
    run.progress.lock_or_recover().raid_depleted = false;
    notify_battle_end(
        &run,
        MaintenanceCompletionOutcome::NotManaged,
        false,
        false,
        |_, _, _| panic!("ordinary scheduled completion"),
    );
}

#[test]
fn entry_restock_notifies_only_on_failure_and_reports_cumulative_wins() {
    use MaintenanceCompletionOutcome::*;
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Finished, Some(4));
    let failed = Failed {
        completed_runs: 2,
        message: "识别超时".into(),
    };
    assert_eq!(
        battle_end_notification(&run, failed, true).unwrap(),
        (
            "battle_error",
            "编队战斗异常停止",
            "已完成 2 场；原因：识别超时".into()
        )
    );
    let unreadable = || RecordUnavailable {
        message: "读取补给任务记录失败：/Volumes/My Drive/battle-maintenance.json".into(),
    };
    let notice = battle_end_notification(&run, unreadable(), true).unwrap();
    assert_eq!(notice.0, "battle_error");
    assert_eq!(notice.2, "无法读取补给任务记录，请在本机核对补给进度");
    let stopped = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Finished, Some(4));
    stopped.stop_after_current.store(true, Ordering::Release);
    assert!(battle_end_notification(&stopped, unreadable(), true).is_none());
    for outcome in [Cancelled, HandedOff, NotManaged] {
        assert!(battle_end_notification(&run, outcome, true).is_none());
    }
    let done = battle_end_notification(&run, Finished { completed_runs: 4 }, false).unwrap();
    assert_eq!(done.2, "累计完成 4 场战斗");
    for error in [
        "所选 ADB 设备不在线：R5CR12345678",
        "adb -s XYZ device offline",
        "device disconnected",
    ] {
        assert_eq!(
            crate::webhook::error_summary(error),
            "ADB 设备连接异常或已断开，请检查设备连接后重试"
        );
    }
    assert_eq!(
        crate::webhook::error_summary("sidecar failed /Users/alice"),
        "识别服务异常，请检查识别服务后重试"
    );
}

#[test]
fn finishing_early_reports_the_reason_and_never_claims_completion() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Finished, Some(100));
    let notice = |completed| battle_notification(&run, &RunnerState::Finished, completed).unwrap();
    assert_eq!(
        notice(0),
        (
            "battle_stopped",
            "编队战斗已结束",
            "没有记录到已完成的场次，请在本机核对游戏画面".into()
        )
    );
    run.progress.lock_or_recover().stop_reason = Some("所有已配置苹果数量不足");
    for (completed, title, message) in [
        (0, "编队战斗未开始", "一场未打；原因：所有已配置苹果数量不足"),
        (
            40,
            "编队战斗已停止",
            "已完成 40 场；原因：所有已配置苹果数量不足",
        ),
    ] {
        assert_eq!(notice(completed), ("battle_stopped", title, message.into()));
    }
}

#[test]
fn battle_webhooks_belong_to_the_outer_workflow() {
    let project = crate::commands::projects::new_project("test".into(), false, Default::default());
    let mut config = RunConfig::from_project(&project);
    assert!(is_standalone_battle(&config, None));
    let completion: BattleCompletion = Box::new(|_, _| {});
    assert!(!is_standalone_battle(&config, Some(&completion)));
    config.chapter_clear = true;
    assert!(!is_standalone_battle(&config, None));
    config.chapter_clear = false;
    config.scheduler_zero_spend = true;
    assert!(!is_standalone_battle(&config, None));
}

#[test]
fn standalone_battle_webhooks_ignore_intermediate_states_and_manual_stops() {
    let run = BattleRunHandle::new(uuid::Uuid::nil(), RunnerState::Running, Some(4));
    let error = RunnerState::Error {
        message: "识别失败".into(),
    };
    let finished = RunnerState::Finished;
    assert_eq!(
        battle_notification(&run, &error, 3).unwrap(),
        (
            "battle_error",
            "编队战斗异常停止",
            "已完成 3 场；原因：识别失败".into()
        )
    );
    assert_eq!(
        battle_notification(&run, &finished, 4).unwrap(),
        (
            "battle_completed",
            "编队战斗已完成",
            "累计完成 4 场战斗".into()
        )
    );
    for state in [
        RunnerState::Starting,
        RunnerState::Running,
        RunnerState::Paused,
        RunnerState::Idle,
    ] {
        assert!(battle_notification(&run, &state, 0).is_none());
    }
    for stop in [&run.cancel, &run.stop_after_current] {
        stop.store(true, Ordering::Relaxed);
        assert!(battle_notification(&run, &error, 3).is_none());
        assert!(battle_notification(&run, &finished, 4).is_none());
        stop.store(false, Ordering::Relaxed);
    }
}

// A stop between releasing the Battle lease and maintenance's check_run
// leaves the synthetic Finished marker without a successor or status event.
fn finish_unclaimed_entry(current: &Arc<BattleRunHandle>, entry: &Arc<BattleRunHandle>) -> bool {
    if !Arc::ptr_eq(current, entry) {
        return false;
    }
    let mut state = entry.state.lock_or_recover();
    if *state != RunnerState::Finished {
        return false;
    }
    *state = RunnerState::Idle;
    true
}

#[cfg(test)]
#[test]
fn cancelled_restock_handoff_only_releases_the_unclaimed_entry() {
    let entry = Arc::new(BattleRunHandle::new(
        uuid::Uuid::nil(),
        RunnerState::Finished,
        None,
    ));
    let next = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Starting,
        None,
    ));
    entry.cancel.store(true, Ordering::Relaxed);
    assert!(!finish_unclaimed_entry(&next, &entry));
    assert_eq!(*next.state.lock_or_recover(), RunnerState::Starting);
    assert!(finish_unclaimed_entry(&entry, &entry));
    assert_eq!(entry.state.lock_or_recover().status(), "idle");
    assert!(!finish_unclaimed_entry(&entry, &entry));
    assert!(!finish_unclaimed_entry(&next, &next));
}

#[cfg(test)]
#[test]
fn stop_between_restock_binding_and_installation_keeps_previous_idle_and_never_starts() {
    let mut handle = RunnerHandle::new_idle();
    let prior = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Starting,
        Some(2),
    ));
    prior.maintenance_active.store(true, Ordering::Release);
    handle.replace_current(prior.clone(), false);
    let handle = Mutex::new(handle);
    let expected = handle.lock_or_recover().current.clone();
    let next = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Starting,
        Some(2),
    ));
    handle
        .lock_or_recover()
        .current
        .cancel
        .store(true, Ordering::Release);
    let result = install_run(
        &mut handle.lock_or_recover(),
        Some(expected),
        next,
        false,
        || panic!("must not persist the id of a cancelled continuation"),
    )
    .unwrap();
    let RunInstallation::Stopped(stopped) = result else {
        panic!("launched a cancelled battle")
    };
    assert!(Arc::ptr_eq(&handle.lock_or_recover().current, &prior));
    assert!(Arc::ptr_eq(&stopped, &prior));
    assert_eq!(stopped.state.lock_or_recover().status(), "idle");
}

#[cfg(test)]
#[test]
fn restock_install_transfers_stop_after_current_only_from_the_expected_run() {
    let mut handle = RunnerHandle::new_idle();
    let prior = handle.current.clone();
    *prior.state.lock_or_recover() = RunnerState::Starting;
    prior.maintenance_active.store(true, Ordering::Release);
    let next = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Starting,
        Some(2),
    ));
    prior.stop_after_current.store(true, Ordering::Release);
    assert!(matches!(
        install_run(
            &mut handle,
            Some(prior.clone()),
            next.clone(),
            false,
            || Ok(())
        )
        .unwrap(),
        RunInstallation::Started
    ));
    assert!(handle.current.stop_after_current.load(Ordering::Acquire));
    let stale = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Starting,
        Some(2),
    ));
    assert!(
        install_run(&mut handle, Some(prior), stale, false, || panic!(
            "stale run"
        ))
        .is_err()
    );
    assert!(Arc::ptr_eq(&handle.current, &next));
}

#[cfg(test)]
#[test]
fn cancelled_finished_maintenance_segment_cannot_report_a_successful_relaunch() {
    let mut handle = RunnerHandle::new_idle();
    let prior = handle.current.clone();
    *prior.state.lock_or_recover() = RunnerState::Finished;
    prior.maintenance_active.store(true, Ordering::Release);
    prior.cancel.store(true, Ordering::Release);
    let next = Arc::new(BattleRunHandle::new(
        uuid::Uuid::new_v4(),
        RunnerState::Starting,
        Some(2),
    ));
    let result = install_run(&mut handle, Some(prior.clone()), next, false, || {
        panic!("cancelled continuation must not be recorded")
    });
    assert!(result.is_err());
    assert!(Arc::ptr_eq(&handle.current, &prior));
    assert_eq!(*prior.state.lock_or_recover(), RunnerState::Finished);
}
