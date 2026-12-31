import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { screen,within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { vi } from "vitest";
import { commandEditorDevBridge } from "../../commandEditorDevMock";
import { createInitialProjectSlots } from "../../features/team/projectSlots";
import type { Project } from "../../types/project";
import type { SelfCheckStatus } from "../../types/selfCheck";


export async function openFormation(user = userEvent.setup()) {
  const navigation = await screen.findByRole("navigation", { name: "工坊导航" });
  await user.click(within(navigation).getByRole("button", { name: "编队出击" }));
}

export async function revealSettings(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "管理账号配置" }));
  return within(screen.getByRole("dialog", { name: "账号配置" })).getByRole("button", { name: "设置" });
}


export function mockInvoke(handler: Parameters<typeof commandEditorDevBridge>[0]) {
  const adapted=commandEditorDevBridge((command,args)=>invoke(command,args));
  vi.mocked(invoke).mockImplementation(((command:string,args:Record<string,unknown>)=> command === "load_command_editor" || command === "mutate_command_editor" ? adapted(command,args) : handler(command,args)) as typeof invoke);
}


export const projects: Project[] = [
  {
    id: "project-1",
    name: "第一套",
    slots: createInitialProjectSlots(),
  },
  {
    id: "project-2",
    name: "第二套",
    slots: createInitialProjectSlots(),
  },
];


const selfCheckStatus: SelfCheckStatus = {
  templates: [],
  appVersion: "0.5.4",
  cvRuntimeVersion: "2026.05.08-runtime1",
  cvRuntimeInstalled: true,
  assetVersion: 2,
  appAssetsVersion: 2,
  servants: { entries: 3, hasImage: true, hasJson: true },
  ces: { entries: 5, hasImage: true, hasJson: false },
};


export function installAppMock(
  savedActiveProjectId: string | null,
  options: {
    selfCheckError?: string;
    resourcesInstalled?: boolean;
    runtimeInstalled?: boolean;
    assetVersion?: number;
    catalogError?: string;
    battleStartPanel?: "operationLog" | "runStatus" | "none";
    projectList?: Project[];
    server?: "JP" | "CN";
    serverChangeError?: string;
    beginApplicationUpdate?: () => Promise<boolean | void>;
    isApplicationUpdateSuperseded?: (version: string) => boolean | Promise<boolean>;
    autoCheckOnStartup?: boolean;
    dismissedVersion?: string;
    welcomeGuideDismissed?: boolean;
  } = {},
) {
  const preferences = {
    autoCheckOnStartup: options.autoCheckOnStartup ?? true,
    dismissedVersion: options.dismissedVersion ?? null,
    lastCheckedAtMs: null,
  };
  let showWorkshopCompanion = true;
  let homeOnboardingDismissed = false;
  let welcomeGuideDismissed = options.welcomeGuideDismissed ?? true;
  mockInvoke(async (cmd: string, args) => {
    switch (cmd) {
      case "get_packet_capture_workspace":
        return { capture: { phase: "idle", serial: null, message: "", warnings: [], retryAfterMs: 1000 }, history: { records: [], defaultRecordId: null } };
      case "setup_packet_capture":
        return { serial: "device", packageName: "com.bilibili.fatego", reqableVersion: "3.3.5", message: "环境配置完成" };
      case "get_runtime_status":
        return { installed: options.runtimeInstalled ?? options.resourcesInstalled ?? true };
      case "get_asset_bundle_status":
        return {
          installed: options.resourcesInstalled ?? true,
          currentVersion: options.assetVersion ?? null,
          targetVersion: options.assetVersion != null && options.assetVersion < 19 ? 19 : null,
          updateAvailable: options.assetVersion != null && options.assetVersion < 19,
        };
      case "get_self_check_status":
        if (options.selfCheckError) {
          throw new Error(options.selfCheckError);
        }
        return selfCheckStatus;
      case "get_servants":
      case "get_craft_essences":
        if (options.catalogError) throw new Error(options.catalogError);
        return [];
      case "list_projects":
        return options.projectList ?? projects;
      case "get_grand_class_definitions":
        return [];
      case "get_active_project_id":
        return savedActiveProjectId;
      case "get_battle_start_panel":
        return options.battleStartPanel ?? "operationLog";
      case "list_cn_free_chapters":
        return { chapters: [], updated: 0 };
      case "list_cn_main_interludes":
        return { chapters: [], updated: 0 };
      case "get_app_color_theme":
        return "blue";
      case "get_automation_status":
      case "get_enhancement_automation_status":
      case "get_craft_essence_enhancement_automation_status":
      case "get_friend_point_summon_automation_status":
      case "get_lottery_draw_status":
        return { status: "idle" };
      case "get_welcome_guide_dismissed":
        return welcomeGuideDismissed;
      case "set_welcome_guide_dismissed":
        welcomeGuideDismissed = args?.value === true;
        return welcomeGuideDismissed;
      case "get_show_workshop_companion":
        return showWorkshopCompanion;
      case "set_show_workshop_companion":
        showWorkshopCompanion = args?.value === true;
        return showWorkshopCompanion;
      case "get_home_onboarding_dismissed":
        return homeOnboardingDismissed;
      case "set_home_onboarding_dismissed":
        homeOnboardingDismissed = args?.value === true;
        return homeOnboardingDismissed;
      case "get_home_master_figure_id":
        return 470;
      case "check_adb":
        return { connected: false, deviceName: null };
      case "get_device_resolution":
        return {
          serial: "emulator-5554", displayId: 0,
          physicalSize: { width: 1440, height: 2560 },
          overrideSize: { width: 720, height: 1280 },
          effectiveSize: { width: 720, height: 1280 },
        };
      case "get_server":
        return options.server ?? "JP";
      case "set_server":
        if (options.serverChangeError) throw new Error(options.serverChangeError);
        return null;
      case "get_update_check_preferences":
        return { ...preferences };
      case "set_auto_check_updates":
        preferences.autoCheckOnStartup = args?.value === true;
        return { ...preferences };
      case "dismiss_update_reminder":
        preferences.dismissedVersion = typeof args?.version === "string" ? args.version : null;
        return { ...preferences };
      case "check_application_update":
        return { status: args?.manual === false && !preferences.autoCheckOnStartup ? "cancelled" : "upToDate" };
      case "is_application_update_superseded":
        return options.isApplicationUpdateSuperseded?.(String(args?.version)) ?? false;
      case "mark_application_update_installed":
        return null;
      case "begin_application_update":
        return options.beginApplicationUpdate?.() ?? null;
      default:
        return null;
    }
  });
}

export function captureManualUpdateCheck() {
  let onCheck: Parameters<typeof listen>[1] | undefined;
  vi.mocked(listen).mockImplementation(async (event, handler) => {
    if (event === "updater-check-requested") onCheck = handler;
    return () => {};
  });
  return () => onCheck?.({ event: "updater-check-requested", id: 0, payload: null });
}
