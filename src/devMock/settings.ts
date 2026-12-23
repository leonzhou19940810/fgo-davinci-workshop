import type { UpdateCheckPreferences } from "../types/applicationUpdate";
import type { Profile } from "../types/profile";
import { isServer, type Server } from "../types/server";
import { isAppColorTheme } from "../types/theme";
import type { InvokeArgs } from "./shared";
import { devState } from "./state";

const updatePreferences: UpdateCheckPreferences = {
  autoCheckOnStartup: true,
  dismissedVersion: null,
  lastCheckedAtMs: null,
};

export function recognitionSettings() {
  return {
    noblePhantasmDetectionMode: devState.noblePhantasmDetectionMode,
    supportCeThreshold: devState.supportCeThreshold,
    supportCeFullGateThreshold: devState.supportCeFullGateThreshold,
    supportMlbIconThreshold: devState.supportMlbIconThreshold,
    supportBondIconThreshold: devState.supportBondIconThreshold,
    stopOnBondLevelUp: devState.stopOnBondLevelUp,
    stopOnBondMaxLevel: devState.stopOnBondMaxLevel,
    verifySkillActivation: devState.verifySkillActivation,
    skipTeamVerification: devState.skipTeamVerification,
    enableExtraClassFilter: devState.enableExtraClassFilter,
    supportFullListOcrFallback: devState.supportFullListOcrFallback,
    apRecoveryConfirmWaitMs: devState.apRecoveryConfirmWaitMs,
  };
}

function debugSettings() {
  return {
    imageRecognitionDebugMode: devState.imageRecognitionDebugMode,
    sequenceRecognitionDebugMode: devState.sequenceRecognitionDebugMode,
    autoCaptureBattleBeforeAttack: devState.autoCaptureBattleBeforeAttack,
    autoCaptureBattleResultLoot: devState.autoCaptureBattleResultLoot,
    autoCaptureSkillUseProbe: devState.autoCaptureSkillUseProbe,
    autoCaptureUnrecognizedCriticalChance: devState.autoCaptureUnrecognizedCriticalChance,
    simulateStuckAttackSelection: devState.simulateStuckAttackSelection,
  };
}

