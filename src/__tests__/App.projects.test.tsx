
import { act,screen } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen } from "@tauri-apps/api/event";


import { beforeEach,describe,expect,it,vi } from "vitest";

import App from "../App";

import { renderWithTheme } from "../test/renderWithTheme";

import { createInitialProjectSlots } from "../features/team/projectSlots";

import type { Project } from "../types/project";



import { checkApplicationUpdate } from "../features/settings/applicationUpdate";

import { installAppMock, openFormation } from "./helpers/AppFixtures";

import { revealSettings } from "./helpers/AppFixtures";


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


  it("opens the last selected project on startup", async () => {
    installAppMock("project-2");

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第二套")).toBeInTheDocument();
    await openFormation();
    expect(screen.getByRole("button", { name: "第二套" })).toBeVisible();
  });


  it("blocks command navigation when no project is available", async () => {
    installAppMock(null, { projectList: [] });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    const next = await screen.findByRole("button", { name: "指令设置" });
    expect(next).toBeDisabled();
    await user.click(next);
    expect(screen.queryByRole("heading", { name: "指令" })).not.toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("load_command_editor", expect.anything());
    expect(screen.getByRole("button", { name: "主页" })).toBeEnabled();
  });


  it("falls back to the first project when the saved project no longer exists", async () => {
    installAppMock("missing-project");

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await openFormation();
    expect(screen.getByRole("button", { name: "第一套" })).toBeVisible();
  });


  it("stops an MCP battle from the shared status panel", async () => {
    let onMcpBattleStart: Parameters<typeof listen>[1] | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "mcp-battle-started") onMcpBattleStart = handler;
      return () => {};
    });
    installAppMock("project-1", { battleStartPanel: "runStatus" });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");

    await act(async () => onMcpBattleStart?.({ event: "mcp-battle-started", id: 0, payload: null }));
    await user.click(screen.getByRole("button", { name: "停止战斗" }));

    expect(invoke).toHaveBeenCalledWith("stop_automation");
    expect(invoke).not.toHaveBeenCalledWith("start_automation", expect.anything());
  });


  it("keeps the project selected while an external project refresh is pending", async () => {
    let onExternalProjectsUpdated: Parameters<typeof listen>[1] | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "external-projects-updated") onExternalProjectsUpdated = handler;
      return () => {};
    });
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    await screen.findByText("第一套");

    const mock = vi.mocked(invoke).getMockImplementation()!;
    let finishRefresh: (list: Project[]) => void = () => {};
    const refreshedProjects = new Promise<Project[]>((resolve) => { finishRefresh = resolve; });
    vi.mocked(invoke).mockImplementation(((command, args) =>
      command === "list_projects" ? refreshedProjects : mock(command, args)
    ) as typeof invoke);
    await act(async () => onExternalProjectsUpdated?.({
      event: "external-projects-updated", id: 0, payload: null,
    }));
    await user.click(screen.getByRole("button", { name: "第一套" }));
    await user.type(screen.getByRole("textbox", { name: "搜索队伍" }), "第二");
    await user.click(screen.getByRole("button", { name: /^普通 第二套/ }));

    await act(async () => finishRefresh([
      ...projects,
      { id: "project-3", name: "MCP 编队", slots: createInitialProjectSlots() },
    ]));

    expect(screen.getByRole("button", { name: "第二套" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "第二套" }));
    await user.clear(screen.getByRole("textbox", { name: "搜索队伍" }));
    expect(screen.getByRole("button", { name: /^普通 MCP 编队/ })).toBeVisible();
  });


  it("keeps the shared operation log collapsed when CE automation starts", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /操作日志/ }));
    expect(
      screen.getByRole("button", { name: "关闭操作日志" })
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "礼装强化" }));
    await user.click(
      await screen.findByRole("button", { name: "开始制作丸子" })
    );

    expect(
      screen.queryByRole("button", { name: "关闭操作日志" })
    ).not.toBeInTheDocument();
  });


  it("shares formation party selection and settings on the rank-up quest page", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: "强化任务" }));
    await user.click(await screen.findByRole("button", { name: "第一套" }));
    await user.type(screen.getByRole("textbox", { name: "搜索队伍" }), "第二");
    await user.click(screen.getByRole("button", { name: /^普通 第二套/ }));
    expect(invoke).toHaveBeenCalledWith("set_active_project_id", { activeProjectId: "project-2" });
    expect(screen.getByRole("button", { name: "第二套" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "队伍操作" }));
    await user.click(screen.getByRole("menuitem", { name: "队伍设置" }));
    expect(screen.getByRole("dialog", { name: "队伍设置" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "关闭队伍设置" }));
    expect(screen.getByRole("heading", { name: "强化任务" })).toBeInTheDocument();
  });


  it("shows the saved teapot state as text and enters run settings from the formation wheel", async () => {
    installAppMock("wheel-team", { projectList: [{
      id: "wheel-team", name: "转盘测试", slots: createInitialProjectSlots(), useTeapot: true,
    }] });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    await screen.findByText("转盘测试");
    expect(screen.getByRole("switch", { name: "自动使用茶壶", checked: true })).toHaveTextContent("开");
    await user.click(screen.getByRole("button", { name: "编队，切换页面" }));
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("option", { name: "出击", selected: true })).toBeVisible();
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("heading", { name: "运行设置" })).toBeVisible();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === "start_automation")).toBe(false);
  });


  it("opens settings as a page, switches sections and returns to the selected project", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    await openFormation();
    expect(await screen.findByText("第一套")).toBeInTheDocument();

    const settingsItem = await revealSettings(user);
    expect(screen.queryByRole("main", { name: "设置" })).not.toBeInTheDocument();
    expect(screen.getByText("第一套")).toBeVisible();
    await user.click(settingsItem);

    expect(await screen.findByRole("heading", { name: "外观" })).toBeInTheDocument();
    expect(screen.getByRole("main", { name: "设置" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByText("第一套")).not.toBeVisible();
    expect(screen.getByRole("button", { name: "基础设置" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "阈值设置" }));

    expect(
      await screen.findByText("此处为全局设置；若只想针对某个队伍进行设置，请前往队伍设置页面。")
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "队伍管理" }));

    expect(await screen.findByRole("button", { name: "导入队伍" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "导出队伍" })).toBeInTheDocument();
    expect(screen.getByText("第一套")).not.toBeVisible();

    await user.click(screen.getByRole("button", { name: "资源管理" }));

    expect(await screen.findByText("CV 运行时")).toBeInTheDocument();
    expect(screen.getByText("CV 运行时")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(await screen.findByText("第一套")).toBeInTheDocument();
    expect(screen.queryByRole("main", { name: "设置" })).not.toBeInTheDocument();
  });
});
