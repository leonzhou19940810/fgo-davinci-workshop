import { describe,expect,it,vi } from "vitest";

import { act, screen,waitFor } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";




import type { Project } from "../../../types/project";





import { mockProjectCommands } from "./helpers/BattlePageFixtures";

import { renderBattlePage } from "./helpers/BattlePageFixtures";

import { PROJECT } from "./helpers/BattlePageFixtures";



describe("BattlePage", () => {

  it("shows the AP recovery status from checked items regardless of apple priority", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage(PROJECT, [], null, "CN");

    const warning = "未勾选苹果（体力不足将停止）";
    expect(await screen.findByText(warning)).toHaveAttribute("data-accent-color", "amber");
    const smallFirst = screen.getByRole("radio", { name: /小苹果优先/ });
    expect(smallFirst).toBeDisabled();

    const gold = screen.getByRole("checkbox", { name: /黄金果实/ });
    await user.click(gold);
    expect(await screen.findByText("已勾选 1 项")).toHaveAttribute("data-accent-color", "gray");
    expect(screen.queryByText(warning)).not.toBeInTheDocument();
    expect(smallFirst).toBeEnabled();

    await user.click(smallFirst);
    expect(smallFirst).toBeChecked();
    expect(screen.getByText("已勾选 1 项")).toHaveAttribute("data-accent-color", "gray");

    await user.click(gold);
    expect(await screen.findByText(warning)).toBeVisible();
    expect(screen.queryByText("已勾选 1 项")).not.toBeInTheDocument();
    expect(smallFirst).toBeDisabled();
  });

  it("explains AP recovery limits from the heading help icon", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage(PROJECT);

    await user.hover(await screen.findByRole("button", { name: "行动力恢复说明" }));

    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "某种道具达到上限后会继续尝试其他已选道具"
    );
  });


  it("blocks unbound start while reloading the zero-pod raid preview after failed preflight", async () => {
    const user = userEvent.setup();
    const route = { token: "raid-quote", questId: 4000806, title: "大蛇·冻土 追忆战α",
      awaitingEntry: true, ap: 40, ember: false, activity: { kind: "raid", stormPods: 0 } };
    const starts: unknown[] = [];
    let resolveReload!: (value: typeof route) => void;
    const reload = new Promise<typeof route>(resolve => { resolveReload = resolve; });
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_pending_bond_route") return starts.length ? reload : route;
      if (cmd === "get_cn_activity_quests") return [];
      if (cmd === "start_automation") {
        starts.push(args);
        if (starts.length === 1) throw new Error("设备预检失败");
      }
      return null;
    });
    renderBattlePage(PROJECT, [], null, "CN");
    for (let attempt = 1; attempt <= 2; attempt++) {
      expect(await screen.findByText(/待进入关卡.*大蛇/)).toBeVisible();
      await user.click(screen.getByRole("button", { name: `开始「${route.title}」` }));
      const confirm = screen.queryByRole("button", { name: "确认开始" });
      if (confirm) await user.click(confirm);
      await waitFor(() => expect(starts).toHaveLength(attempt));
      expect(starts[attempt - 1]).toMatchObject({ routeToken: route.token });
      if (attempt === 1) {
        await user.click(await screen.findByRole("button", { name: "知道了" }));
        const start = screen.getByRole("button", { name: "开始任务" });
        expect(start).toBeDisabled();
        await user.click(start);
        expect(starts).toHaveLength(1);
        resolveReload(route);
      }
    }
  });

  it.each([false, true])("waits for the initial route read and permits a manual start (has route=%s)", async hasRoute => {
    const user = userEvent.setup();
    const route = { token: "pending-raid", questId: 4000806, title: "大蛇·冻土 追忆战α",
      awaitingEntry: true, ap: 40, ember: false, activity: { kind: "raid", stormPods: 0 } };
    let resolveRead!: (value: typeof route | null) => void;
    const read = new Promise<typeof route | null>(resolve => { resolveRead = resolve; });
    vi.mocked(invoke).mockImplementation(async cmd => {
      if (cmd === "get_pending_bond_route") return read;
      if (cmd === "get_cn_activity_quests") return [];
      return null;
    });
    renderBattlePage(PROJECT, [], null, "CN");
    const start = await screen.findByRole("button", { name: "开始任务" });
    expect(start).toBeDisabled();
    await user.click(start);
    expect(invoke).not.toHaveBeenCalledWith("start_automation", expect.anything());
    resolveRead(hasRoute ? route : null);
    if (hasRoute) await user.click(await screen.findByRole("button", { name: "不关联此关卡" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "开始任务" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    expect(invoke).toHaveBeenCalledWith("start_automation", { config: expect.any(Object) });
  });

  it("does not mistake a rejected route read for a confirmed empty route", async () => {
    const user = userEvent.setup();
    let reads = 0;
    vi.mocked(invoke).mockImplementation(async cmd => {
      if (cmd === "get_pending_bond_route" && ++reads === 1) throw new Error("关卡返回位置读取失败");
      if (cmd === "get_cn_activity_quests") return [];
      return null;
    });
    renderBattlePage(PROJECT, [], null, "CN");
    expect(await screen.findByText("关卡绑定读取失败")).toBeVisible();
    expect(screen.getByRole("button", { name: "开始任务" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "重新读取" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "开始任务" })).toBeEnabled());
    expect(reads).toBe(2);
    expect(invoke).not.toHaveBeenCalledWith("start_automation", expect.anything());
  });

  it("starts automation with ordered apples and repeat count", async () => {
    const user = userEvent.setup();
    const project = {
      ...PROJECT,
      repeatMission: true,
      repeatMode: "count",
      repeatCount: 100,
      apRecoveryItems: ["rainbow", "copper", "gold"],
      apRecoveryLimits: { rainbow: 3, copper: null, gold: 2 },
    } satisfies Project;
    mockProjectCommands();
    renderBattlePage(project);

    await user.click(await screen.findByRole("button", { name: "开始任务" }));
    await user.click(screen.getByRole("button", { name: "确认开始" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          projectId: "project-1",
          repeatMission: false,
          maxMissionRuns: 100,
          apRecoveryOrder: "largeFirst",
          apRecoveryItems: ["gold", "copper", "rainbow"],
          apRecoveryLimits: expect.objectContaining({
            gold: 2,
            copper: null,
            rainbow: 3,
          }),
          supportCraftEssenceIds: [1485],
        }),
      });
    });
  });

  it("persists small-first without changing the enabled items and passes it to the runner", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({ ...PROJECT, apRecoveryItems: ["silver", "copper"] });
    expect(await screen.findByRole("radio", { name: /大苹果优先/ })).toBeChecked();
    await user.click(screen.getByRole("radio", { name: /小苹果优先/ }));
    expect(screen.getByRole("radio", { name: /小苹果优先/ })).toBeChecked();
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("update_project", {
      project: expect.objectContaining({ apRecoveryOrder: "smallFirst", apRecoveryItems: ["silver", "copper"] }),
    }));
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("start_automation", {
      config: expect.objectContaining({ apRecoveryOrder: "smallFirst", apRecoveryItems: ["silver", "copper"] }),
    }));
  });

  it("shows and persists a per-apple limit with unlimited as the default", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      apRecoveryItems: ["gold"],
    });

    const unlimited = await screen.findByRole("button", {
      name: "黄金果实当前无限使用，点击设置数量",
    });
    expect(unlimited).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByRole("button", { name: "黄金果实无限使用" })).toHaveAttribute("aria-pressed", "true");
    expect(
      screen.queryByRole("spinbutton", { name: "黄金果实使用数量" })
    ).not.toBeInTheDocument();

    await user.click(unlimited);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_project", {
        project: expect.objectContaining({
          apRecoveryLimits: expect.objectContaining({ gold: 1 }),
        }),
      });
    });
    const quantity = await screen.findByRole("spinbutton", {
      name: "黄金果实使用数量",
    });
    expect(
      screen.getByRole("button", { name: "黄金果实当前限量使用，点击改为无限" })
    ).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByRole("button", { name: "黄金果实数量使用" })).toHaveAttribute("aria-pressed", "true");
    expect(quantity).toBeEnabled();
    expect(quantity).toHaveValue(1);

    await user.click(screen.getByRole("button", { name: "增加黄金果实使用数量" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_project", {
        project: expect.objectContaining({
          apRecoveryLimits: expect.objectContaining({ gold: 2 }),
        }),
      });
    });
    expect(quantity).toHaveValue(2);
  });
});