export async function invokeSettingsMock<T>(cmd: string, args: InvokeArgs): Promise<T> {
  switch (cmd) {
    case "get_app_theme":
      return devState.appTheme as T;
    case "set_app_theme":
      if (args.theme === "light" || args.theme === "dark" || args.theme === "system") {
        devState.appTheme = args.theme;
      }
      return null as T;
    case "get_app_color_theme":
      return devState.appColorTheme as T;
    case "get_servant_picker_settings":
      return { ...devState.servantPickerSettings } as T;
    case "set_app_color_theme":
      if (!isAppColorTheme(args.value)) throw new Error("无效的主题配色");
      devState.appColorTheme = args.value;
      return devState.appColorTheme as T;
    case "get_mystic_code_gender":
      return devState.mysticCodeGender as T;
    case "set_mystic_code_gender":
      if (args.value === "female" || args.value === "male") devState.mysticCodeGender = args.value;
      return devState.mysticCodeGender as T;
    case "get_home_master_figure_id":
      return devState.homeMasterFigureId as T;
    case "set_home_master_figure_id":
      if (args.id === 470) devState.homeMasterFigureId = 470;
      return devState.homeMasterFigureId as T;
    case "get_touch_control_mode":
      return devState.touchControlMode as T;
    case "set_touch_control_mode":
      if (args?.value !== "scrcpy" && args?.value !== "adb") throw new Error("无效的触控方式");
      devState.touchControlMode = args.value;
      return devState.touchControlMode as T;
    case "get_skill_editor_layout":
      return devState.skillEditorLayout as T;
    case "set_skill_editor_layout":
      if (args.value === "guided" || args.value === "simple") devState.skillEditorLayout = args.value;
      return devState.skillEditorLayout as T;
    case "get_battle_start_panel":
      return devState.battleStartPanel as T;
    case "set_battle_start_panel":
      if (
        args.value === "operationLog" ||
        args.value === "runStatus" ||
        args.value === "none"
      ) {
        devState.battleStartPanel = args.value;
      }
      return devState.battleStartPanel as T;
    case "get_update_check_preferences":
      return { ...updatePreferences } as T;
    case "set_auto_check_updates":
      updatePreferences.autoCheckOnStartup = args.value === true;
      return { ...updatePreferences } as T;
    case "dismiss_update_reminder":
      updatePreferences.dismissedVersion = typeof args.version === "string" ? args.version : null;
      return { ...updatePreferences } as T;
    case "check_application_update":
      if (args.manual === false && !updatePreferences.autoCheckOnStartup) {
        return { status: "cancelled" } as T;
      }
      updatePreferences.lastCheckedAtMs = Date.now();
      return { status: "upToDate" } as T;
    case "is_application_update_superseded":
      return false as T;
    case "begin_application_update":
    case "mark_application_update_installed":
    case "finish_application_update":
    case "save_debug_page_preferences":
      return null as T;
    case "load_debug_page_preferences":
      return { saved: null, useLegacyPreferences: false } as T;
    case "current_profile":
      return { ...devState.profiles[0], server: devState.server } as T;
    case "list_profiles":
      return [{ ...devState.profiles[0], server: devState.server }, ...devState.profiles.slice(1)] as T;
    case "create_profile": {
      const name = String(args.name ?? "").trim();
      if (!name) throw new Error("请输入账号配置名称");
      if (devState.profiles.some((profile) => profile.name === name)) throw new Error("已存在同名账号配置");
      const created: Profile = { id: crypto.randomUUID(), name, server: args.server as Server };
      devState.profiles.push(created);
      return created as T;
    }
    case "rename_profile": {
      const profile = devState.profiles.find((entry) => entry.id === args.id);
      if (!profile) throw new Error("找不到该账号配置");
      const name = String(args.name ?? "").trim();
      if (!name) throw new Error("请输入账号配置名称");
      if (devState.profiles.some((entry) => entry.id !== profile.id && entry.name === name)) throw new Error("已存在同名账号配置");
      profile.name = name;
      return { ...profile } as T;
    }
    case "delete_profile": {
      const index = devState.profiles.findIndex((entry) => entry.id === args.id);
      if (index < 0) throw new Error("找不到该账号配置");
      if (index === 0) throw new Error("请先关闭该账号窗口，再删除配置");
      if (devState.profiles[index].name !== args.confirmation) throw new Error("输入的名称与当前账号配置不一致");
      devState.profiles.splice(index, 1);
      return null as T;
    }
    case "open_profile":
      throw new Error("请在达·芬奇工房桌面版打开账号窗口");
    case "get_server":
      return devState.server as T;
    case "set_server":
      if (isServer(args.value)) {
        devState.server = args.value;
      }
      return null as T;
    case "get_recognition_settings":
      return recognitionSettings() as T;
    case "get_debug_settings":
      return debugSettings() as T;
    case "set_noble_phantasm_detection_mode":
      if (
        args.value === "card" ||
        args.value === "gauge" ||
        args.value === "gaugeBeforeAttack"
      ) {
        devState.noblePhantasmDetectionMode = args.value;
      }
      return recognitionSettings() as T;
    case "set_support_ce_threshold":
      devState.supportCeThreshold =
        typeof args.value === "number"
          ? Math.min(0.85, Math.max(0.6, args.value))
          : devState.supportCeThreshold;
      return recognitionSettings() as T;
    case "set_support_ce_full_gate_threshold":
      devState.supportCeFullGateThreshold =
        typeof args.value === "number"
          ? Math.min(0.7, Math.max(0.4, args.value))
          : devState.supportCeFullGateThreshold;
      return recognitionSettings() as T;
    case "set_support_mlb_icon_threshold":
      devState.supportMlbIconThreshold =
        typeof args.value === "number"
          ? Math.min(0.85, Math.max(0.6, args.value))
          : devState.supportMlbIconThreshold;
      return recognitionSettings() as T;
    case "set_support_bond_icon_threshold":
      devState.supportBondIconThreshold =
        typeof args.value === "number"
          ? Math.min(0.85, Math.max(0.6, args.value))
          : devState.supportBondIconThreshold;
      return recognitionSettings() as T;
    case "set_stop_on_bond_level_up":
      devState.stopOnBondLevelUp = Boolean(args.value);
      return recognitionSettings() as T;
    case "set_stop_on_bond_max_level":
      devState.stopOnBondMaxLevel = Boolean(args.value);
      if (devState.stopOnBondMaxLevel) {
        devState.stopOnBondLevelUp = false;
      }
      return recognitionSettings() as T;
    case "set_verify_skill_activation":
      devState.verifySkillActivation = Boolean(args.value);
      return recognitionSettings() as T;
    case "set_skip_team_verification":
      devState.skipTeamVerification = Boolean(args.value);
      return recognitionSettings() as T;
    case "set_enable_extra_class_filter":
      devState.enableExtraClassFilter = Boolean(args.value);
      return recognitionSettings() as T;
    case "set_ap_recovery_confirm_wait_ms":
      if (typeof args.value !== "number" || !Number.isInteger(args.value) || args.value < 500 || args.value > 60000) {
        throw new Error("回复道具确认等待时长必须在 500 到 60000 毫秒之间");
      }
      devState.apRecoveryConfirmWaitMs = args.value;
      return recognitionSettings() as T;
    case "set_support_full_list_ocr_fallback":
      devState.supportFullListOcrFallback = Boolean(args.value);
      return recognitionSettings() as T;
    case "set_image_recognition_debug_mode":
      devState.imageRecognitionDebugMode = String(args.value) as typeof devState.imageRecognitionDebugMode;
      return debugSettings() as T;
    case "set_sequence_recognition_debug_mode":
      devState.sequenceRecognitionDebugMode = String(args.value) as typeof devState.sequenceRecognitionDebugMode;
      return debugSettings() as T;
    case "set_auto_capture_battle_before_attack":
      devState.autoCaptureBattleBeforeAttack = Boolean(args.value);
      return debugSettings() as T;
    case "set_auto_capture_battle_result_loot":
      devState.autoCaptureBattleResultLoot = Boolean(args.value);
      return debugSettings() as T;
    case "set_auto_capture_skill_use_probe":
      devState.autoCaptureSkillUseProbe = Boolean(args.value);
      return debugSettings() as T;
    case "set_auto_capture_unrecognized_critical_chance":
      devState.autoCaptureUnrecognizedCriticalChance = Boolean(args.value);
      return debugSettings() as T;
    case "set_simulate_stuck_attack_selection":
      devState.simulateStuckAttackSelection = Boolean(args.value);
      return debugSettings() as T;
    default: throw new Error(`开发模式暂未模拟 Tauri 命令：${cmd}`);
  }
}
