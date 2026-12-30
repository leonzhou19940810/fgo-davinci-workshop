import { describe,expect,it,vi } from "vitest";

import { act,fireEvent,screen,waitFor } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";




import type { Project } from "../../../types/project";





import { mockProjectCommands } from "./helpers/BattlePageFixtures";

import { renderBattlePage } from "./helpers/BattlePageFixtures";

import { PROJECT } from "./helpers/BattlePageFixtures";



describe("BattlePage", () => {


  it("requests the shared operation log after start", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    const callbacks = renderBattlePage(PROJECT);

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    expect(callbacks.onAutomationStart).toHaveBeenCalledTimes(1);
  });


  it("shows stop-after-current only while running and selects it after a successful request", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      const typedArgs = args as { project?: Project } | undefined;
      if (cmd === "update_project") {
        return typedArgs?.project ?? null;
      }
      return null;
    });
    const { finishRun } = renderBattlePage(PROJECT);

    expect(screen.queryByRole("button", { name: "运行完当前轮次后停止" })).not.toBeInTheDocument();
    await user.click(await screen.findByRole("button", { name: "开始任务" }));
    expect(screen.getByRole("button", { name: "返回" })).toBeDisabled();
    const stopAfterCurrentButton = screen.getByRole("button", {
      name: "运行完当前轮次后停止",
    });
    await user.click(stopAfterCurrentButton);

    await waitFor(() => {
      expect(stopAfterCurrentButton).toBeDisabled();
      expect(stopAfterCurrentButton).toHaveAccessibleName("本轮结束后将停止");
      expect(stopAfterCurrentButton).toHaveAttribute("aria-pressed", "true");
      expect(invoke).toHaveBeenCalledWith("stop_automation_after_current");
    });

    await user.click(screen.getByRole("button", { name: "停止任务" }));
    act(() => finishRun());
    await screen.findByRole("button", { name: "开始任务" });
    expect(screen.queryByRole("button", { name: "本轮结束后将停止" })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "开始任务" }));
    expect(screen.getByRole("button", { name: "运行完当前轮次后停止" })).toBeEnabled();
  });
});