it("shows five independent snapshot balances without treating unknown as zero or disabling recovery", async () => {
  vi.mocked(invoke).mockImplementation(async (cmd, args) => cmd === "get_account_resource_counts" ? {
    status: "available", server: "CN", capturedAt: 1796317200000, itemsCapturedAt: 1796230800000, masterCapturedAt: 1796317200000,
    counts: { gold: 123, silver: 0, blue: null, copper: 56, saintQuartz: 67, stormPods: 0, manaPrisms: 80 },
  } : cmd === "update_project" ? (args as { project: Project }).project : null);
  renderBattlePage(PROJECT, undefined, null, "CN");
  await waitFor(() => expect(screen.getByLabelText("黄金果实余量")).toHaveTextContent("余量 123"));
  expect(screen.getByLabelText("白银果实余量")).toHaveTextContent("余量 0");
  expect(screen.getByLabelText("青铜果实余量")).toHaveTextContent("余量 未知");
  expect(screen.getByLabelText("赤铜果实余量")).toHaveTextContent("余量 56");
  expect(screen.getByLabelText("圣晶石余量")).toHaveTextContent("余量 67");
  expect(screen.getByText(/道具快照 .*账号快照 .*非实时余额/)).toBeVisible();
  const recovery = screen.getByRole("checkbox", { name: /青铜果实/ });
  expect(recovery).toBeEnabled();
  await userEvent.click(recovery);
  expect(recovery).toBeChecked();
});

