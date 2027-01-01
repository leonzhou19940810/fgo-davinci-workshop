mod adb;
mod automation_error;
mod battle_statistics;
mod bond_team_autofill;
mod commands;
mod craft_essence_enhancement_runner;
mod device_operation;
mod enhancement_runner;
mod formation_share;
mod mcp;
mod friend_point_summon_runner;
mod models;
mod operation_log;
mod packet_capture;
mod chaldea_account;
mod paths;
mod platform;
mod profiles;
#[cfg(test)]
mod property_invariants;
mod recognition_diagnostics;
mod runner;
mod scheduler;
mod screen;
mod server;
mod storage;
pub(crate) mod sync_util;
#[cfg(any(dev, test))]
mod telemetry;
mod touch;
mod webhook;

#[cfg(test)]
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::fs;
#[cfg(test)]
use std::io::Write;
#[cfg(test)]
use std::path::PathBuf;
use tauri::Manager;
pub(crate) use profiles::runtime::{ProfileApp, ProfileState};

pub use models::*;
pub use server::{
    stream_meets_minimum_resolution, stream_resolution_error, Server, STREAM_BIT_RATE,
    STREAM_MAX_FPS, STREAM_MAX_SIZE,
};

pub(crate) use commands::assets::*;
pub(crate) use commands::catalog::*;
#[cfg(test)]
pub(crate) use commands::projects::*;
pub(crate) use commands::runtime::*;
pub(crate) use commands::settings::*;
pub(crate) use paths::*;

// ---------------------------------------------------------------------------
// mash-cv runtime management
// ---------------------------------------------------------------------------

