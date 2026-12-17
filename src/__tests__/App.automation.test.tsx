
import { act, screen, waitFor, within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen } from "@tauri-apps/api/event";


import { beforeEach,describe,expect,it,vi } from "vitest";

import App from "../App";

import { renderWithTheme } from "../test/renderWithTheme";





import { checkApplicationUpdate } from "../features/settings/applicationUpdate";

import { installAppMock, openFormation } from "./helpers/AppFixtures";

import { revealSettings } from "./helpers/AppFixtures";





vi.mock("../features/settings/applicationUpdate", () => ({
  checkApplicationUpdate: vi.fn(async () => null),
}));
async function expectTaskNavigationLocked(user: ReturnType<typeof userEvent.setup>, stop: HTMLElement) {
  const nav = within(screen.getByRole("navigation", { name: "工坊导航" }));
  for (const button of nav.getAllByRole("button")) expect(button).toBeDisabled();
  expect(screen.getByRole("button", { name: "达·芬奇工房" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "打开设置" })).toBeEnabled();
  await user.click(nav.getByRole("button", { name: "工坊总览" }));
  expect(stop).toBeVisible();
  expect(stop).toBeEnabled();
}

function expectTaskNavigationUnlocked(cn = false) {
  const nav = within(screen.getByRole("navigation", { name: "工坊导航" }));
  for (const button of nav.getAllByRole("button")) {
    if (!cn && ["0 AP 清理", "自动排程"].includes(button.textContent ?? "")) {
      expect(button).toBeDisabled();
    } else {
      expect(button).toBeEnabled();
    }
  }
  expect(screen.getByRole("button", { name: "达·芬奇工房" })).toBeEnabled();
}