it("disables AP order when no apples are checked and one-click selects all 4 apples without Saint Quartz", async () => {
  const user = userEvent.setup();
  mockProjectCommands();
  renderBattlePage({ ...PROJECT, apRecoveryItems: [] });

  expect(await screen.findByText("未勾选苹果（体力不足将停止）")).toBeVisible();
  expect(screen.getByText("勾选苹果后可设置使用顺序")).toBeVisible();
  expect(screen.getByRole("radio", { name: /大苹果优先/ })).toBeDisabled();
  expect(screen.getByRole("radio", { name: /小苹果优先/ })).toBeDisabled();

  await user.click(screen.getByRole("button", { name: "一键勾选全部苹果（不含圣晶石）" }));

  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("update_project", {
      project: expect.objectContaining({
        apRecoveryItems: ["gold", "silver", "bronze", "copper"],
      }),
    });
  });
  expect(screen.getByText("已勾选 4 项")).toBeVisible();
  expect(screen.getByRole("radio", { name: /小苹果优先/ })).toBeEnabled();
  expect(screen.getByRole("checkbox", { name: /圣晶石/ })).not.toBeChecked();

  await user.click(screen.getByRole("button", { name: "清空苹果" }));
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("update_project", {
      project: expect.objectContaining({
        apRecoveryItems: [],
      }),
    });
  });
  expect(screen.getByText("未勾选苹果（体力不足将停止）")).toBeVisible();
});