describe("explicit quest route binding", () => {

  const route = { token: "entered-A-once", questId: 94061630, title: "剑之戴冠战", ap: 20, ember: false, activity: { kind: "grand", stormPods: 1 } };

  it.each([false, true])("names the quest and sends its token for advancedMode=%s", async advancedMode => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_pending_bond_route" ? route : null);
    renderBattlePage({ ...PROJECT, advancedMode, grandServants: [{ slotIndex: 0, npCard: "auto", priority: "damage" }], repeatMode: "count", repeatCount: 2 }, undefined, null, "CN");
    expect(await screen.findByText("本次关卡：剑之戴冠战")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "开始「剑之戴冠战」" }));
    expect(invoke).toHaveBeenCalledWith("start_automation", { routeToken: route.token, request: { projectId: PROJECT.id, quartzConfirmed: false } });
  });

  it("can start a manually chosen quest without inheriting the previous route", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_pending_bond_route" ? route : null);
    renderBattlePage(PROJECT, undefined, null, "CN");
    await user.click(await screen.findByRole("button", { name: "不关联此关卡" }));
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    expect(invoke).toHaveBeenCalledWith("start_automation", { request: { projectId: PROJECT.id, quartzConfirmed: false } });
    const args = vi.mocked(invoke).mock.calls.find(([cmd]) => cmd === "start_automation")?.[1];
    expect(args).not.toHaveProperty("routeToken");
  });

  it.each([[true, false, true], [true, true, false], [false, false, false]])(
    "warns before a start that cannot change servants: rotation=%s bound=%s", async (enabled, bound, warns) => {
      vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_pending_bond_route" && bound ? route : null);
      renderBattlePage({ ...PROJECT, bondRotation: { enabled, slots: [] } }, undefined, null, "CN");
      await waitFor(() => expect(screen.getByRole("button", { name: bound ? "开始「剑之戴冠战」" : "开始任务" })).toBeEnabled());
      expect(screen.queryAllByText(/没选关卡，有人满绊时不能自动换候补/)).toHaveLength(warns ? 1 : 0);
    });

  it("also warns when only a level 15 successor is set, but not while the route is unknown", async () => {
    const autoDreamfire = { enabled: true, whitelistServantIds: [16], replacements: [37], maxPerServant: 1, maxPerTask: 1, minLanternsReserve: 0, minQpReserve: 0 };
    let fail = true;
    vi.mocked(invoke).mockImplementation(async cmd => {
      if (cmd === "get_pending_bond_route" && fail) throw new Error("读取失败");
      return null;
    });
    const user = userEvent.setup();
    renderBattlePage({ ...PROJECT, autoDreamfire }, undefined, null, "CN");
    await screen.findByText("关卡绑定读取失败");
    expect(screen.queryByText(/没选关卡，有人满绊时/)).not.toBeInTheDocument();
    fail = false;
    await user.click(screen.getByRole("button", { name: "重新读取" }));
    expect(await screen.findByText(/没选关卡，有人满绊时/)).toBeInTheDocument();
  });

  it("missing route information leaves a normal unbound start available", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage(PROJECT, undefined, null, "CN");
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_pending_bond_route"));
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    expect(invoke).toHaveBeenCalledWith("start_automation", { request: { projectId: PROJECT.id, quartzConfirmed: false } });
  });

  it("does not silently retry with a different token when the selected route changed", async () => {
    const user = userEvent.setup();
    let latest = route;
    vi.mocked(invoke).mockImplementation(async cmd => {
      if (cmd === "get_pending_bond_route") return latest;
      if (cmd === "start_automation") {
        latest = { ...route, token: "entered-B-once", title: "另一关卡" };
        throw new Error("关卡绑定已变化，请重新核对本次关卡后开始");
      }
      return null;
    });
    renderBattlePage(PROJECT, undefined, null, "CN");
    await user.click(await screen.findByRole("button", { name: "开始「剑之戴冠战」" }));
    expect(await screen.findByText(/关卡绑定已变化/)).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "start_automation")).toHaveLength(1);
    await user.click(screen.getByRole("button", { name: "知道了" }));
    expect(await screen.findByRole("button", { name: "开始「另一关卡」" })).toBeInTheDocument();
  });
});