pub fn run() {
    let requested_profile = match profiles::windows::startup_profile_arg(std::env::args_os().skip(1)) {
        Ok(profile) => profile,
        Err(error) => {
            eprintln!("[profile] {error}");
            return;
        }
    };
    let auto_resume_chapter_clear = std::env::args_os().any(|arg| arg == "--resume-chapter-clear");
    #[cfg(dev)]
    let mut telemetry = telemetry::init();

    platform::with_notifications(tauri::Builder::default())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .on_page_load(|webview, payload| {
            // Capture disk history only. Do not activate workflow stores before readiness.
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Started)
                && profiles::windows::is_account_window(webview.label())
            {
                if let Ok(profile) = ProfileApp::for_window(webview.app_handle(), webview.label()) {
                    webview
                        .app_handle()
                        .state::<commands::automation::WorkflowDockDismissalStore>()
                        .seed_workflow_dock(profile.data_root());
                }
            }
        })
        .setup(move |app| {
            let data_root = paths::app_data_dir(app.handle());
            sync_util::install_global_panic_hook(data_root.clone());
            let report_open_error = |error| {
                let handle = app.handle().clone();
                profiles::windows::report_open_error(app.handle(), error, move |_| handle.exit(1));
            };
            let instance = match profiles::instance::claim_application(&data_root, requested_profile)
            {
                Ok(Some(instance)) => instance,
                Ok(None) => {
                    app.handle().exit(0);
                    return Ok(());
                }
                Err(error) => {
                    report_open_error(error);
                    return Ok(());
                }
            };
            app.manage(commands::assets::ExternalImageGrants::default());
            app.manage(std::sync::Arc::new(commands::resource_storage::ResourceRoot::load(&data_root)));
            // Runtime archives may be the only verified recovery source for a
            // legacy or modified installation. Only its installer reclaims them.
            let reclaimed_total = if paths::effective_resource_root(app.handle()) == data_root {
                commands::resource_storage::writable_tree(app.handle(), "assets")
                    .map(|root| commands::download_util::cleanup_installed_asset_downloads(&root))
                    .unwrap_or(0)
            } else { 0 };
            if reclaimed_total > 0 {
                eprintln!(
                    "[startup] reclaimed {:.1} MB of already-installed download archives",
                    reclaimed_total as f64 / (1024.0 * 1024.0)
                );
            }
            let (profiles, migration) = match profiles::prepare_startup(&data_root) {
                Ok(startup) => startup,
                Err(error) => {
                    report_open_error(error);
                    return Ok(());
                }
            };
            app.manage(commands::quest_guide::QuestGuideCache::default());
            app.manage(commands::ap_notices::NoticeCache::default());
            app.manage(commands::settings::UpdatePreferencesStore::new(&data_root));
            app.manage(profiles);
            app.manage(migration);
            app.manage(device_operation::GameOperationGeneration::default());
            app.manage(commands::automation::LegacyBondTicketSuspects::default());
            app.manage(commands::automation::WorkflowDockDismissalStore::default());
            app.manage(profiles::windows::ProfileWindows::default());
            commands::catalog::initialize_catalogs(app.handle());
            tauri::async_runtime::spawn(commands::ap_notices::check_daily(app.handle().clone()));
            platform::configure_app_menu(app)?;
            if let Err(error) = refresh_asset_protocol_scope(app.handle()) {
                tracing::warn!("启动时无法授权资源图片目录：{error}");
            }
            if let Err(error) = profiles::windows::open_requested(app.handle(), requested_profile) {
                if requested_profile.is_some() {
                    report_open_error(error);
                    return Ok(());
                }
                if let Err(error) = profiles::recovery::show(app.handle(), error) {
                    report_open_error(error);
                    return Ok(());
                }
            }
            profiles::instance::watch_application(app.handle(), instance, data_root);
            if auto_resume_chapter_clear {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
                    let focused = handle
                        .state::<profiles::windows::ProfileWindows>()
                        .focused(&handle);
                    if let Some(profile_app) = focused {
                        if let Err(error) = handle
                            .state::<commands::automation::WorkflowDockDismissalStore>()
                            .seed_workflow_dock(profile_app.data_root())
                            .await
                        {
                            eprintln!("[workflow-dock] {error}");
                        }
                        match commands::automation::get_cn_chapter_clear_workflow(profile_app.clone()) {
                            Ok(Some(wf))
                                if wf.mode != commands::automation::ChapterClearMode::StoryPush
                                    && matches!(wf.stage, commands::automation::ChapterClearStage::Paused | commands::automation::ChapterClearStage::Interrupted) =>
                            {
                                eprintln!(
                                    "[startup] auto-resuming chapter-clear workflow {} (stage={:?})",
                                    wf.id, wf.stage
                                );
                                if let Err(err) = commands::automation::resume_cn_chapter_clear_workflow(
                                    profile_app,
                                    wf.id,
                                    None,
                                ) {
                                    eprintln!("[startup] auto-resume failed: {err}");
                                }
                            }
                            Ok(Some(wf)) => eprintln!(
                                "[startup] chapter-clear workflow {} does not need recovery",
                                wf.id
                            ),
                            Ok(None) => eprintln!("[startup] no saved chapter-clear workflow to resume"),
                            Err(err) => eprintln!("[startup] read chapter-clear workflow failed: {err}"),
                        }
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            profiles::list_profiles,
            profiles::create_profile,
            profiles::rename_profile,
            profiles::windows::delete_profile,
            profiles::windows::current_profile,
            profiles::windows::open_profile,
            profiles::recovery::get_startup_profile_recovery,
            profiles::windows::open_debug_canvas,
            profiles::shared_resources::begin_application_update,
            profiles::shared_resources::finish_application_update,
            profiles::debug_preferences::load_debug_page_preferences,
            profiles::debug_preferences::save_debug_page_preferences,
            commands::quest_guide::search_cn_quests,
            commands::quest_guide::get_cn_activity_quests,
            commands::quest_guide::get_cn_free_quest,
            commands::quest_guide::search_cn_free_quests,
            commands::quest_guide::resolve_cn_activity_quest_rollover,
            commands::quest_guide::get_cn_chapter_map,
            commands::quest_guide::list_cn_free_chapters,
            commands::quest_guide::get_cn_chapter_clear_plan,
            commands::quest_guide::get_cn_zero_ap_queue_preset,
            commands::quest_guide::list_cn_free_queue_presets,
            commands::quest_guide::list_cn_main_story_chapters,
            commands::quest_guide::get_cn_main_story_plan,
            commands::automation::start_cn_main_story_push_workflow,
            commands::quest_guide::list_cn_main_interludes,
            commands::quest_guide::get_cn_main_interlude_plan,
            commands::quest_guide::get_cn_quest_battle_intel,
            commands::automation::probe_cn_chapter_quest,
            commands::automation::get_cn_chapter_clear_workflow,
            commands::automation::start_cn_chapter_clear_workflow,
            commands::automation::start_cn_chapter_clear_queue_workflow,
            commands::automation::retry_skipped_cn_chapter_clear_workflow,
            commands::automation::start_cn_story_list_workflow,
            commands::automation::start_cn_story_chapter_workflow,
            commands::automation::resume_cn_chapter_clear_workflow,
            commands::automation::confirm_unread_ap_once,
            commands::automation::continue_cn_chapter_clear_without_rotation,
            commands::automation::skip_current_cn_chapter_clear_quest,
            commands::automation::skip_current_cn_chapter_clear_chapter,
            commands::automation::retreat_and_retry_cn_chapter_clear_quest,
            commands::automation::stop_cn_chapter_clear_workflow,
            commands::automation::open_cn_servant_enhancement,
            commands::automation::open_cn_bond_limit,
            commands::automation::get_cn_bond_workflow,
            commands::automation::get_pending_bond_route,
            commands::automation::get_cn_battle_maintenance,
            commands::automation::retry_cn_battle_maintenance,
            commands::automation::cancel_cn_battle_maintenance,
            commands::automation::acknowledge_cn_inventory_batch,
            commands::automation::prepare_cn_activity_quest,
            commands::automation::enter_cn_activity_quest,
            commands::automation::prepare_cn_bond_workflow,
            commands::automation::apply_cn_bond_workflow,
            commands::automation::resume_cn_bond_workflow,
            commands::automation::cancel_cn_bond_workflow,
            commands::automation::read_cn_servant_level,
            commands::automation::read_cn_ember_stock,
            commands::automation::get_cn_active_workflows,
            commands::automation::dismiss_cn_workflow_dock_items,
            scheduler::get_webhook_url,
            scheduler::set_webhook_url,
            scheduler::test_webhook_notification,
            scheduler::get_cn_scheduler_snapshot,
            scheduler::start_cn_scheduler,
            scheduler::stop_cn_scheduler,
            scheduler::draft_cn_scheduler_pod_target,
            scheduler::update_cn_scheduler_task,
            scheduler::update_cn_scheduler_policy,
            scheduler::run_cn_scheduler_task_now,
            scheduler::probe_cn_terminal_hud,
            commands::automation::get_cn_ember_workflow,
            commands::automation::start_cn_ember_workflow,
            commands::automation::approve_cn_ember_workflow,
            commands::automation::stop_cn_ember_workflow,
            commands::automation::get_cn_servant_feed,
            commands::automation::update_cn_servant_feed,
            commands::automation::start_cn_servant_feed,
            commands::automation::stop_cn_servant_feed,
            commands::automation::acknowledge_cn_servant_feed,
            commands::automation::capture_cn_ember_target,
            commands::automation::list_cn_enhancement_choices,
            commands::automation::pick_cn_ember_target,
            commands::automation::prepare_cn_ember_batch,
            commands::automation::apply_cn_ember_batch,
            commands::automation::locate_cn_chapter_quest,
            commands::automation::enter_cn_chapter_quest,
            commands::automation::locate_cn_ember_quest,
            commands::automation::locate_cn_ember_for_class,
            commands::automation::enter_cn_ember_quest,
            commands::automation::plan_cn_embers,
            commands::ap_notices::get_cn_ap_notices,
            commands::settings::check_application_update,
            commands::settings::is_application_update_superseded,
            commands::settings::mark_application_update_installed,
            mcp::get_mcp_server_status,
            mcp::start_mcp_server,
            mcp::set_mcp_battle_permission,
            mcp::stop_mcp_server,
            mcp::copy_mcp_client_config,
            commands::packet_capture::install_capture_certificate,
            commands::packet_capture::configure_packet_capture,
            commands::packet_capture::start_packet_capture,
            commands::packet_capture::pick_manual_capture_file,
            commands::packet_capture::import_manual_capture_file,
            commands::packet_capture::import_manual_capture_text,
            commands::packet_capture::sync_chaldea,
            commands::packet_capture::get_chaldea_workspace,
            commands::packet_capture::get_account_resource_counts,
            commands::packet_capture::year_review::get_year_review,
            commands::packet_capture::year_review::save_year_review,
            commands::packet_capture::cancel_chaldea_sync,
            commands::packet_capture::get_packet_capture_authorization,
            commands::packet_capture::submit_packet_capture_api_key,
            commands::packet_capture::setup_packet_capture,
            commands::packet_capture::get_packet_capture_apps,
            commands::packet_capture::select_packet_capture_app,
            commands::packet_capture::get_packet_capture_workspace,
            commands::packet_capture::list_team_autofill_sources,
            commands::projects::bond_calculator::get_bond_calculator_presets,
            commands::projects::bond_calculator::calculate_bond_plan,
            commands::projects::bond_calculator::suggest_bond_rotation_candidates,
            commands::projects::bond_calculator::apply_suggested_bond_rotation_candidates,
            commands::projects::autofill::preview_team_autofill,
            commands::projects::autofill::apply_team_autofill,
            commands::packet_capture::select_packet_capture_record,
            commands::packet_capture::delete_packet_capture_record,
            commands::packet_capture::copy_packet_capture_response,
            commands::packet_capture::export_packet_capture_response,
            commands::packet_capture::stop_packet_capture,
            commands::window_chrome::get_window_chrome,
            commands::window_chrome::window_chrome_action,
            commands::catalog::get_servants,
            commands::catalog::get_craft_essences,
            commands::catalog::get_bond_targets,
            commands::catalog::get_team_bond_bonuses,
            commands::catalog::get_craft_essence_picker_data,
            commands::catalog::get_mystic_codes,
            commands::catalog::get_servant_skill_selection,
            commands::catalog::get_servant_skill_targeting,
            commands::assets::get_self_check_status,
            commands::assets::get_asset_bundle_status,
            commands::assets::pick_asset_bundle,
            commands::assets::import_asset_bundle,
            commands::assets::download_asset_bundles,
            commands::assets::cancel_asset_operation,
            commands::assets::cancel_resource_downloads,
            commands::resource_storage::get_resource_storage_info,
            commands::resource_storage::set_resource_storage_root,
            commands::runtime::get_runtime_status,
            commands::runtime::pick_runtime_bundle,
            commands::runtime::import_runtime_bundle,
            commands::runtime::download_runtime_bundles,
            commands::catalog::get_servant_portrait_path,
            commands::catalog::get_servant_face_path,
            commands::catalog::get_craft_essence_card_path,
            commands::catalog::get_skill_icon_paths,
            commands::catalog::get_append_skill_icon_paths,
            commands::catalog::get_command_spell_icon_paths,
            commands::catalog::get_attack_card_icon_paths,
            commands::catalog::get_command_codes,
            commands::catalog::get_template_asset_path,
            commands::catalog::list_servant_portraits,
            commands::catalog::save_servant_portrait_selection,
            commands::projects::load_command_editor,
            commands::projects::mutate_command_editor,
            commands::projects::list_exportable_configs,
            commands::projects::export_configs,
            commands::projects::pick_config_import_file,
            commands::projects::preview_config_import,
            commands::projects::import_configurations,
            commands::projects::create_formation_share,
            commands::projects::preview_formation_share,
            commands::projects::import_formation_share,
            commands::projects::discard_formation_share_preview,
            commands::projects::list_projects,
            commands::projects::ensure_default_project,
            commands::projects::get_project_catalog,
            commands::projects::create_project_group,
            commands::projects::rename_project_group,
            commands::projects::delete_project_group,
            commands::projects::move_project_to_group,
            commands::projects::reorder_project_groups,
            commands::projects::reorder_projects_in_group,
            commands::projects::get_grand_class_definitions,
            commands::projects::get_active_project_id,
            commands::projects::get_home_master_figure_id,
            commands::projects::set_home_master_figure_id,
            commands::projects::set_active_project_id,
            commands::projects::get_app_theme,
            commands::projects::set_app_theme,
            commands::settings::get_show_workshop_companion,
            commands::settings::set_show_workshop_companion,
            commands::settings::get_notify_on_stop,
            commands::settings::set_notify_on_stop,
            commands::settings::get_home_onboarding_dismissed,
            commands::settings::set_home_onboarding_dismissed,
            commands::settings::get_welcome_guide_dismissed,
            commands::settings::set_welcome_guide_dismissed,
            commands::projects::get_app_color_theme,
            commands::projects::set_app_color_theme,
            commands::projects::get_battle_start_panel,
            commands::projects::set_battle_start_panel,
            commands::projects::get_skill_editor_layout,
            commands::projects::set_skill_editor_layout,
            commands::projects::get_servant_picker_settings,
            commands::projects::update_servant_picker_settings,
            commands::projects::get_mystic_code_gender,
            commands::projects::set_mystic_code_gender,
            commands::projects::create_project,
            commands::projects::duplicate_project,
            commands::projects::update_project,
            commands::projects::get_battle_maintenance_settings,
            commands::projects::update_owned_grand_slot,
            commands::projects::get_project_recognition_settings,
            commands::projects::set_project_recognition_threshold,
            commands::projects::delete_project,
            commands::projects::delete_slot_servant,
            commands::projects::change_formation,
            commands::projects::clear_support_servant,
            commands::adb::clear_selected_adb_device,
            commands::adb::restart_adb_server,
            commands::adb::reset_device_and_temporary_tasks,
            commands::automation::cancel_cn_chapter_clear_workflow,
            commands::adb::check_adb,
            commands::adb::connect_adb_device,
            commands::adb::get_selected_adb_device,
            commands::adb::refresh_adb_devices_with_previews,
            commands::adb::reset_adb_connection,
            commands::adb::save_adb_screenshot,
            commands::adb::resolution::get_device_resolution,
            commands::adb::resolution::reset_device_resolution,
            commands::adb::select_adb_device,
            commands::emulator::get_emulator_options,
            commands::emulator::supports_emulator_selection,
            commands::emulator::add_mumu_installation,
            commands::emulator::select_emulator,
            commands::emulator::allow_other_emulator_once,
            commands::settings::run_startup_migration,
            commands::settings::get_use_bluestack,
            commands::settings::set_use_bluestack,
            commands::settings::get_server,
            commands::settings::set_server,
            commands::settings::storm_pods::get_storm_pod_status,
            commands::settings::storm_pods::confirm_storm_pod_locked,
            commands::settings::get_recognition_settings,
            commands::settings::get_touch_control_mode,
            commands::settings::set_touch_control_mode,
            commands::settings::get_debug_settings,
            commands::settings::set_image_recognition_debug_mode,
            commands::settings::set_sequence_recognition_debug_mode,
            commands::settings::set_noble_phantasm_detection_mode,
            commands::settings::set_support_ce_threshold,
            commands::settings::set_support_ce_full_gate_threshold,
            commands::settings::set_support_mlb_icon_threshold,
            commands::settings::set_support_bond_icon_threshold,
            commands::settings::set_stop_on_bond_level_up,
            commands::settings::set_stop_on_bond_max_level,
            commands::settings::set_auto_capture_bond_level_up,
            commands::settings::open_bond_level_up_screenshot_folder,
            commands::settings::set_verify_skill_activation,
            commands::settings::set_skip_team_verification,
            commands::settings::set_enable_extra_class_filter,
            commands::settings::set_support_full_list_ocr_fallback,
            commands::settings::set_auto_friend_request,
            commands::settings::set_unknown_screen_timeout_count,
            commands::settings::set_ap_recovery_confirm_wait_ms,
            commands::settings::set_auto_capture_battle_before_attack,
            commands::settings::set_auto_capture_battle_result_loot,
            commands::settings::set_auto_capture_skill_use_probe,
            commands::settings::set_auto_capture_unrecognized_critical_chance,
            commands::settings::set_simulate_stuck_attack_selection,
            commands::settings::get_update_check_preferences,
            commands::settings::set_auto_check_updates,
            commands::settings::dismiss_update_reminder,
            commands::automation::start_automation,
            commands::rank_up_quest::capture_rank_up_quest_page,
            commands::automation::start_rank_up_quest_automation,
            commands::interlude::capture_interlude_page,
            commands::automation::start_interlude_automation,
            commands::automation::stop_automation,
            commands::automation::stop_automation_after_current,
            commands::automation::get_automation_status,
            commands::automation::get_team_verification,
            commands::automation::resolve_team_verification,
            battle_statistics::get_battle_daily_statistics,
            commands::automation::start_enhancement_automation,
            commands::automation::stop_enhancement_automation,
            commands::automation::get_enhancement_automation_status,
            commands::automation::start_craft_essence_enhancement_automation,
            commands::automation::stop_craft_essence_enhancement_automation,
            commands::automation::get_craft_essence_enhancement_automation_status,
            commands::automation::start_friend_point_summon_automation,
            commands::automation::stop_friend_point_summon_automation,
            commands::automation::get_friend_point_summon_automation_status,
            commands::automation::start_lottery_draw,
            commands::automation::stop_lottery_draw,
            commands::automation::get_lottery_draw_status,
            commands::automation::capture_lottery_draw_screen,
            commands::automation::get_lottery_draw_position,
            commands::automation::save_lottery_draw_position,
            recognition_diagnostics::list_recognition_diagnostics,
            recognition_diagnostics::export_recognition_diagnostic,
            recognition_diagnostics::export_workflow_diagnostic_bundle,
            recognition_diagnostics::delete_recognition_diagnostic,
            recognition_diagnostics::clear_recognition_diagnostics,
            commands::debug::debug_capture,
            commands::debug::debug_stream_connect,
            commands::debug::debug_stream_disconnect,
            commands::debug::debug_stream_frame,
            commands::debug::debug_find_element,
            commands::debug::debug_find_element_by_name,
            commands::debug::debug_read_bond_level_up,
            commands::debug::debug_list_templates,
            commands::debug::debug_get_cv_config,
            commands::debug::debug_reload_sidecar,
            commands::debug::debug_shutdown,
            commands::debug::debug_get_runner_coordinates,
            commands::debug::debug_find_command_cards,
            commands::debug::debug_read_noble_phantasm_gauges,
            commands::debug::debug_read_noble_phantasm_gauges_live,
            commands::debug::debug_find_enhancement_servant,
            commands::debug::debug_find_attack_button,
            commands::debug::debug_read_battle_scene,
            commands::debug::debug_find_supports,
            commands::debug::debug_list_servant_assets,
            commands::debug::warm_sidecar,
            commands::catalog::get_servant_metadata,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(move |app, event| {
            profiles::shutdown::handle_event(app, &event);
            #[cfg(dev)]
            if matches!(event, tauri::RunEvent::Exit) {
                drop(telemetry.take());
            }
        });
}

#[cfg(test)]
mod tests;
