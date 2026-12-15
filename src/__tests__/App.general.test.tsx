
import { act,screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen } from "@tauri-apps/api/event";

import type { DownloadEvent } from "@tauri-apps/plugin-updater";

import { beforeEach,describe,expect,it,vi } from "vitest";

import App from "../App";

import { renderWithTheme } from "../test/renderWithTheme";


import type { Project } from "../types/project";



import { checkApplicationUpdate } from "../features/settings/applicationUpdate";

import { installAppMock, openFormation } from "./helpers/AppFixtures";

import { revealSettings } from "./helpers/AppFixtures";

import { mockInvoke } from "./helpers/AppFixtures";

import { projects } from "./helpers/AppFixtures";



vi.mock("../features/settings/applicationUpdate", () => ({
  checkApplicationUpdate: vi.fn(async () => null),
}));
describe("App active project restore", () => {

  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(listen).mockReset();
    vi.mocked(listen).mockResolvedValue(() => {});
    vi.mocked(checkApplicationUpdate).mockResolvedValue(null);
  });


  it.each(["light", "dark"] as const)("keeps the status bar visible and locks navigation only during imports in %s mode", async theme => {
    const options = { resourcesInstalled: true, runtimeInstalled: true, assetVersion: 19 };
    installAppMock("project-1", options);
    const baseInvoke = vi.mocked(invoke).getMockImplementation()!;
    let updated: Parameters<typeof listen>[1] | undefined;
    let openResources: Parameters<typeof listen>[1] | undefined;
    let nextVersion = 18;
    let finishImport!: () => void;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "catalogs-updated") updated = handler;
      if (event === "resource-manager-requested") openResources = handler;
      return () => {};
    });
    mockInvoke(async (command, args) => {
      if (command === "pick_asset_bundle") return [`/tmp/assets-v${nextVersion}.zip`];
      if (command === "import_asset_bundle") {
        options.assetVersion = nextVersion;
        options.resourcesInstalled = nextVersion >= 19;
        // The backend notifies before its import command returns to the picker.
        updated?.({ event: "catalogs-updated", id: nextVersion, payload: null });
        return new Promise((resolve) => {
          finishImport = () => resolve({ installedVersion: nextVersion });
        });
      }
      return baseInvoke(command, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme={theme} themePreference={theme} onThemeChange={vi.fn()} />);
    await openFormation();
    await screen.findByText("第一套");
    await act(async () => {
      openResources?.({ event: "resource-manager-requested", id: 1, payload: null });
    });
    const settings = await screen.findByRole("main", { name: "设置" });
    const assets = within(within(settings).getByRole("region", { name: "素材包" }));
    const localImport = () => assets.getByRole("button", { name: "从本地导入" });
    const expectNavigationLocked = async () => {
      expect(await revealSettings(user)).toBeDisabled();
      await user.keyboard("{Escape}");
      for (const name of ["CV 调试", "关闭设置", "基础设置"]) {
        expect(screen.getByRole("button", { name })).toBeDisabled();
      }
      expect(screen.getByRole("button", { name: "操作日志" })).toBeEnabled();
      expect(screen.getByRole("button", { name: "运行状态" })).toBeEnabled();
    };
    await user.click(localImport());
    expect(await assets.findByText("正在导入素材包…")).toBeInTheDocument();
    expect(screen.getByRole("main", { name: "设置" })).toBe(settings);
    expect(settings.closest(".app-container .main-content")).not.toBeNull();
    await expectNavigationLocked();
    await act(async () => {
      openResources?.({ event: "resource-manager-requested", id: 3, payload: null });
    });
    await user.keyboard("{Escape}");
    expect(screen.getByRole("main", { name: "设置" })).toBe(settings);
    expect(screen.queryByRole("main", { name: "抓包" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "操作日志" }));
    expect(screen.getByRole("button", { name: "操作日志" })).toHaveAttribute("aria-pressed", "true");
    await act(async () => { finishImport(); });
    expect(await screen.findByText("导入完成：素材包 v18")).toBeInTheDocument();
    expect(await assets.findByText(/v18 → v19/)).toBeInTheDocument();
    expect(localImport()).toBeEnabled();
    await waitFor(() => expect(screen.getByRole("button", { name: "关闭设置" })).toBeEnabled());
    expect(await revealSettings(user)).toBeEnabled();
    await user.keyboard("{Escape}");

    nextVersion = 19;
    await user.click(localImport());
    expect(await assets.findByText("正在导入素材包…")).toBeInTheDocument();
    expect(screen.getByRole("main", { name: "设置" })).toBe(settings);
    await act(async () => { finishImport(); });
    expect(await screen.findByText("导入完成：素材包 v19")).toBeInTheDocument();
    const settingsItem = await revealSettings(user);
    await waitFor(() => expect(settingsItem).toBeEnabled());
    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "CV 调试" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(await screen.findByRole("button", { name: "指令设置" })).toBeInTheDocument();
  });


  it("keeps next disabled until backend default creation finishes, then selects the default", async () => {
    const defaultProject = { ...projects[0], id: "default-project", name: "默认队伍" };
    const options = { projectList: [] as Project[] };
    installAppMock(null, options);
    const appInvoke = vi.mocked(invoke).getMockImplementation()!;
    let finishInitialization!: () => void;
    const initialization = new Promise<void>(resolve => { finishInitialization = resolve; });
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "ensure_default_project") {
        await initialization;
        options.projectList = [defaultProject];
        return;
      }
      return appInvoke(command, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    const next = await screen.findByRole("button", { name: "指令设置" });
    expect(next).toBeDisabled();
    expect(invoke).not.toHaveBeenCalledWith("list_projects");
    await user.click(next);
    expect(screen.queryByRole("heading", { name: "指令" })).not.toBeInTheDocument();
    await act(async () => finishInitialization());
    expect(await screen.findByText("默认队伍")).toBeInTheDocument();
    expect(next).toBeEnabled();
    await user.click(next);
    expect(await screen.findByRole("heading", { name: "指令" })).toBeInTheDocument();
  });


  it.each(["finished", "error", "idle"] as const)("receives %s while settings are open and restores idle controls", async status => {
    const handlers = new Set<Parameters<typeof listen>[1]>();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "automation-status") handlers.add(handler);
      return () => { handlers.delete(handler); };
    });
    installAppMock("project-1", { battleStartPanel: "none" });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: "指令设置" }));
    await user.click(await screen.findByRole("button", { name: "运行设置" }));
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    await user.click(screen.getByRole("button", { name: "运行完当前轮次后停止" }));
    await user.click(await revealSettings(user));
    await screen.findByRole("main", { name: "设置" });
    await act(async () => {
      for (const handler of handlers) handler({
        event: "automation-status", id: 1,
        payload: { status, state: "Idle", currentScreen: "Unknown", message: "任务结束" },
      });
    });
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(screen.getByRole("button", { name: "开始任务" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "停止任务" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "本轮结束后将停止" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
    expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "start_automation")).toHaveLength(1);
  });


  it("keeps rank-up quests available on both servers without leaving the page", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: "强化任务" }));
    expect(await screen.findByRole("button", { name: "截取游戏画面" })).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "日服" }));
    await user.click(await screen.findByRole("menuitemradio", { name: "国服" }));
    await screen.findByRole("button", { name: "国服" });
    expect(screen.getByRole("button", { name: "截取游戏画面" })).toBeEnabled();
    await user.click(screen.getByRole("radio", { name: "按顺序完成所有强化任务" }));
    expect(screen.getByRole("button", { name: "开始强化任务" })).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "国服" }));
    await user.click(await screen.findByRole("menuitemradio", { name: "日服" }));
    await screen.findByRole("button", { name: "日服" });
    expect(screen.getByRole("button", { name: "开始强化任务" })).toBeEnabled();
    expect(screen.getByRole("radio", { name: "按顺序完成所有强化任务" })).toBeChecked();
  });


  it("keeps the current server and rank-up workflow when the server switch is rejected", async () => {
    installAppMock("project-1", { serverChangeError: "runner is busy" });
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: "强化任务" }));
    await user.click(await screen.findByRole("radio", { name: "按顺序完成所有强化任务" }));
    await user.click(screen.getByRole("button", { name: "日服" }));
    await user.click(await screen.findByRole("menuitemradio", { name: "国服" }));
    await waitFor(() => expect(errorSpy).toHaveBeenCalled());
    expect(screen.getByRole("button", { name: "日服" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "按顺序完成所有强化任务" })).toBeChecked();
    expect(screen.getByRole("button", { name: "开始强化任务" })).toBeEnabled();
    errorSpy.mockRestore();
  });


  it("opens the independent resolution tool from its menu event without resetting", async () => {
    let openTool: (() => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "device-resolution-requested") {
        openTool = () => handler({ event, id: 0, payload: null } as Parameters<typeof handler>[0]);
      }
      return () => {};
    });
    installAppMock("project-1");
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await act(async () => openTool?.());
    expect(await screen.findByRole("dialog", { name: "重置设备分辨率" })).toBeInTheDocument();
    expect(await screen.findByText("emulator-5554")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("get_device_resolution");
    expect(invoke).not.toHaveBeenCalledWith("reset_device_resolution", expect.anything());
  });


  it.each([
    ["download", "下载连接中断"],
    ["busy", "请先停止设备任务"],
    ["installer", "安装器启动失败"],
  ] as const)("reserves the updater only after download and retries a %s failure", async (failure, message) => {
    let updateHandler: (() => void) | null = null;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "updater-check-requested") {
        updateHandler = () =>
          handler({
            event: "updater-check-requested",
            id: 0,
            payload: null,
          } as Parameters<typeof handler>[0]);
      }
      return () => {};
    });
    let finishDownload!: () => void;
    const pendingDownload = new Promise<void>((resolve) => { finishDownload = resolve; });
    const download = vi.fn(async (onEvent?: (event: DownloadEvent) => void) => {
      await pendingDownload;
      onEvent?.({ event: "Finished" });
    });
    const install = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
    const beginApplicationUpdate = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
    if (failure === "download") {
      download.mockImplementationOnce(async () => {
        await pendingDownload;
        throw new Error(message);
      });
    } else if (failure === "busy") {
      beginApplicationUpdate.mockRejectedValueOnce(new Error(message));
    } else {
      install.mockRejectedValueOnce(new Error(message));
    }
    vi.mocked(checkApplicationUpdate).mockResolvedValue({
      version: "0.8.0",
      currentVersion: "0.7.26",
      download,
      install,
      canInstall: true,
      source: "updater",
      releaseUrl: "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/tag/v0.8.0",
      close: vi.fn().mockResolvedValue(undefined),
    });
    installAppMock("project-1", { beginApplicationUpdate, autoCheckOnStartup: false });
    const user = userEvent.setup();

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await act(async () => {
      updateHandler?.();
    });

    expect(await screen.findByRole("region", { name: "更新日志" })).toBeVisible();
    expect(screen.getByText("该版本暂无更新说明。")).toBeVisible();
    expect(screen.getByText("达·芬奇工房 0.8.0 已可用，当前版本为 0.7.26。")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "更新" }));

    expect(download).toHaveBeenCalledTimes(1);
    expect(beginApplicationUpdate).not.toHaveBeenCalled();
    expect(install).not.toHaveBeenCalled();
    await act(async () => finishDownload());
    expect(await screen.findByText(new RegExp(`更新失败：.*${message}`))).toBeVisible();
    expect(beginApplicationUpdate).toHaveBeenCalledTimes(failure === "download" ? 0 : 1);
    expect(install).toHaveBeenCalledTimes(failure === "installer" ? 1 : 0);
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === "mark_application_update_installed")).toBe(false);

    await user.click(screen.getByRole("button", { name: "更新" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: "更新日志" })).not.toBeInTheDocument());
    expect(screen.queryByRole("region", { name: "更新日志" })).not.toBeInTheDocument();
    expect(download).toHaveBeenCalledTimes(failure === "download" ? 2 : 1);
    expect(install).toHaveBeenCalledTimes(failure === "installer" ? 2 : 1);
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "mark_application_update_installed"))
      .toEqual([["mark_application_update_installed", { version: "0.8.0" }]]);
    expect(invoke).toHaveBeenCalledWith("begin_application_update", { version: "0.8.0" });
    const reservations = vi.mocked(invoke).mock.calls.map(([command]) => command).filter(
      (command) => command === "begin_application_update" || command === "finish_application_update",
    );
    const successfulAttempt = ["begin_application_update", "finish_application_update"];
    const firstAttempt = {
      download: [],
      busy: ["begin_application_update"],
      installer: successfulAttempt,
    }[failure];
    expect(reservations).toEqual([...firstAttempt, ...successfulAttempt]);
  });


  it("saves an adb screenshot from the menu event", async () => {
    let screenshotHandler: (() => void) | null = null;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "save-adb-screenshot-requested") {
        screenshotHandler = () =>
          handler({
            event: "save-adb-screenshot-requested",
            id: 0,
            payload: null,
          } as Parameters<typeof handler>[0]);
      }
      return () => {};
    });
    mockInvoke(async (cmd: string) => {
      if (cmd === "save_adb_screenshot") return "/tmp/mash-screenshot.png";
      switch (cmd) {
        case "get_packet_capture_workspace":
        return { capture: { phase: "idle", serial: null, message: "", warnings: [], retryAfterMs: 1000 }, history: { records: [], defaultRecordId: null } };
      case "setup_packet_capture":
        return { serial: "device", packageName: "com.bilibili.fatego", reqableVersion: "3.3.5", message: "环境配置完成" };
      case "get_runtime_status":
        case "get_asset_bundle_status":
          return { installed: true };
        case "get_servants":
        case "get_craft_essences":
          return [];
        case "list_projects":
          return projects;
        case "get_grand_class_definitions":
          return [];
        case "get_active_project_id":
          return "project-1";
        case "check_adb":
          return { connected: false, deviceName: null };
        case "get_server":
          return "JP";
        case "get_update_check_preferences":
          return { autoCheckOnStartup: false, dismissedVersion: null, lastCheckedAtMs: null };
        default:
          return null;
      }
    });

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await act(async () => {
      screenshotHandler?.();
    });

    expect(invoke).toHaveBeenCalledWith("save_adb_screenshot");
    expect(await screen.findByText("截图已保存: /tmp/mash-screenshot.png")).toBeInTheDocument();
  });
});