describe("saved activity start", () => {

  const quests = [
    { questId: 9001, title: "冠位研鑽戦 術 Ⅳ", war: "冠位戴冠戦：Caster", kind: "grand", ap: 40, stormPods: 1 },
    { questId: 9002, title: "冠位研鑽戦 術 Ⅴ", war: "冠位戴冠戦：Caster", kind: "grand", ap: 40, stormPods: 1 },
  ];

  const target = { questId: 9001, ap: 40, stormPods: 1 };

  const oldRoute = { token: "old-route", questId: 10, title: "此前关卡", ap: 20, ember: false, activity: null };

  function commands(save?: (project: Project) => Promise<Project>) {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_cn_activity_quests") return quests;
      if (cmd === "get_pending_bond_route") return oldRoute;
      if (cmd === "update_project") {
        const project = (args as { project: Project }).project;
        return save ? save(project) : project;
      }
      return null;
    });
  }

  it.each([false, true])("starts the saved exact difficulty once without a stale route, advanced=%s", async advancedMode => {
    commands();
    renderBattlePage({ ...PROJECT, advancedMode, grandClass: "caster", grandServants: [{ slotIndex: 0, role: "main", npCard: "auto", priority: "damage" }], activityQuest: target }, undefined, null, "CN");
    expect(await screen.findByText(/本次使用队伍选关/)).toBeInTheDocument();
    const start = screen.getByRole("button", { name: "开始任务" });
    await waitFor(() => expect(start).toBeEnabled());
    await act(async () => { fireEvent.click(start); fireEvent.click(start); });
    const calls = vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "start_automation");
    expect(calls).toHaveLength(1);
    expect(calls[0][1]).toEqual({ request: { projectId: PROJECT.id, quartzConfirmed: false } });
  });

  it("blocks old target while new selection is saving, and remains blocked after failure until retry", async () => {
    let reject!: (error: Error) => void;
    const save = vi.fn((project: Project) => { void project; return new Promise<Project>((_resolve, fail) => { reject = fail; }); });
    commands(save);
    renderBattlePage({ ...PROJECT, activityQuest: target }, undefined, null, "CN");
    const user = userEvent.setup();
    await user.click(await screen.findByRole("combobox", { name: "关卡难度" }));
    await user.click(await screen.findByRole("option", { name: quests[1].title }));
    expect(screen.getByRole("button", { name: "开始任务" })).toBeDisabled();
    await act(async () => reject(new Error("模拟保存失败")));
    expect(await screen.findByRole("alert")).toHaveTextContent("模拟保存失败");
    expect(screen.getByRole("button", { name: "开始任务" })).toBeDisabled();
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "start_automation")).toHaveLength(0);
    save.mockImplementation(async project => project);
    await user.click(screen.getByRole("button", { name: "重试保存" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "开始任务" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    expect(invoke).toHaveBeenCalledWith("start_automation", { request: { projectId: PROJECT.id, quartzConfirmed: false } });
  });

  it("switches actual BattlePage projects without retaining a duplicate selection panel", async () => {
    commands();
    const second = { ...PROJECT, id: "project-2", name: "second team", activityQuest: { questId: 9002, ap: 40, stormPods: 1 } };
    renderBattlePage({ ...PROJECT, activityQuest: target }, undefined, null, "CN", [second]);
    await waitFor(() => expect(screen.getByRole("button", { name: "开始任务" })).toBeEnabled());
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: PROJECT.name }));
    await user.click(await screen.findByRole("button", { name: "普通 second team" }));
    await waitFor(() => expect(screen.getAllByLabelText("选择关卡")).toHaveLength(1));
    expect(screen.getByLabelText("选择关卡")).toHaveTextContent(quests[1].title);
    await user.click(screen.getByRole("button", { name: "second team" }));
    await user.click(await screen.findByRole("button", { name: "普通 project 1" }));
    await waitFor(() => expect(screen.getAllByLabelText("选择关卡")).toHaveLength(1));
    expect(screen.getByLabelText("选择关卡")).toHaveTextContent(quests[0].title);
  });

  it("clear selection returns to original pending-route handoff", async () => {
    commands();
    renderBattlePage({ ...PROJECT, activityQuest: target }, undefined, null, "CN");
    await userEvent.click(await screen.findByRole("button", { name: "清除选关" }));
    const start = await screen.findByRole("button", { name: "开始「此前关卡」" });
    await waitFor(() => expect(start).toBeEnabled());
    await userEvent.click(start);
    expect(invoke).toHaveBeenCalledWith("start_automation", { routeToken: oldRoute.token, request: { projectId: PROJECT.id, quartzConfirmed: false } });
  });

  it("does not fall back to an older route when activity startup fails", async () => {
    commands();
    const implementation = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "start_automation") throw new Error("关卡费用发生变化");
      return implementation(cmd, args);
    });
    renderBattlePage({ ...PROJECT, activityQuest: target }, undefined, null, "CN");
    const start = screen.getByRole("button", { name: "开始任务" });
    await waitFor(() => expect(start).toBeEnabled());
    await userEvent.click(start);
    expect(await screen.findByText("关卡费用发生变化", { exact: false })).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "start_automation")).toHaveLength(1);
  });

  it("starts a saved free quest while the Grand catalog cannot be read", async () => {
    const free = { questId: 93000101, title: "完全幽密教室", war: "第一章", spot: "那达特山", kind: "free", ap: 9, stormPods: 0 };
    commands();
    const implementation = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_cn_activity_quests") throw new Error("目录离线");
      if (cmd === "get_cn_free_quest") return free;
      return implementation(cmd, args);
    });
    renderBattlePage({ ...PROJECT, activityQuest: { questId: free.questId, ap: 9, stormPods: 0, freeQuest: true } }, undefined, null, "CN");
    expect(await screen.findByText(free.title)).toBeInTheDocument();
    const start = screen.getByRole("button", { name: "开始任务" });
    await waitFor(() => expect(start).toBeEnabled());
    await userEvent.click(start);
    expect(invoke).toHaveBeenCalledWith("start_automation", { request: { projectId: PROJECT.id, quartzConfirmed: false } });
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "resolve_cn_activity_quest_rollover")).toHaveLength(0);
  });
});