describe("App active project restore", () => {

  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(listen).mockReset();
    vi.mocked(listen).mockResolvedValue(() => {});
    vi.mocked(checkApplicationUpdate).mockResolvedValue(null);
  });


  it("switches operation-log and run-status panels exclusively", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /操作日志/ }));
    expect(screen.getByRole("button", { name: "关闭操作日志" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "运行状态" }));
    expect(screen.queryByRole("button", { name: "关闭操作日志" })).not.toBeInTheDocument();
    expect(screen.getByText("尚无运行记录")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /操作日志/ }));
    expect(screen.queryByText("尚无运行记录")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "关闭操作日志" })).toBeInTheDocument();
  });


  it("blocks top navigation only until the command editor finishes loading", async () => {
    installAppMock("project-1");
    let finishLoading!: () => void;
    const loading = new Promise<void>(resolve => { finishLoading = resolve; });
    const original = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "load_command_editor") await loading;
      return original(cmd, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="system" onThemeChange={vi.fn()} />);
    await openFormation(user);
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: "指令设置" }));
    const runSettings = await screen.findByRole("button", { name: "运行设置" });
    expect(invoke).toHaveBeenCalledWith("load_command_editor", { projectId: "project-1", advanced: false });
    const home = screen.getByRole("button", { name: "工坊总览" });
    await waitFor(() => expect(home).toBeDisabled());
    expect(screen.getByRole("button", { name: "达·芬奇工房" })).toBeDisabled();
    await user.click(home);
    expect(runSettings).toBeDisabled();
    await act(async () => { finishLoading(); });
    expect(runSettings).toBeEnabled();
    expectTaskNavigationUnlocked();
  });

  it("opens run settings from commands and returns to commands without starting a task", async () => {
    installAppMock("project-2");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);

    await openFormation();
    await screen.findByText("第二套");
    await user.click(screen.getByRole("button", { name: "指令设置" }));
    const runSettingsButton = await screen.findByRole("button", { name: "运行设置" });
    expect(screen.queryByRole("button", { name: "开始任务" })).not.toBeInTheDocument();
    await user.click(runSettingsButton);

    expect(screen.getByRole("heading", { name: "运行设置" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "编队出击" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "开始任务" })).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("start_automation", expect.anything());
    await user.click(screen.getByRole("button", { name: "返回" }));

    expect(screen.getByRole("heading", { name: "指令" })).toBeInTheDocument();
    expect(screen.getByText("第二套")).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "运行设置" })).toBeEnabled();
  });


  it("preserves running controls and stop-after-round when returning from settings", async () => {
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
    const stopButton = screen.getByRole("button", { name: "停止任务" });
    await expectTaskNavigationLocked(user, stopButton);
    await user.click(screen.getByRole("button", { name: "运行完当前轮次后停止" }));
    await user.click(await revealSettings(user));
    expect(await screen.findByRole("main", { name: "设置" })).toBeVisible();
    expect(stopButton).not.toBeVisible();
    expect(screen.queryByRole("button", { name: "开始任务" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "停止任务" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(screen.getByRole("button", { name: "停止任务" })).toBe(stopButton);
    expect(screen.getByRole("button", { name: "本轮结束后将停止" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "返回" })).toBeDisabled();
    await user.click(stopButton);
    expect(invoke).toHaveBeenCalledWith("stop_automation");
    expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "start_automation")).toHaveLength(1);
    expect(stopButton).toBeEnabled();
    await act(async () => {
      for (const handler of handlers) handler({
        event: "automation-status", id: 0,
        payload: { status: "idle", state: "Idle", currentScreen: "Unknown", message: "任务结束" },
      });
    });
    expect(screen.getByRole("button", { name: "开始任务" })).toBeEnabled();
    expectTaskNavigationUnlocked();
  });


  it("preserves a running summon task when returning from settings", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: "友情点召唤" }));
    await user.click(await screen.findByRole("button", { name: "开始" }));
    await user.click(await revealSettings(user));
    await screen.findByRole("main", { name: "设置" });
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(screen.queryByRole("button", { name: "开始" })).not.toBeInTheDocument();
    const stop = screen.getByRole("button", { name: "停止" });
    expect(stop).toBeEnabled();
    await expectTaskNavigationLocked(user, stop);
    await user.click(stop);
    expect(invoke).toHaveBeenCalledWith("stop_friend_point_summon_automation");
    expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "start_friend_point_summon_automation")).toHaveLength(1);
  });


  it.each([
    ["友情点召唤", "开始", "friend-point-summon-automation-status", "stop_friend_point_summon_automation"],
    ["礼装强化", "开始制作丸子", "craft-essence-enhancement-automation-status", "stop_craft_essence_enhancement_automation"],
    ["强化任务", "开始强化任务", "automation-status", "stop_automation"],
  ])("keeps %s mounted through a stop request and releases navigation on completion", async (page, start, event, stopCommand) => {
    const handlers = new Set<Parameters<typeof listen>[1]>();
    vi.mocked(listen).mockImplementation(async (name, handler) => {
      if (name === event) handlers.add(handler);
      return () => { handlers.delete(handler); };
    });
    installAppMock("project-1", { battleStartPanel: "none", server: "CN" });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="system" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: page }));
    if (page === "强化任务") {
      await user.click(await screen.findByRole("radio", { name: "按顺序完成所有强化任务" }));
    }
    await user.click(await screen.findByRole("button", { name: start }));
    const stop = await screen.findByRole("button", { name: "停止" });
    await expectTaskNavigationLocked(user, stop);
    if (page === "礼装强化") {
      await user.click(screen.getByRole("button", { name: "打开设置" }));
      await user.click(await screen.findByRole("button", { name: "关闭设置" }));
      expect(screen.getByRole("button", { name: "停止" })).toBe(stop);
      await expectTaskNavigationLocked(user, stop);
    }
    await user.click(stop);
    expect(invoke).toHaveBeenCalledWith(stopCommand);
    expect(screen.getByRole("button", { name: "工坊总览" })).toBeDisabled();
    await act(async () => {
      for (const handler of handlers) handler({
        event, id: 0, payload: { status: "finished", message: "任务结束" },
      });
    });
    expect(screen.getByRole("button", { name: start })).toBeEnabled();
    expectTaskNavigationUnlocked(true);
  });

  it("unlocks navigation when starting a summon fails", async () => {
    installAppMock("project-1", { battleStartPanel: "none" });
    const original = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "start_friend_point_summon_automation") throw new Error("设备离线");
      return original(cmd, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="system" onThemeChange={vi.fn()} />);
    await user.click(await screen.findByRole("button", { name: "友情点召唤" }));
    await user.click(await screen.findByRole("button", { name: "开始" }));
    expect(invoke).toHaveBeenCalledWith("start_friend_point_summon_automation");
    expect(await screen.findByRole("button", { name: "开始" })).toBeEnabled();
    expectTaskNavigationUnlocked();
  });

  it("opens the configured run-status panel when battle automation starts", async () => {
    installAppMock("project-1", { battleStartPanel: "runStatus" });
    const user = userEvent.setup();
    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    await openFormation();
    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "指令设置" }));
    await user.click(await screen.findByRole("button", { name: "运行设置" }));
    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    expect(screen.getByRole("button", { name: "返回" })).toBeDisabled();

    expect(screen.getByRole("button", { name: "关闭运行状态" })).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "关闭操作日志" })
    ).not.toBeInTheDocument();
  });


  it.each([[12, "0 次 / 12 次"], [null, "0 次"]] as const)("shows the MCP battle run count for %s", async (maxRuns, text) => {
    let onMcpBattleStart: Parameters<typeof listen>[1] | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "mcp-battle-started") onMcpBattleStart = handler;
      return () => {};
    });
    installAppMock("project-1", { battleStartPanel: "runStatus" });
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");

    expect(onMcpBattleStart).toBeDefined();
    await act(async () => onMcpBattleStart?.({ event: "mcp-battle-started", id: 0, payload: maxRuns }));

    expect(screen.getByRole("button", { name: "关闭运行状态" })).toBeVisible();
    expect(screen.getByText(text)).toBeVisible();
  });


  it("keeps both bottom panels collapsed when battle automation starts with no popup", async () => {
    installAppMock("project-1", { battleStartPanel: "none" });
    const user = userEvent.setup();
    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    await openFormation();
    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "指令设置" }));
    await user.click(await screen.findByRole("button", { name: "运行设置" }));
    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    expect(
      screen.queryByRole("button", { name: "关闭运行状态" })
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "关闭操作日志" })
    ).not.toBeInTheDocument();
  });


  it("opens the independent friend point summon page", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "友情点召唤" }));

    expect(
      screen.getByRole("button", { name: "开始" })
    ).toBeInTheDocument();
    expect(
      screen.getByText("100 次召唤")
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(screen.getByRole("main", { name: "工坊总览" })).toBeInTheDocument();
  });


  it.each(["日服", "国服"])("opens Interlude automation from the %s overview", async (server) => {
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    if (server === "国服") {
      await user.click(screen.getByRole("button", { name: "日服" }));
      await user.click(await screen.findByRole("menuitemradio", { name: "国服" }));
      await screen.findByRole("button", { name: "国服" });
    }
    await user.click(screen.getByRole("button", { name: "幕间物语" }));
    expect(await screen.findByRole("heading", { name: "幕间物语" })).toBeInTheDocument();
    await user.click(screen.getByRole("radio", { name: "按顺序完成所有幕间物语" }));
    await user.click(screen.getByRole("button", { name: "开始幕间物语" }));
    expect(invoke).toHaveBeenCalledWith("start_interlude_automation", expect.objectContaining({
      workflow: { mode: "all", captureId: null, candidateId: null },
    }));
  });


  it("starts on the workshop overview and keeps formation highlighted through command setup", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);

    const home = await screen.findByRole("main", { name: "工坊总览" });
    const nav = within(screen.getByRole("navigation", { name: "工坊导航" }));
    expect(nav.getByRole("button", { name: "工坊总览" })).toHaveAttribute("aria-current", "page");
    expect(nav.getAllByRole("button").map(button => button.textContent)).toEqual(["工坊总览", "0 AP 清理", "编队出击", "自动排程", "迦勒底同步"]);
    expect(within(home).getByText("第一套")).toBeVisible();
    expect(within(home).getByRole("heading", { name: "当前编队 · 自动出击" })).toBeVisible();
    expect(screen.queryByRole("button", { name: "指令设置" })).not.toBeInTheDocument();
    await user.click(within(home).getByRole("button", { name: "强化任务" }));
    expect(await screen.findByRole("heading", { name: "强化任务" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(screen.getByRole("main", { name: "工坊总览" })).toBeVisible();
    await openFormation(user);
    expect(await screen.findByText("第一套")).toBeVisible();
    expect(screen.getByRole("button", { name: "主页" })).toBeEnabled();
    for (const label of ["友情点抽取", "强化概念礼装", "强化任务", "强化从者"]) {
      expect(screen.queryByRole("button", { name: label })).not.toBeInTheDocument();
    }
    await user.click(screen.getByRole("button", { name: "指令设置" }));
    expect(nav.getByRole("button", { name: "编队出击" })).toHaveAttribute("aria-current", "page");
    await user.click(await screen.findByRole("button", { name: "队伍操作" }));
    expect(screen.queryByRole("menuitem", { name: "主页" })).not.toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "队伍设置" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "返回队伍" }));
    await user.click(screen.getByRole("button", { name: "主页" }));
    expect(screen.getByRole("main", { name: "工坊总览" })).toBeInTheDocument();
  });


  it("opens the self-check dialog from the menu event", async () => {
    let selfCheckHandler: (() => void) | null = null;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "self-check-requested") {
        selfCheckHandler = () =>
          handler({
            event: "self-check-requested",
            id: 0,
            payload: null,
          } as Parameters<typeof handler>[0]);
      }
      return () => {};
    });
    installAppMock("project-1");

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await act(async () => {
      selfCheckHandler?.();
    });

    expect(invoke).toHaveBeenCalledWith("get_self_check_status");
    expect(await screen.findByText("自检结果")).toBeInTheDocument();
    expect(screen.getByText("0.5.4")).toBeInTheDocument();
    expect(screen.getByText("2026.05.08-runtime1")).toBeInTheDocument();
    expect(screen.getByText("v2 / 目标 v2")).toBeInTheDocument();
    expect(await screen.findByText("3 骑")).toBeInTheDocument();
    expect(await screen.findByText("5 张")).toBeInTheDocument();
  });


  it("shows self-check failures in the dialog", async () => {
    let selfCheckHandler: (() => void) | null = null;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "self-check-requested") {
        selfCheckHandler = () =>
          handler({
            event: "self-check-requested",
            id: 0,
            payload: null,
          } as Parameters<typeof handler>[0]);
      }
      return () => {};
    });
    installAppMock("project-1", { selfCheckError: "boom" });

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await act(async () => {
      selfCheckHandler?.();
    });

    expect(await screen.findByText(/自检失败：Error: boom/)).toBeInTheDocument();
  });
});
