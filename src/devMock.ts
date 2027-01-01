import { mockBondCommand } from "./devMock/bondCalculator";
import { commandEditorDevBridge } from "./commandEditorDevMock";
import { invokeDevicesMock } from "./devMock/devices";
import { invokeProjectsMock } from "./devMock/projects";
import { invokeResourcesMock } from "./devMock/resources";
import { invokeSettingsMock } from "./devMock/settings";
import type { InvokeArgs } from "./devMock/shared";
import { devState } from "./devMock/state";
import { invokeWorkflowsMock } from "./devMock/workflows";

devState.appColorTheme = "blue";
let showWorkshopCompanion = true;
let notifyOnStop = true;
let homeOnboardingDismissed = false;
let welcomeGuideDismissed = true;

async function invokeLegacyDevMock<T>(cmd: string, args: InvokeArgs = {}): Promise<T> {
  switch (cmd) {
    case "get_team_verification":
    case "ensure_default_project":
    case "list_projects":
    case "get_project_catalog":
    case "create_project_group":
    case "rename_project_group":
    case "delete_project_group":
    case "move_project_to_group":
    case "reorder_project_groups":
    case "reorder_projects_in_group":
    case "get_grand_class_definitions":
    case "get_active_project_id":
    case "set_active_project_id":
    case "create_project":
    case "duplicate_project":
    case "update_project":
    case "change_formation":
    case "update_owned_grand_slot":
    case "list_team_autofill_sources":
    case "get_project_recognition_settings":
    case "set_project_recognition_threshold":
    case "delete_project":
    case "load_battle_scenes":
    case "save_battle_scenes":
    case "load_advanced_battle_scenes":
    case "save_advanced_battle_scenes":
    case "list_exportable_configs":
    case "export_configs":
    case "pick_config_import_file":
    case "preview_config_import":
    case "import_configurations":
      return invokeProjectsMock<T>(cmd, args);
    case "get_battle_daily_statistics":
      return null as T;
    case "get_automation_status":
    case "get_enhancement_automation_status":
    case "get_craft_essence_enhancement_automation_status":
    case "get_friend_point_summon_automation_status":
    case "get_lottery_draw_status":
      return { status: "idle" } as T;
    case "get_show_workshop_companion":
      return showWorkshopCompanion as T;
    case "set_show_workshop_companion":
      if (typeof args.value !== "boolean") throw new Error("无效的工坊伴侣设置");
      showWorkshopCompanion = args.value;
      return showWorkshopCompanion as T;
    case "get_notify_on_stop":
      return notifyOnStop as T;
    case "set_notify_on_stop":
      notifyOnStop = args.value === true;
      return notifyOnStop as T;
    case "get_home_onboarding_dismissed":
      return homeOnboardingDismissed as T;
    case "get_welcome_guide_dismissed":
      return welcomeGuideDismissed as T;
    case "set_welcome_guide_dismissed":
      if (typeof args.value !== "boolean") throw new Error("无效的新手教程设置");
      welcomeGuideDismissed = args.value;
      return welcomeGuideDismissed as T;
    case "set_home_onboarding_dismissed":
      if (typeof args.value !== "boolean") throw new Error("无效的新手引导设置");
      homeOnboardingDismissed = args.value;
      return homeOnboardingDismissed as T;
    case "get_app_theme":
    case "set_app_theme":
    case "get_app_color_theme":
    case "get_servant_picker_settings":
    case "set_app_color_theme":
    case "get_mystic_code_gender":
    case "set_mystic_code_gender":
    case "get_home_master_figure_id":
    case "set_home_master_figure_id":
    case "get_touch_control_mode":
    case "set_touch_control_mode":
    case "get_skill_editor_layout":
    case "set_skill_editor_layout":
    case "get_battle_start_panel":
    case "set_battle_start_panel":
    case "get_update_check_preferences":
    case "set_auto_check_updates":
    case "dismiss_update_reminder":
    case "check_application_update":
    case "is_application_update_superseded":
    case "begin_application_update":
    case "mark_application_update_installed":
    case "finish_application_update":
    case "save_debug_page_preferences":
    case "load_debug_page_preferences":
    case "current_profile":
    case "list_profiles":
    case "create_profile":
    case "rename_profile":
    case "delete_profile":
    case "open_profile":
    case "get_server":
    case "set_server":
    case "get_recognition_settings":
    case "get_debug_settings":
    case "set_noble_phantasm_detection_mode":
    case "set_support_ce_threshold":
    case "set_support_ce_full_gate_threshold":
    case "set_support_mlb_icon_threshold":
    case "set_support_bond_icon_threshold":
    case "set_stop_on_bond_level_up":
    case "set_stop_on_bond_max_level":
    case "set_verify_skill_activation":
    case "set_skip_team_verification":
    case "set_enable_extra_class_filter":
    case "set_ap_recovery_confirm_wait_ms":
    case "set_support_full_list_ocr_fallback":
    case "set_image_recognition_debug_mode":
    case "set_sequence_recognition_debug_mode":
    case "set_auto_capture_battle_before_attack":
    case "set_auto_capture_battle_result_loot":
    case "set_auto_capture_skill_use_probe":
    case "set_auto_capture_unrecognized_critical_chance":
    case "set_simulate_stuck_attack_selection":
      return invokeSettingsMock<T>(cmd, args);
    case "get_window_chrome":
    case "window_chrome_action":
    case "check_adb":
    case "get_packet_capture_authorization":
    case "submit_packet_capture_api_key":
    case "get_packet_capture_apps":
    case "select_packet_capture_app":
    case "install_capture_certificate":
    case "configure_packet_capture":
    case "setup_packet_capture":
    case "stop_packet_capture":
    case "start_packet_capture":
    case "get_packet_capture_workspace":
    case "select_packet_capture_record":
    case "delete_packet_capture_record":
    case "copy_packet_capture_response":
    case "get_device_resolution":
    case "reset_device_resolution":
    case "get_selected_adb_device":
    case "refresh_adb_devices_with_previews":
    case "select_adb_device":
    case "connect_adb_device":
    case "reset_adb_connection":
    case "get_use_bluestack":
    case "set_use_bluestack":
      return invokeDevicesMock<T>(cmd, args);
    case "pick_asset_bundle":
    case "pick_runtime_bundle":
    case "get_servant_portrait_path":
    case "get_servant_face_path":
    case "get_craft_essence_card_path":
    case "get_template_asset_path":
    case "get_skill_icon_paths":
    case "get_append_skill_icon_paths":
    case "get_command_spell_icon_paths":
    case "get_attack_card_icon_paths":
    case "get_resource_storage_info":
    case "set_resource_storage_root":
    case "get_runtime_status":
    case "get_asset_bundle_status":
    case "get_self_check_status":
    case "import_asset_bundle":
    case "download_asset_bundles":
    case "cancel_asset_operation":
    case "import_runtime_bundle":
    case "download_runtime_bundles":
    case "debug_list_servant_assets":
      return invokeResourcesMock<T>(cmd);
    case "pick_manual_capture_file":
    case "import_manual_capture_file":
    case "import_manual_capture_text":
    case "get_bond_calculator_presets":
    case "calculate_bond_plan":
    case "suggest_bond_rotation_candidates":
    case "apply_suggested_bond_rotation_candidates":
      return mockBondCommand(cmd, args) as T;
    case "get_chaldea_workspace":
    case "get_year_review":
    case "save_year_review":
    case "sync_chaldea":
    case "cancel_chaldea_sync":
    case "run_startup_migration":
    case "get_servants":
    case "get_craft_essences":
    case "get_team_bond_bonuses":
    case "get_bond_targets":
    case "get_cn_chapter_clear_workflow":
    case "list_cn_free_chapters":
    case "get_cn_chapter_clear_plan":
    case "get_cn_zero_ap_queue_preset":
    case "list_cn_free_queue_presets":
    case "list_cn_main_interludes":
    case "get_cn_main_interlude_plan":
    case "list_cn_main_story_chapters":
    case "get_cn_main_story_plan":
    case "start_cn_chapter_clear_workflow":
    case "start_cn_chapter_clear_queue_workflow":
    case "retry_skipped_cn_chapter_clear_workflow":
    case "start_cn_story_list_workflow":
    case "start_cn_story_chapter_workflow":
    case "start_cn_main_story_push_workflow":
    case "resume_cn_chapter_clear_workflow":
    case "stop_cn_chapter_clear_workflow":
    case "get_pending_bond_route":
    case "get_cn_active_workflows":
    case "dismiss_cn_workflow_dock_items":
    case "get_webhook_url":
    case "set_webhook_url":
    case "test_webhook_notification":
    case "get_cn_scheduler_snapshot":
    case "start_cn_scheduler":
    case "stop_cn_scheduler":
    case "draft_cn_scheduler_pod_target":
    case "update_cn_scheduler_task":
    case "update_cn_scheduler_policy":
    case "run_cn_scheduler_task_now":
    case "probe_cn_terminal_hud":
    case "get_cn_battle_maintenance":
    case "get_cn_bond_workflow":
    case "get_cn_ember_workflow":
    case "get_cn_servant_feed":
    case "update_cn_servant_feed":
    case "start_cn_servant_feed":
    case "stop_cn_servant_feed":
    case "acknowledge_cn_servant_feed":
    case "retry_cn_battle_maintenance":
    case "cancel_cn_battle_maintenance":
    case "acknowledge_cn_inventory_batch":
    case "get_battle_maintenance_settings":
    case "list_cn_enhancement_choices":
    case "pick_cn_ember_target":
    case "capture_cn_ember_target":
    case "start_cn_ember_workflow":
    case "approve_cn_ember_workflow":
    case "stop_cn_ember_workflow":
    case "locate_cn_chapter_quest":
    case "enter_cn_chapter_quest":
    case "prepare_cn_ember_batch":
    case "apply_cn_ember_batch":
    case "read_cn_ember_stock":
    case "read_cn_servant_level":
    case "enter_cn_ember_quest":
    case "locate_cn_ember_for_class":
    case "locate_cn_ember_quest":
    case "open_cn_bond_limit":
    case "open_cn_servant_enhancement":
    case "plan_cn_embers":
    case "get_account_resource_counts":
    case "get_cn_activity_quests":
    case "resolve_cn_activity_quest_rollover":
    case "search_cn_free_quests":
    case "get_cn_free_quest":
    case "search_cn_quests":
    case "get_cn_quest_battle_intel":
    case "get_craft_essence_picker_data":
    case "get_mystic_codes":
    case "update_servant_picker_settings":
    case "clear_support_servant":
    case "start_automation":
    case "start_rank_up_quest_automation":
    case "start_interlude_automation":
    case "stop_automation":
    case "stop_automation_after_current":
    case "start_enhancement_automation":
    case "stop_enhancement_automation":
    case "start_craft_essence_enhancement_automation":
    case "stop_craft_essence_enhancement_automation":
    case "debug_shutdown":
    case "debug_reload_sidecar":
    case "capture_rank_up_quest_page":
    case "capture_interlude_page":
    case "debug_get_cv_config":
    case "debug_list_templates":
    case "debug_runner_coordinates":
    case "get_servant_metadata":
      return invokeWorkflowsMock<T>(cmd, args);
    default: throw new Error(`开发模式暂未模拟 Tauri 命令：${cmd}`);
  }
}

const editorDevInvoke = commandEditorDevBridge(invokeLegacyDevMock);

export async function invokeDevMock<T>(command: string, args: InvokeArgs = {}): Promise<T> { return await editorDevInvoke(command, args) as T; }