it("keeps cleared apples across rapid repeat-mode change before update_project resolves", async () => {
  const user = userEvent.setup();
  const pendingUpdates: Array<{ project: Project; resolve: () => void }> = [];
  const startedConfigs: unknown[] = [];
  vi.mocked(invoke).mockImplementation((cmd, args) => {
    if (cmd === "update_project") {
      const project = (args as { project: Project }).project;
      return new Promise<Project>((resolve) => {
        pendingUpdates.push({ project, resolve: () => resolve(project) });
      });
    }
    if (cmd === "start_automation") {
      startedConfigs.push((args as { config: unknown }).config);
      return Promise.resolve(null);
    }
    return Promise.resolve(null);
  });

  renderBattlePage({
    ...PROJECT,
    repeatMission: false,
    repeatMode: "single",
    apRecoveryItems: ["gold", "silver", "bronze", "copper"],
  });

  await user.click(await screen.findByRole("button", { name: "清空苹果" }));
  await user.click(screen.getByRole("radio", { name: /无限/ }));

  expect(pendingUpdates).toHaveLength(1);
  expect(screen.getByRole("radio", { name: /无限/ })).toBeChecked();
  await act(async () => pendingUpdates[0].resolve());
  expect(pendingUpdates).toHaveLength(2);
  for (const update of pendingUpdates) {
    expect(update.project.apRecoveryItems).toEqual([]);
  }
  expect(pendingUpdates[pendingUpdates.length - 1].project.repeatMode).toBe("infinite");

  await act(async () => pendingUpdates[pendingUpdates.length - 1].resolve());

  expect(await screen.findByText("未勾选苹果（体力不足将停止）")).toBeVisible();
  expect(screen.getByRole("checkbox", { name: /黄金果实/ })).not.toBeChecked();

  await user.click(screen.getByRole("button", { name: "开始任务" }));
  await waitFor(() => expect(startedConfigs).toHaveLength(1));
  expect(startedConfigs[0]).toMatchObject({
    repeatMission: true,
    apRecoveryItems: [],
  });
});

it("keeps unchecked Saint Quartz across rapid select-all-apples and priority switch before update_project resolves", async () => {
  const user = userEvent.setup();
  const pendingUpdates: Array<{ project: Project; resolve: () => void }> = [];
  const startedConfigs: unknown[] = [];
  vi.mocked(invoke).mockImplementation((cmd, args) => {
    if (cmd === "update_project") {
      const project = (args as { project: Project }).project;
      return new Promise<Project>((resolve) => {
        pendingUpdates.push({ project, resolve: () => resolve(project) });
      });
    }
    if (cmd === "start_automation") {
      startedConfigs.push((args as { config: unknown }).config);
      return Promise.resolve(null);
    }
    return Promise.resolve(null);
  });

  renderBattlePage({
    ...PROJECT,
    apRecoveryItems: ["rainbow"],
    apRecoveryOrder: "largeFirst",
  });

  await user.click(await screen.findByRole("checkbox", { name: /圣晶石/ }));
  await user.click(screen.getByRole("button", { name: "一键勾选全部苹果（不含圣晶石）" }));
  await user.click(screen.getByRole("radio", { name: /小苹果优先/ }));

  expect(pendingUpdates).toHaveLength(1);
  expect(screen.getByRole("checkbox", { name: /圣晶石/ })).not.toBeChecked();
  expect(screen.getByRole("radio", { name: /小苹果优先/ })).toBeChecked();
  await act(async () => pendingUpdates[0].resolve());
  expect(pendingUpdates).toHaveLength(2);
  await act(async () => pendingUpdates[1].resolve());
  expect(pendingUpdates).toHaveLength(3);
  expect(pendingUpdates[0].project.apRecoveryItems).toEqual([]);
  expect(pendingUpdates[1].project.apRecoveryItems).toEqual(["gold", "silver", "bronze", "copper"]);
  expect(pendingUpdates[2].project.apRecoveryItems).toEqual(["gold", "silver", "bronze", "copper"]);
  expect(pendingUpdates[2].project.apRecoveryOrder).toBe("smallFirst");

  await act(async () => pendingUpdates[pendingUpdates.length - 1].resolve());

  expect(await screen.findByText("已勾选 4 项")).toBeVisible();
  expect(screen.getByRole("checkbox", { name: /圣晶石/ })).not.toBeChecked();
  expect(screen.getByRole("radio", { name: /小苹果优先/ })).toBeChecked();

  await user.click(screen.getByRole("button", { name: "开始任务" }));
  expect(screen.queryByRole("button", { name: "确认开始" })).not.toBeInTheDocument();
  await waitFor(() => expect(startedConfigs).toHaveLength(1));
  expect(startedConfigs[0]).toMatchObject({
    apRecoveryItems: ["gold", "silver", "bronze", "copper"],
    apRecoveryOrder: "smallFirst",
  });
});
