
import { act, render, renderHook, screen, waitFor, within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen } from "@tauri-apps/api/event";


import { beforeEach,describe,expect,it,vi } from "vitest";

import App from "../App";
import { useNavigationLocks } from "../features/app/useAppMenuEvents";
import { AppThemeRoot } from "../AppThemeRoot";

import { renderWithTheme } from "../test/renderWithTheme";

import { createInitialProjectSlots } from "../features/team/projectSlots";

import type { Project } from "../types/project";


import type { PacketCaptureWorkspace } from "../types/packetCapture";
import type { LotteryDrawStatus } from "../types/lotteryDraw";
import { checkApplicationUpdate } from "../features/settings/applicationUpdate";

import { captureManualUpdateCheck, installAppMock, openFormation } from "./helpers/AppFixtures";

import { revealSettings } from "./helpers/AppFixtures";

import { mockInvoke } from "./helpers/AppFixtures";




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


  it("opens the welcome guide once on first launch and honors the saved dismissal", async () => {
    installAppMock("project-1", { welcomeGuideDismissed: false, server: "CN" });
    const user = userEvent.setup();
    const app = <App theme="light" themePreference="light" onThemeChange={vi.fn()} />;
    const { unmount } = renderWithTheme(app);
    const guide = await screen.findByRole("dialog", { name: "欢迎使用达·芬奇工房" });
    await user.click(within(guide).getByRole("button", { name: "我知道了，不再弹出" }));
    expect(invoke).toHaveBeenCalledWith("set_welcome_guide_dismissed", { value: true });
    expect(guide).not.toBeInTheDocument();
    unmount();
    vi.mocked(invoke).mockClear();
    renderWithTheme(app);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_welcome_guide_dismissed"));
    expect(screen.queryByRole("dialog", { name: "欢迎使用达·芬奇工房" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "打开设置" }));
    await user.click(await screen.findByRole("button", { name: "重新打开引导" }));
    await user.click(screen.getByRole("button", { name: "稍后再看" }));
    expect(invoke).not.toHaveBeenCalledWith("set_welcome_guide_dismissed", expect.anything());
  });

  it("does not show the welcome guide during setup", async () => {
    installAppMock(null, { resourcesInstalled: false, welcomeGuideDismissed: false });
    renderWithTheme(<App theme="dark" themePreference="dark" onThemeChange={vi.fn()} />);
    await screen.findByText("资源管理");
    expect(invoke).not.toHaveBeenCalledWith("get_welcome_guide_dismissed");
    expect(screen.queryByRole("dialog", { name: "欢迎使用达·芬奇工房" })).not.toBeInTheDocument();
  });

  it("keeps independent resource locks when the other panel releases its lock", () => {
    const { result } = renderHook(useNavigationLocks);
    const { handleSetupNavigationLockChange: setup, handleSettingsNavigationLockChange: settings } = result.current;
    for (const [first, second] of [[setup, settings], [settings, setup]]) {
      act(() => { first(true); second(true); first(false); });
      expect(result.current.isNavigationLocked()).toBe(true);
      expect(result.current.settingsLockedReason).toContain("资源");
      act(() => second(false));
      expect(result.current.isNavigationLocked()).toBe(false);
    }
  });

  it.each(["profile", "titlebar"])("opens basic settings from %s before resources are ready", async source => {
    installAppMock(null, { resourcesInstalled: false, runtimeInstalled: false, assetVersion: 18 });
    let openSettings: (() => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "settings-requested") openSettings = () => handler({ event, id: 0, payload: null } as Parameters<typeof handler>[0]);
      return () => {};
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="dark" themePreference="dark" onThemeChange={vi.fn()} />);
    await screen.findByText("需要更新素材包 v18 → v19");
    if (source === "profile") await user.click(await revealSettings(user));
    else await act(async () => openSettings?.());
    expect(await screen.findByRole("main", { name: "设置" })).toBeVisible();
    expect(await screen.findByRole("switch", { name: "升级自动停止" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(await screen.findByText("需要更新素材包 v18 → v19")).toBeVisible();
  });

  it("waits for resource installation before requesting catalogs", async () => {
    installAppMock(null, { resourcesInstalled: false });
    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );
    await screen.findByText("资源管理");
    expect(screen.queryByRole("navigation", { name: "工坊导航" })).not.toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([command]) =>
      command === "get_servants" || command === "get_craft_essences")).toBe(false);
  });


  it("opens packet capture without resources or runtime and only configures the environment on click", async () => {
    let openTool: (() => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "packet-capture-requested") {
        openTool = () => handler({ event, id: 0, payload: null } as Parameters<typeof handler>[0]);
      }
      return () => {};
    });
    installAppMock(null, { resourcesInstalled: false, runtimeInstalled: false });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("资源管理");
    expect(screen.getByRole("button", { name: "操作日志" })).toBeVisible();
    await act(async () => openTool?.());
    expect(await screen.findByRole("main", { name: "抓包" })).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("setup_packet_capture");
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(invoke).toHaveBeenCalledWith("setup_packet_capture");
    expect(vi.mocked(invoke).mock.calls.some(([command]) =>
      command === "get_servants" || command === "get_craft_essences" || command === "get_mystic_codes")).toBe(false);
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(await screen.findByText("资源管理")).toBeInTheDocument();
  });


  it("opens local Chaldea sync before CV resources are installed without starting capture", async () => {
    installAppMock(null, { resourcesInstalled: false, runtimeInstalled: false });
    const previous = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (command, args) => command === "get_chaldea_workspace"
      ? { phase: "idle", active: false, message: "", warnings: [], compatibility: null, snapshot: null }
      : previous(command, args));
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "同步迦勒底" }));
    expect(await screen.findByRole("main", { name: "同步迦勒底" })).toBeVisible();
    expect(await screen.findByText("尚未同步账号")).toBeVisible();
    expect(invoke).not.toHaveBeenCalledWith("sync_chaldea", expect.anything());
    expect(vi.mocked(invoke).mock.calls.some(([command]) =>
      ["get_servants", "get_craft_essences", "get_mystic_codes", "get_packet_capture_apps", "setup_packet_capture", "start_packet_capture"].includes(command))).toBe(false);
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(await screen.findByText("资源管理")).toBeVisible();
  });



  it("opens CN chapter clear directly from both entry points and keeps quest lookup separate", async () => {
    installAppMock("project-1", { server: "CN" });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="system" onThemeChange={vi.fn()} />);
    const nav = within(await screen.findByRole("navigation", { name: "工坊导航" }));
    expect(nav.getAllByRole("button").map(button => button.textContent)).toEqual([
      "工坊总览", "推图", "编队出击", "自动排程", "迦勒底同步",
    ]);
    await user.click(await screen.findByRole("button", { name: "前往推图" }));
    expect(await screen.findByRole("tab", { name: "推图", selected: true })).toBeVisible();
    await user.click(screen.getByRole("tab", { name: "关卡查询" }));
    await user.click(nav.getByRole("button", { name: "推图" }));
    expect(await screen.findByRole("tab", { name: "推图", selected: true })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "达·芬奇工房" }));
    await user.click(screen.getByRole("button", { name: "国服关卡资料与种火" }));
    expect(await screen.findByRole("tab", { name: "关卡查询", selected: true })).toBeVisible();
    expect(invoke).not.toHaveBeenCalledWith("start_cn_chapter_clear_queue_workflow", expect.anything());
    await user.click(nav.getByRole("button", { name: "推图" }));
    expect(await screen.findByRole("tab", { name: "推图", selected: true })).toBeVisible();
  });

  it("isolates story push options across editor team changes and clears them on profile reload", async () => {
    installAppMock("project-1", { server: "CN" });
    const original = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_cn_scheduler_snapshot") return {
        tasks: [{ kind: "storyPush", config: { storyUniversalAuto: false, pauseOnSpecialQuests: true } }],
      };
      if (cmd === "list_cn_main_story_chapters") return {
        updated: 1, dataPack: null, chapters: [{ id: 108, name: "终局特异点", era: "part1", routeMode: "singleMap",
          questCount: 2, totalAp: 12, specialCount: 1, gimmickNote: "" }],
      };
      if (cmd === "get_cn_main_story_plan") return {
        chapterId: 108, chapterName: "终局特异点", era: "part1", routeMode: "singleMap", gimmickNote: "",
        quests: ["第1节 序幕", "第2节 交锋"].map((name, i) => ({ name, questId: 10801 + i, ap: 6,
          specialQuest: i > 0, manualOnly: false, spot: "神殿", phaseCount: 1, rewardCount: 1 })),
      };
      return original(cmd, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="system" onThemeChange={vi.fn()} />);
    const push = await screen.findByRole("button", { name: "推图" });
    const profileChanged = vi.mocked(listen).mock.calls.find(([name]) => name === "profile-changed")![1];
    const chapter = () => screen.findByRole("combobox", { name: "主线章节" });
    const auto = () => screen.findByRole("checkbox", { name: /主线通用自动打法/ });
    const pause = () => screen.findByRole("checkbox", { name: "高难 / 特殊战进入前暂停" });
    const edit = async () => user.click(screen.getByRole("button", { name: "编辑编队" }));
    const switchTo = async (from: string, to: string) => {
      await edit();
      await user.click(await screen.findByRole("button", { name: from }));
      await user.click(await screen.findByRole("button", { name: new RegExp("普通 " + to) }));
      await screen.findByRole("button", { name: to });
      await user.click(push);
    };
    await user.click(push);
    await user.click(await chapter());
    await user.click(await screen.findByRole("option", { name: "终局特异点" }));
    expect(await auto()).not.toBeChecked();
    await user.click(await auto());
    await user.click(await pause());
    await user.click(await screen.findByRole("combobox", { name: "起始节次" }));
    await user.click(screen.getByRole("option", { name: /第2节 交锋/ }));
    await user.click(screen.getByRole("combobox", { name: "第2节 交锋 队伍" }));
    await user.click(screen.getByRole("option", { name: "到本关暂停选队" }));
    await switchTo("第一套", "第二套");
    expect(await chapter()).toHaveTextContent("当前地图快速续推");
    expect(await auto()).not.toBeChecked();
    await user.click(await screen.findByRole("button", { name: /开始主线推进/ }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("start_cn_main_story_push_workflow",
      expect.objectContaining({ projectId: "project-2",
        chapterId: 0, startFromQuestId: null, questTeamOverrides: {}, storyUniversalAuto: false })));
    await switchTo("第二套", "第一套");
    expect(await chapter()).toHaveTextContent("终局特异点");
    expect(await auto()).toBeChecked();
    expect(await pause()).not.toBeChecked();
    expect(await screen.findByRole("combobox", { name: "起始节次" })).toHaveTextContent("第2节 交锋");
    expect(await screen.findByRole("combobox", { name: "第2节 交锋 队伍" })).toHaveTextContent("到本关暂停选队");
    await edit();
    await act(async () => profileChanged({ event: "profile-changed", id: 1, payload: null }));
    await user.click(push);
    expect(await chapter()).toHaveTextContent("当前地图快速续推");
    expect(await auto()).not.toBeChecked();
  });

  it.each([false, true])("starts from the current map with the explicit apple option %s", async (allowAppleRecovery) => {
    installAppMock("project-1", { server: "CN" });
    const original = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_cn_scheduler_snapshot" && args && "defaultsOnly" in args && args.defaultsOnly) {
        return { tasks: [{ kind: "storyPush", config: { storyUniversalAuto: false, pauseOnSpecialQuests: true } }] };
      }
      return original(cmd, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="system" onThemeChange={vi.fn()} />);
    await user.click(await screen.findByRole("button", { name: "推图" }));
    expect(await screen.findByRole("radio", { name: "主线推进" })).toBeChecked();
    const start = await screen.findByRole("button", { name: /开始主线推进/ });
    await waitFor(() => expect(start).toBeEnabled());
    expect(invoke).not.toHaveBeenCalledWith("start_cn_main_story_push_workflow", expect.anything());
    if (allowAppleRecovery) await user.click(screen.getByRole("checkbox", { name: /允许自动吃苹果/ }));
    await user.click(start);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("start_cn_main_story_push_workflow", {
      projectId: "project-1",
      chapterId: 0, startFromQuestId: null, questTeamOverrides: {}, allowAppleRecovery,
      storyUniversalAuto: false, pauseOnSpecialQuests: true,
    }));
  });

  it("retains custom chapters and ledger choice across repeated 0 AP requests and quest lookup", async () => {
    installAppMock("project-1", { server: "CN" });
    const original = vi.mocked(invoke).getMockImplementation()!;
    const chapters = ["第1章", "第2章", "第3章"].map((name, i) => ({
      name, id: i + 1, group: "part2", questCount: 8, claimedCount: 0,
    }));
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "list_cn_free_queue_presets") return [{
        presetId: "part2_to_oc4", label: "第2部", chapterIds: [1, 2, 3], chapters, totalQuests: 24, claimedQuests: 0,
      }];
      return original(cmd, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="system" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    const clear = screen.getByRole("button", { name: "推图" });
    await user.click(clear);
    await user.click(await screen.findByRole("radio", { name: "自由关首通" }));
    await user.click(await screen.findByRole("button", { name: "自定义多章勾选" }));
    const checkbox = (name: RegExp) => screen.getByRole("checkbox", { name });
    await user.click(checkbox(/第1章/));
    await user.click(checkbox(/第3章/));
    await user.click(checkbox(/忽略已领台账/));
    const expectSelection = () => {
      expect(checkbox(/第1章/)).toBeChecked();
      expect(checkbox(/第2章/)).not.toBeChecked();
      expect(checkbox(/第3章/)).toBeChecked();
      expect(checkbox(/忽略已领台账/)).toBeChecked();
      expect(screen.getByText(/已选 2 章 · 16 关/)).toBeVisible();
    };
    await user.click(clear);
    await user.click(clear);
    expectSelection();
    await user.click(screen.getByRole("tab", { name: "关卡查询" }));
    expect(screen.queryByRole("checkbox", { name: /忽略已领台账/ })).not.toBeInTheDocument();
    await user.click(clear);
    expect(screen.getByRole("tab", { name: "推图", selected: true })).toBeVisible();
    expectSelection();
    await user.click(screen.getByRole("button", { name: /开始多章连清/ }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("start_cn_chapter_clear_queue_workflow", {
      projectId: "project-1", chapterIds: [1, 3], ignoreLedger: true, allowNaturalAp: true, allowAppleRecovery: false, useTeapot: false,
    }));
  });

  it("opens basic settings from the top bar and restores the overview on close", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();
    const app = render(<AppThemeRoot isDebugCanvas={false} />);
    expect(await screen.findByRole("region", { name: "工坊伴侣" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "打开设置" }));
    expect(await screen.findByRole("region", { name: "应用更新与反馈" })).toBeVisible();
    const toggle = screen.getByRole("switch", { name: "工坊伴侣插画" });
    expect(toggle).toBeChecked();
    expect(screen.queryByRole("navigation", { name: "工坊导航" })).not.toBeInTheDocument();
    await user.click(toggle);
    await waitFor(() => expect(toggle).not.toBeChecked());
    expect(invoke).toHaveBeenCalledWith("set_show_workshop_companion", { value: false });
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(screen.getByRole("main", { name: "工坊总览" })).toBeVisible();
    expect(screen.queryByRole("region", { name: "工坊伴侣" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "更换御主立绘" })).toBeEnabled();
    app.unmount();
    render(<AppThemeRoot isDebugCanvas={false} />);
    expect(await screen.findByRole("main", { name: "工坊总览" })).toBeVisible();
    expect(screen.queryByRole("region", { name: "工坊伴侣" })).not.toBeInTheDocument();
  });

  it("opens the existing packet capture page from the home tools", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: "数据抓取" }));
    expect(await screen.findByRole("main", { name: "抓包" })).toBeVisible();
    expect(invoke).not.toHaveBeenCalledWith("start_packet_capture");
  });

  it("starts and stops lottery draw from tools and restores its Rust status on return", async () => {
    let status: LotteryDrawStatus = { status: "idle" };
    const listeners = new Set<() => void>();
    const emitStatus = () => listeners.forEach(notify => notify());
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "lottery-draw-status") {
        const notify = () => handler({ event, id: 0, payload: status } as Parameters<typeof handler>[0]);
        listeners.add(notify);
        return () => { listeners.delete(notify); };
      }
      return () => {};
    });
    installAppMock("project-1");
    const appInvoke = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "get_lottery_draw_status") return status;
      if (command === "start_lottery_draw" || command === "stop_lottery_draw") {
        status = { status: command === "start_lottery_draw" ? "starting" : "stopping" };
        emitStatus();
        return;
      }
      return appInvoke(command, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    const openLottery = async () => {
      await user.click(screen.getByRole("button", { name: "奖池抽取" }));
    };
    await openLottery();
    expect(await screen.findByText(/打开游戏的无限池页面/)).toBeVisible();
    expect(invoke).not.toHaveBeenCalledWith("start_lottery_draw");
    await user.click(screen.getByRole("button", { name: "开始抽取" }));
    expect(screen.getByRole("status")).toHaveTextContent("正在连接设备");
    expect(screen.getByRole("button", { name: "工坊总览" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();

    await act(async () => {
      status = { status: "running" };
      emitStatus();
    });
    expect(screen.getByRole("status")).toHaveTextContent("正在抽取");
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(screen.getByRole("button", { name: "工坊总览" })).toBeEnabled();
    await openLottery();
    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("正在抽取"));
    await user.click(screen.getByRole("button", { name: "停止" }));
    expect(invoke).toHaveBeenCalledWith("stop_lottery_draw");
    expect(screen.getByRole("button", { name: "正在停止…" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "工坊总览" })).toBeDisabled();

    await act(async () => {
      status = { status: "stopped" };
      emitStatus();
    });
    expect(screen.getByRole("status")).toHaveTextContent("已停止");
    expect(screen.getByRole("button", { name: "工坊总览" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "开始抽取" }));
    await act(async () => {
      status = { status: "error", message: "设备已断开，请重新连接后开始" };
      emitStatus();
    });
    expect(screen.getByRole("alert")).toHaveTextContent("设备已断开，请重新连接后开始");
    expect(screen.getByRole("button", { name: "开始抽取" })).toBeEnabled();
  });

  it.each(["抓包已停止", "无法确认 Reqable 抓包已停止，请在设备上手动关闭抓包"])("restores navigation after the capture stop attempt ends with %s", async message => {
    const menu = new Map<string, () => void>();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      menu.set(event, () => handler({ event, id: 0, payload: null } as Parameters<typeof handler>[0]));
      return () => {};
    });
    installAppMock("project-1");
    let workspace: PacketCaptureWorkspace = {
      capture: { phase: "waiting", serial: "device", message: "等待游戏响应", warnings: [], retryAfterMs: 1000 },
      history: { records: [], defaultRecordId: null },
    };
    const appInvoke = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "get_packet_capture_workspace") return workspace;
      if (command === "stop_packet_capture") {
        const stopped = message === "抓包已停止";
        workspace = { ...workspace, capture: { ...workspace.capture, phase: stopped ? "idle" : "error", serial: stopped ? null : "device", message } };
        if (!stopped) throw message;
        return;
      }
      return appInvoke(command, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await act(async () => menu.get("packet-capture-requested")?.());
    expect(await screen.findByText("等待游戏响应")).toBeInTheDocument();
    const nav = within(screen.getByRole("navigation", { name: "工坊导航" }));
    for (const button of nav.getAllByRole("button")) expect(button).toBeDisabled();
    expect(screen.getByRole("button", { name: "达·芬奇工房" })).toBeDisabled();
    const gear = screen.getByRole("button", { name: "打开设置" });
    expect(gear).toBeDisabled();
    expect(gear).toHaveAttribute("title", "正在同步或抓包，停止后可打开设置");
    expect(gear).toHaveAttribute("aria-description", gear.title);
    await act(async () => menu.get("settings-requested")?.());
    expect(screen.queryByRole("main", { name: "设置" })).not.toBeInTheDocument();
    for (const name of ["返回", "CV 调试"]) {
      expect(screen.getByRole("button", { name })).toBeDisabled();
      await user.click(screen.getByRole("button", { name }));
    }
    const profileSettings = await revealSettings(user);
    expect(profileSettings).toBeDisabled();
    expect(profileSettings).toHaveAttribute("aria-description", gear.title);
    expect(profileSettings).toHaveAttribute("title", gear.title);
    await user.keyboard("{Escape}");
    await act(async () => menu.get("resource-manager-requested")?.());
    expect(screen.getByRole("main", { name: "抓包" })).toBeVisible();
    expect(screen.queryByText("资源管理")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "停止" }));
    expect(await screen.findByText(message)).toBeInTheDocument();
    await waitFor(() => {
      for (const name of ["工坊总览", "编队出击", "迦勒底同步"]) expect(nav.getByRole("button", { name })).toBeEnabled();
      for (const name of ["推图", "自动排程"]) expect(nav.getByRole("button", { name })).toBeDisabled();
      expect(screen.getByRole("button", { name: "打开设置" })).toBeEnabled();
      for (const name of ["返回", "CV 调试"]) expect(screen.getByRole("button", { name })).toBeEnabled();
    });
    expect(await revealSettings(user)).toBeEnabled();
    await user.keyboard("{Escape}");
    await act(async () => menu.get("resource-manager-requested")?.());
    expect(await screen.findByRole("button", { name: "资源管理" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(screen.getByRole("main", { name: "抓包" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(screen.queryByRole("main", { name: "抓包" })).not.toBeInTheDocument();
  });


  it("reloads catalogs when a shared runtime update follows an asset update", async () => {
    installAppMock("project-1");
    let updated: Parameters<typeof listen>[1] | undefined;
    let runtimeUpdated: Parameters<typeof listen>[1] | undefined;
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "catalogs-updated") {
        updated = handler;
        return unlisten;
      }
      if (event === "runtime-updated") runtimeUpdated = handler;
      return () => {};
    });
    const { unmount } = renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );
    await screen.findByText("第一套");
    const calls = () => vi.mocked(invoke).mock.calls.filter(([command]) =>
      command === "get_servants" || command === "get_craft_essences");
    expect(calls()).toHaveLength(2);
    await act(async () => {
      updated?.({ event: "catalogs-updated", id: 1, payload: null });
      runtimeUpdated?.({ event: "runtime-updated", id: 2, payload: null });
    });
    expect(calls()).toHaveLength(4);
    expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "get_mystic_codes")).toHaveLength(2);
    unmount();
    await act(async () => {});
    expect(unlisten).toHaveBeenCalledOnce();
  });


  it("clears a missing servants.json error only after an imported catalog loads successfully", async () => {
    const options = { catalogError: "读取汇总资源失败 (catalogs/servants.json): 文件不存在" };
    installAppMock("project-1", options);
    let updated: Parameters<typeof listen>[1] | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "catalogs-updated") updated = handler;
      return () => {};
    });
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    expect(await screen.findByText("加载从者数据失败")).toBeInTheDocument();
    expect(screen.getByText(new RegExp("servants.json"))).toBeInTheDocument();

    // A package that still lacks the catalog must retain the real error.
    await act(async () => {
      updated?.({ event: "catalogs-updated", id: 1, payload: null });
    });
    expect(screen.getByText("加载从者数据失败")).toBeInTheDocument();

    options.catalogError = "";
    await act(async () => {
      updated?.({ event: "catalogs-updated", id: 2, payload: null });
    });
    expect(screen.queryByText("加载从者数据失败")).not.toBeInTheDocument();
    expect(screen.queryByText(new RegExp("servants.json"))).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "指令设置" })).toBeInTheDocument();
  });


  it("loads catalogs when resources are installed through settings while setup is incomplete", async () => {
    const options = { resourcesInstalled: false };
    installAppMock("project-1", options);
    let updated: Parameters<typeof listen>[1] | undefined;
    let openResources: Parameters<typeof listen>[1] | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "catalogs-updated") updated = handler;
      if (event === "resource-manager-requested") openResources = handler;
      return () => {};
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("资源管理");
    await act(async () => {
      openResources?.({ event: "resource-manager-requested", id: 1, payload: null });
    });
    await screen.findByRole("main", { name: "设置" });

    options.resourcesInstalled = true;
    await act(async () => {
      updated?.({ event: "catalogs-updated", id: 2, payload: null });
    });
    expect(invoke).toHaveBeenCalledWith("get_servants");
    expect(invoke).toHaveBeenCalledWith("get_craft_essences");
    await user.click(await screen.findByRole("button", { name: "关闭设置" }));
    await openFormation();
    expect(await screen.findByRole("button", { name: "指令设置" })).toBeInTheDocument();
  });


  it.each(["startup", "settings"])("allows packet capture during a required resource upgrade from %s", async entry => {
    const options = { resourcesInstalled: entry === "settings", runtimeInstalled: true, assetVersion: entry === "settings" ? 19 : 18 };
    installAppMock("project-1", options);
    const baseInvoke = vi.mocked(invoke).getMockImplementation()!;
    let finishDownload!: () => void;
    const menu = new Map<string, () => void>();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      menu.set(event, () => handler({ event, id: 0, payload: null } as Parameters<typeof handler>[0]));
      return () => {};
    });
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "download_asset_bundles") {
        return new Promise(resolve => {
          finishDownload = () => {
            options.resourcesInstalled = true;
            options.assetVersion = 19;
            resolve({ installed: true, installedVersion: 19 });
          };
        });
      }
      return baseInvoke(command, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    if (entry === "settings") {
      await screen.findByText("第一套");
      options.resourcesInstalled = false;
      options.assetVersion = 18;
      await act(async () => menu.get("resource-manager-requested")?.());
      const assets = within(await screen.findByRole("region", { name: "素材包" }));
      await assets.findByText(/v18 → v19/);
    } else {
      await screen.findByText("需要更新素材包 v18 → v19");
    }
    expect(await revealSettings(user)).toBeEnabled();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "操作日志" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "在线更新" }));
    await act(async () => menu.get("packet-capture-requested")?.());
    expect(await screen.findByRole("main", { name: "抓包" })).toBeVisible();
    await waitFor(() => expect(screen.getByRole("button", { name: "返回" })).toBeEnabled());
    expect(await revealSettings(user)).toBeEnabled();
    await user.keyboard("{Escape}");
    expect(invoke).not.toHaveBeenCalledWith("cancel_resource_downloads");
    await act(async () => finishDownload());
    expect(await screen.findByRole("main", { name: "抓包" })).toBeVisible();
    await waitFor(() => expect(screen.getByRole("button", { name: "返回" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(screen.getByRole("main", { name: "工坊总览" })).toBeVisible();
  });


  it("waits for startup migration before initializing projects", async () => {
    installAppMock(null);
    const { rerender } = renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} startupReady={false} />,
    );
    expect(invoke).not.toHaveBeenCalledWith("ensure_default_project");
    expect(invoke).not.toHaveBeenCalledWith("list_projects");
    rerender(<App theme="light" themePreference="light" onThemeChange={vi.fn()} startupReady />);
    expect(await screen.findByText("第一套")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("ensure_default_project");
  });


  it("shows environment setup progress in the normal operation log and removes its listener", async () => {
    let logHandler: ((message: string, level: "info" | "warn") => void) | undefined;
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "operation-log") {
        logHandler = (message, level) => handler({ event, id: 0, payload: { message, level } } as Parameters<typeof handler>[0]);
        return unlisten;
      }
      return () => {};
    });
    installAppMock("project-1");
    const user = userEvent.setup();
    const view = renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    act(() => {
      logHandler?.("正在安装并验证系统证书…", "info");
      logHandler?.("抓包环境配置失败：无法取得 root 权限", "warn");
    });
    await user.click(screen.getByRole("button", { name: /操作日志/ }));
    expect(screen.getByText("正在安装并验证系统证书…")).toBeInTheDocument();
    expect(screen.getByText("抓包环境配置失败：无法取得 root 权限")).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: /显示调试/ })).not.toBeChecked();
    view.unmount();
    await act(async () => {});
    expect(unlisten).toHaveBeenCalledOnce();
  });


  it("routes runtime diagnostics into the hidden debug operation log", async () => {
    let debugLogHandler: ((message: string) => void) | null = null;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "operation-debug-log") {
        debugLogHandler = (message) =>
          handler({
            event: "operation-debug-log",
            id: 0,
            payload: { message },
          } as Parameters<typeof handler>[0]);
      }
      return () => {};
    });
    installAppMock("project-1");
    const user = userEvent.setup();

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    act(() => {
      debugLogHandler?.(
        "[mash-cv stderr] [scrcpy] first frame decoded (1920x1080)"
      );
    });

    await user.click(screen.getByRole("button", { name: /操作日志/ }));
    expect(
      screen.queryByText("[mash-cv stderr] [scrcpy] first frame decoded (1920x1080)")
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole("checkbox", { name: /显示调试/ }));
    expect(
      screen.getByText("[mash-cv stderr] [scrcpy] first frame decoded (1920x1080)")
    ).toBeInTheDocument();
  });


  it("opens resource management from the menu event and returns to the team page", async () => {
    let resourceHandler: (() => void) | null = null;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "resource-manager-requested") {
        resourceHandler = () =>
          handler({
            event: "resource-manager-requested",
            id: 0,
            payload: null,
          } as Parameters<typeof handler>[0]);
      }
      return () => {};
    });
    installAppMock("project-1");
    const user = userEvent.setup();

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    await openFormation();
    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await act(async () => {
      resourceHandler?.();
    });

    expect(await screen.findByText("CV 运行时")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "关闭设置" }));

    expect(invoke).toHaveBeenCalledWith("cancel_resource_downloads");
    expect(await screen.findByText("第一套")).toBeInTheDocument();
  });

  it.each(["startup", "manual"] as const)("offers release notes for an available update after a %s check", async (source) => {
    const checkManually = captureManualUpdateCheck();
    installAppMock("project-1", { autoCheckOnStartup: source === "startup" });
    const notes = "v0.8.0\n\n### 修复\n\n- **启动问题**\n  - 改进 `mash` 启动流程。\n\nv0.7.27\n\n1. 提升识别稳定性。";
    vi.mocked(checkApplicationUpdate).mockResolvedValue({
      version: "0.8.0",
      currentVersion: "0.7.26",
      body: notes,
      canInstall: true,
      source: "updater",
      releaseUrl: "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/tag/v0.8.0",
      close: vi.fn().mockResolvedValue(undefined),
    });
    const user = userEvent.setup();

    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    if (source === "manual") {
      expect(screen.queryByRole("button", { name: "更新日志" })).not.toBeInTheDocument();
      await act(async () => checkManually());
    } else {
      expect(screen.queryByRole("region", { name: "更新日志" })).not.toBeInTheDocument();
      await user.click(await screen.findByRole("button", { name: "查看更新日志" }));
    }
    expect(screen.getByRole("region", { name: "新版本提醒" })).toHaveTextContent("应用内一键更新");

    const panel = await screen.findByRole("region", { name: "更新日志" });
    const log = within(panel);
    expect(log.getAllByRole("heading", { level: 2 }).map((heading) => heading.textContent))
      .toEqual(["v0.8.0", "v0.7.27"]);
    expect(log.getByRole("heading", { name: "修复" })).toBeVisible();
    const parentItem = log.getByText("启动问题").closest("li");
    expect(parentItem).toBeInTheDocument();
    expect(log.getByText("启动问题").tagName).toBe("STRONG");
    expect(log.getByText("mash").tagName).toBe("CODE");
    expect(parentItem?.querySelector("ul li")).toHaveTextContent("改进 mash 启动流程。");
    expect(log.getByText("提升识别稳定性。").closest("ol")).toBeInTheDocument();
    const tab = screen.getByRole("button", { name: "更新日志" });
    expect(tab).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "操作日志" }));
    expect(panel).not.toBeInTheDocument();
    await user.click(tab);
    expect(screen.getByRole("region", { name: "更新日志" })).toBeVisible();
    expect(screen.queryByRole("button", { name: "关闭操作日志" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "关闭更新日志" }));
    expect(tab).toHaveAttribute("aria-pressed", "false");
  });

  it.each(["startup", "manual"] as const)("keeps the release notes tab hidden when a %s check finds no update", async (source) => {
    const checkManually = captureManualUpdateCheck();
    installAppMock("project-1", { autoCheckOnStartup: source === "startup" });

    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    if (source === "manual") {
      await act(async () => checkManually());
      expect(screen.getByText("当前已是最新版本")).toBeVisible();
    } else {
      await waitFor(() => expect(checkApplicationUpdate).toHaveBeenCalled());
    }
    expect(screen.queryByRole("button", { name: "更新日志" })).not.toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "更新日志" })).not.toBeInTheDocument();
  });


  it("allows command setup when custom card rules reference removed servants", async () => {
    const user = userEvent.setup();
    const slots = createInitialProjectSlots();
    slots[0] = { ...slots[0], servantId: 1 };
    const invalidProject: Project = {
      id: "project-invalid-rule",
      name: "失效规则",
      advancedMode: true,
      slots,
      grandCardStrategy: {
        customRules: [
          {
            id: "rule_1",
            name: "自定义规则",
            slots: [
              { servantId: 999, kind: "any", color: "buster" },
              { servantId: 1, kind: "any", color: "any" },
              { servantId: 1, kind: "np", color: "buster" },
            ],
          },
        ],
      },
    };
    mockInvoke(async (cmd: string) => {
      switch (cmd) {
        case "get_packet_capture_workspace":
        return { capture: { phase: "idle", serial: null, message: "", warnings: [], retryAfterMs: 1000 }, history: { records: [], defaultRecordId: null } };
      case "setup_packet_capture":
        return { serial: "device", packageName: "com.bilibili.fatego", reqableVersion: "3.3.5", message: "环境配置完成" };
      case "get_runtime_status":
        case "get_asset_bundle_status":
          return { installed: true };
        case "get_servants":
          return [
            {
              id: 1,
              variantKey: "1",
              name_cn: "甲",
              name_jp: "甲",
              name_en: "A",
              class: "Saber",
              rarity: 5,
              noblePhantasmCard: "buster",
            },
          ];
        case "get_craft_essences":
          return [];
        case "list_projects":
          return [invalidProject];
        case "get_grand_class_definitions":
          return [];
        case "get_active_project_id":
          return invalidProject.id;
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

    await openFormation();
    expect(await screen.findByText("失效规则")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "指令设置" }));

    await user.click(await screen.findByRole("button", { name: "冠位高级设置" }));
    expect(await screen.findByText("冠位配置")).toBeInTheDocument();
    expect(screen.queryByText("需要修复出牌规则")).not.toBeInTheDocument();
  });
});
