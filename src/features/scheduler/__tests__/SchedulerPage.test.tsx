import { act, screen, waitFor } from "@testing-library/react";
import { Theme } from "@radix-ui/themes";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke, listen } from "../../../tauri";
import type { CnActiveWorkflows } from "../../../types/activeWorkflows";
import type { Project } from "../../../types/project";
import type { SchedulerPolicyPatch, SchedulerState } from "../../../types/scheduler";
import { SchedulerPage } from "../SchedulerPage";

vi.mock("../../../tauri", () => ({
  invoke: vi.fn(),
  listen: vi.fn(async () => () => {}),
}));

const sampleProjects: Project[] = [
  {
    id: "team-1",
    name: "白纸化泛用队",
    advancedMode: false,
    slots: [],
    useTeapot: false,
    useStormPod: false,
  } as unknown as Project,
  { id: "grand-team", name: "术冠", advancedMode: true, slots: [] } as unknown as Project,
];

const grandQuests = [
  { questId: 700, title: "冠位钻研战Ⅰ", war: "冠位戴冠战\n魔术师", kind: "grand", ap: 20, stormPods: 0 },
  { questId: 701, title: "冠位钻研战Ⅱ", war: "冠位戴冠战\n骑兵", kind: "grand", ap: 40, stormPods: 1 },
];

function makeState(overrides: Partial<SchedulerState> = {}): SchedulerState {
  const now = 1_796_700_000;
  return {
    phase: "stopped",
    stateRevision: 0,
    activeTaskId: null,
    nextWakeAt: null,
    message: "调度器未启动；配置任务并开启后将按体力与优先级自动值守",
    consecutiveGlobalFailures: 0,
    policy: {
      allowApRecovery: false,
      allowTeapot: false,
      allowCommandSpellRevive: false,
      maxConsecutiveTaskFailures: 3,
      maxConsecutiveGlobalFailures: 3,
      webhookUrl: null,
    },
    hud: {
      capturedAt: now,
      onTerminal: true,
      apCurrent: 149,
      apMax: 149,
      stormPods: 3,
      stormPodsMax: 9,
      masterLevel: 186,
      masterLevelCap: 190,
      estimatedApFullAt: now,
      evidence: "终端 HUD：AP 149/149 · 风暴罐 3/9 · 等级 186/190",
    },
    tasks: [
      {
        id: "terminal_hud_check",
        kind: "terminalHudCheck",
        title: "终端体力与风暴罐巡检",
        description: "只读识别国服终端左下角 AP 与风暴罐余量",
        enabled: true,
        priority: 10,
        resumePolicy: "restart",
        config: { apCost: 0, apReserve: 0, minApToStart: 0, minStormPods: 0, maxRunsPerCycle: 1, intervalMinutes: 15 },
        status: "idle",
        nextRunAt: null,
        lastRunAt: now,
        lastMessage: "终端 HUD：AP 149/149 · 风暴罐 3/9",
        consecutiveFailures: 0,
        totalRuns: 2,
        manualRunRequested: false,
      },
      {
        id: "natural_ap_farm",
        kind: "naturalApFarm",
        title: "日常自然体清体（种火 / 自由本）",
        description: "自然体达到阈值自动清体，体力不足按 5 分钟/点休眠",
        enabled: false,
        priority: 30,
        resumePolicy: "restart",
        config: { projectId: null, questId: null, questLabel: null, apCost: 40, apReserve: 0, minApToStart: 40, minStormPods: 0, maxRunsPerCycle: 3, intervalMinutes: 15 },
        status: "idle",
        nextRunAt: null,
        lastRunAt: null,
        lastMessage: "请先配置队伍与目标关卡后启用",
        consecutiveFailures: 0,
        totalRuns: 0,
        manualRunRequested: false,
      },
    ],
    logs: [
      { timestamp: now, level: "info", taskId: "terminal_hud_check", message: "终端 HUD：AP 149/149 · 风暴罐 3/9" },
    ],
    serial: "127.0.0.1:5555",
    ...overrides,
  };
}

describe("SchedulerPage", () => {
  let current: SchedulerState;

  function transition(phase: SchedulerState["phase"], message: string) {
    if (current.phase !== phase) current.stateRevision++;
    current = { ...current, phase, message };
  }

  beforeEach(() => {
    vi.resetAllMocks();
    current = makeState();
    vi.mocked(listen).mockResolvedValue(() => {});
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_cn_scheduler_snapshot") return structuredClone(current);
      if (cmd === "get_cn_activity_quests") return grandQuests;
      if (cmd === "start_cn_scheduler") {
        transition("running", "调度器已启动");
        return structuredClone(current);
      }
      if (cmd === "stop_cn_scheduler") {
        transition("stopped", "已手动停止自动调度");
        return structuredClone(current);
      }
      if (cmd === "update_cn_scheduler_task") {
        const patch = (args as { patch: { taskId: string; enabled?: boolean; config?: SchedulerState["tasks"][0]["config"] } }).patch;
        current = {
          ...current,
          tasks: current.tasks.map((t) =>
            t.id === patch.taskId
              ? { ...t, enabled: patch.enabled ?? t.enabled, config: patch.config ?? t.config }
              : t,
          ),
        };
        return structuredClone(current);
      }
      if (cmd === "run_cn_scheduler_task_now") {
        transition("running", "已插队执行");
        current.activeTaskId = (args as { taskId: string }).taskId;
        return structuredClone(current);
      }
      if (cmd === "probe_cn_terminal_hud") {
        return structuredClone(current.hud);
      }
      if (cmd === "update_cn_scheduler_policy") {
        const patch = (args as { patch: { maxConsecutiveGlobalFailures?: number; webhookUrl?: string } }).patch;
        current = {
          ...current,
          policy: {
            ...current.policy,
            maxConsecutiveGlobalFailures: patch.maxConsecutiveGlobalFailures ?? current.policy.maxConsecutiveGlobalFailures,
            webhookUrl: patch.webhookUrl ?? current.policy.webhookUrl,
          },
        };
        return structuredClone(current);
      }
      return null;
    });
  });

  it("keeps a reopened policy dialog and its new draft when the earlier save resolves", async () => {
    const user = userEvent.setup();
    let finish!: (value: SchedulerState) => void;
    const save = new Promise<SchedulerState>(resolve => { finish = resolve; });
    const original = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) =>
      cmd === "update_cn_scheduler_policy" ? save : original(cmd, args));
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    const open = await screen.findByRole("button", { name: "熔断与通知" });
    const field = () => screen.getByRole("textbox", { name: "异常推送 Webhook" });
    await user.click(open);
    await user.type(field(), "https://old.example/hook");
    await user.click(screen.getByRole("button", { name: "保存设置" }));
    await user.click(screen.getByRole("button", { name: "取消" }));
    await user.click(open);
    await user.type(field(), "https://new.example/draft");
    await act(async () => finish({ ...current, policy: { ...current.policy, webhookUrl: "https://old.example/hook" } }));
    expect(screen.getByRole("dialog")).toBeVisible();
    expect(field()).toHaveValue("https://new.example/draft");
  });

  it("does not resubmit stale breaker limits when a reopened dialog only changes Webhook", async () => {
    const user = userEvent.setup();
    const pending: Array<{
      patch: SchedulerPolicyPatch;
      resolve: (value: SchedulerState) => void;
    }> = [];
    const original = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "update_cn_scheduler_policy") {
        const patch = (args as { patch: SchedulerPolicyPatch }).patch;
        return new Promise<SchedulerState>(resolve => { pending.push({ patch, resolve }); });
      }
      return original(cmd, args);
    });

    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    const open = await screen.findByRole("button", { name: "熔断与通知" });
    await user.click(open);
    await user.clear(screen.getByRole("textbox", { name: "全局熔断阈值" }));
    await user.type(screen.getByRole("textbox", { name: "全局熔断阈值" }), "8");
    await user.click(screen.getByRole("button", { name: "保存设置" }));
    await waitFor(() => expect(pending).toHaveLength(1));

    await user.click(screen.getByRole("button", { name: "取消" }));
    await user.click(open);
    await user.type(screen.getByRole("textbox", { name: "异常推送 Webhook" }), "https://new.example/hook");
    await user.click(screen.getByRole("button", { name: "保存设置" }));
    await waitFor(() => expect(pending).toHaveLength(2));

    expect(pending[0].patch).toEqual({ maxConsecutiveGlobalFailures: 8 });
    expect(pending[1].patch).toEqual({ webhookUrl: "https://new.example/hook" });

    await act(async () => {
      pending[0].resolve({
        ...current,
        policy: { ...current.policy, maxConsecutiveGlobalFailures: 8 },
      });
      pending[1].resolve({
        ...current,
        policy: { ...current.policy, maxConsecutiveGlobalFailures: 8, webhookUrl: "https://new.example/hook" },
      });
    });
  });

  it("ignores late scheduler snapshots after an event refresh or policy mutation", async () => {
    const user = userEvent.setup();
    let resolve!: (value: SchedulerState) => void;
    const deferNext = () => {
      const pending = new Promise<SchedulerState>(done => { resolve = done; });
      vi.mocked(invoke).mockImplementationOnce(async () => pending);
    };
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    const open = await screen.findByRole("button", { name: "熔断与通知" });
    const refresh = vi.mocked(listen).mock.calls.find(([name]) => name === "cn-scheduler-updated")![1];
    const event = { event: "cn-scheduler-updated", id: 1, payload: null };
    deferNext();
    await act(async () => refresh(event));
    current = { ...current, message: "更新后的调度状态" };
    await act(async () => refresh(event));
    await act(async () => resolve(makeState({ message: "旧状态" })));
    expect(await screen.findByText("更新后的调度状态")).toBeVisible();
    await user.click(open);
    await user.type(screen.getByRole("textbox", { name: "异常推送 Webhook" }), "https://new.example/hook");
    deferNext();
    await act(async () => refresh(event));
    await user.click(screen.getByRole("button", { name: "保存设置" }));
    await act(async () => resolve(makeState()));
    await user.click(open);
    expect(screen.getByRole("textbox", { name: "异常推送 Webhook" })).toHaveValue("https://new.example/hook");
  });

  it.each(["light", "dark"] as const)("tests a draft Webhook and keeps errors inside the policy dialog in %s", async appearance => {
    const user = userEvent.setup();
    const original = vi.mocked(invoke).getMockImplementation()!;
    const send = vi.fn().mockResolvedValueOnce("测试消息已发送").mockRejectedValueOnce("Webhook 推送失败（HTTP 500）");
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "test_webhook_notification") return send(args);
      if (cmd === "update_cn_scheduler_policy") throw new Error("请输入有效的 Webhook 地址");
      return original(cmd, args);
    });
    renderWithTheme(<Theme appearance={appearance}><SchedulerPage onBack={vi.fn()} projects={sampleProjects} /></Theme>);
    await user.click(await screen.findByRole("button", { name: "熔断与通知" }));
    const input = screen.getByRole("textbox", { name: "异常推送 Webhook" });
    const test = screen.getByRole("button", { name: "测试推送" });
    expect(test).toBeDisabled();
    await user.type(input, "  https://example.invalid/hook  ");
    await user.click(test);
    expect(send).toHaveBeenCalledWith({ webhookUrl: "https://example.invalid/hook" });
    expect(await screen.findByText("测试消息已发送")).toBeVisible();
    expect(invoke).not.toHaveBeenCalledWith("update_cn_scheduler_policy", expect.anything());
    await user.click(test);
    expect(await screen.findByRole("alert")).toHaveTextContent("HTTP 500");
    expect(screen.queryByText("测试消息已发送")).toBeNull();
    await user.clear(input);
    await user.type(input, "file:///tmp");
    await user.click(screen.getByRole("button", { name: "保存设置" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("请输入有效的 Webhook 地址");
    expect(input).toHaveValue("file:///tmp");
    expect(screen.getByRole("dialog")).toBeVisible();
  });

  it("shares the dev workflow Webhook across both policy entry points without sending a request", async () => {
    const { invokeWorkflowsMock } = await import("../../../devMock/workflows");
    const url = "https://example.invalid/hook";
    await invokeWorkflowsMock("set_webhook_url", { webhookUrl: `  ${url} ` });
    const snapshot = await invokeWorkflowsMock<SchedulerState>("get_cn_scheduler_snapshot", {});
    expect(snapshot.policy.webhookUrl).toBe(url);
    await expect(invokeWorkflowsMock("test_webhook_notification", {})).resolves.toContain("开发模拟");
    await expect(invokeWorkflowsMock("set_webhook_url", { webhookUrl: "file:///x" })).rejects.toThrow("Webhook");
    expect(await invokeWorkflowsMock("get_webhook_url", {})).toBe(url);
    await invokeWorkflowsMock("update_cn_scheduler_policy", { patch: { webhookUrl: " " } });
    expect(await invokeWorkflowsMock("get_webhook_url", {})).toBeNull();
  });

  it("previews an unconfigured, disabled P25 between the storm pod and natural AP tasks", async () => {
    const { invokeDevMock } = await import("../../../devMock");
    current = await invokeDevMock<SchedulerState>("get_cn_scheduler_snapshot");
    const task = current.tasks.find(entry => entry.id === "main_story_push");
    expect(task).toMatchObject({
      kind: "storyPush", priority: 25, enabled: false,
      config: { apReserve: 0, storyUniversalAuto: false, pauseOnSpecialQuests: true },
    });
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    const toggle = await screen.findByRole("switch", { name: "启用 主线剧情推进（自然体）" });
    expect(toggle).not.toBeChecked();
    const switches = screen.getAllByRole("switch");
    expect(switches[switches.indexOf(toggle) - 1]).toHaveAccessibleName(/风暴罐清理/);
    expect(switches[switches.indexOf(toggle) + 1]).toHaveAccessibleName(/日常自然体清体/);
  });

  it("keeps dev manual story defaults independent of P25 edits and returned snapshots", async () => {
    const { invokeDevMock } = await import("../../../devMock");
    const story = async (defaultsOnly: boolean) => {
      const state = await invokeDevMock<SchedulerState>("get_cn_scheduler_snapshot", { defaultsOnly });
      return state.tasks.find(task => task.kind === "storyPush")!;
    };
    const original = await story(false);
    const edited = { ...original.config, storyUniversalAuto: true, pauseOnSpecialQuests: false, apReserve: 17 };
    const update = (config: typeof original.config) =>
      invokeDevMock("update_cn_scheduler_task", { patch: { taskId: original.id, config } });
    try {
      await update(edited);
      const defaults = await story(true);
      expect(defaults.config).toMatchObject({ storyUniversalAuto: false, pauseOnSpecialQuests: true, apReserve: 0 });
      defaults.config.storyUniversalAuto = true;
      expect((await story(true)).config).toEqual(original.config);
      expect((await story(false)).config).toEqual(edited);
    } finally {
      await update(original.config);
    }
  });

  function showStoryTask() {
    const farm = current.tasks[1];
    current.tasks = [{
      ...farm, id: "main_story_push", kind: "storyPush", title: "主线剧情推进（自然体）", priority: 25,
      description: "使用自然体推进主线", lastMessage: "请先配置队伍与主线章节后启用",
      config: { ...farm.config, storyUniversalAuto: false, pauseOnSpecialQuests: true },
    }];
    const previous = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "list_cn_main_story_chapters") return { chapters: [
        { id: 108, era: "part1", name: "终局特异点", routeMode: "singleMap" },
        { id: 201, era: "part15", name: "新宿", routeMode: "listOnly" },
        { id: 311, era: "part2", name: "LB7 黄金树海纪行", routeMode: "manualOnly" },
      ] };
      if (cmd === "get_cn_main_story_plan") return {
        chapterId: args?.chapterId, quests: [
          { questId: 10801, name: "第1节 序幕" }, { questId: 10802, name: "第2节 攻略战", specialQuest: true },
        ],
      };
      return previous(cmd, args);
    });
    return current.tasks[0];
  }

  it.each([false, null])("keeps auto off without a team or chapter (pause %s)", async pause => {
    const task = showStoryTask();
    task.config.pauseOnSpecialQuests = pause;
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    await userEvent.click(await screen.findByRole("button", { name: "配置" }));
    expect(screen.queryByText(/允许自动吃苹果/)).toBeNull();
    expect(screen.getByRole("switch", { name: /主线通用/ })).not.toBeChecked();
    expect(screen.getByRole("switch", { name: /高难/ })).toHaveAttribute("aria-checked", String(pause !== false));
    await userEvent.click(screen.getByRole("button", { name: "保存配置" }));
    expect(invoke).toHaveBeenCalledWith("update_cn_scheduler_task", {
      patch: expect.objectContaining({ config: expect.objectContaining({
        storyUniversalAuto: false, pauseOnSpecialQuests: pause,
      }) }),
    });
  });

  it.each(["light", "dark"] as const)("warns about saved P25 universal mode and restores team commands in %s mode", async appearance => {
    const task = showStoryTask();
    task.config.storyUniversalAuto = true;
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />, {
      wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
    });
    expect(await screen.findByText(/强制通用自动打法（忽略队伍流程）/)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "配置" }));
    const auto = screen.getByRole("switch", { name: /主线通用自动打法/ });
    expect(auto).toBeChecked();
    expect(screen.getByText(/将忽略默认队伍的 3T 指令/)).toHaveAttribute("data-accent-color", "amber");
    expect(screen.queryByText(/快速续推暂停换队/)).toBeNull();
    await user.click(auto);
    expect(screen.queryByText(/将忽略默认队伍/)).toBeNull();
    expect(screen.getByText(/关闭时优先按当前队伍战斗流程出击/)).toHaveAttribute("data-accent-color", "gray");
    await user.click(screen.getByRole("button", { name: "保存配置" }));
    expect(await screen.findByText(/按队伍流程出击/)).toBeVisible();
  });

  it.each([true, false])("configures P25 inside the dialog and persists both story options (%s)", async enabled => {
    showStoryTask();
    const user = userEvent.setup();
    renderWithTheme(<Theme appearance={enabled ? "light" : "dark"}>
      <SchedulerPage onBack={vi.fn()} projects={sampleProjects} />
    </Theme>);
    expect(await screen.findByText("P25")).toBeVisible();
    expect(screen.getByText("主线剧情推进（自然体）")).toBeVisible();
    expect(screen.getByText("未配置")).toBeVisible();
    expect(screen.getByText(/未绑定队伍 · 未选择主线章节/)).toBeVisible();
    expect(invoke).not.toHaveBeenCalledWith("list_cn_main_story_chapters");
    await user.click(screen.getByRole("button", { name: "配置" }));
    const dialog = screen.getByRole("dialog");
    const open = async (name: string) => {
      await user.click(screen.getByRole("combobox", { name }));
      expect(dialog).toContainElement(screen.getByRole("listbox"));
    };
    expect(screen.queryByRole("textbox", { name: "目标关卡 ID" })).toBeNull();
    expect(screen.getByRole("textbox", { name: "预留自然体力" })).toHaveValue("0");
    const auto = screen.getByRole("switch", { name: "强制主线通用自动打法（忽略队伍流程，自动开技能 + 宝具优先）" });
    const pause = screen.getByRole("switch", { name: "高难 / 特殊战进入前暂停" });
    expect(auto).not.toBeChecked();
    expect(screen.getByText(/未配置指令或超时回合会自动开技能并宝具优先兜底/)).toBeVisible();
    expect(pause).toBeChecked();
    await open("绑定队伍");
    expect(screen.queryByRole("option", { name: /术冠/ })).toBeNull();
    await user.click(screen.getByRole("option", { name: "白纸化泛用队" }));
    await open("主线章节");
    expect(screen.queryByRole("option", { name: /当前地图/ })).toBeNull();
    expect(screen.getByRole("option", { name: /LB7 黄金树海纪行（仅手动）/ })).toHaveAttribute("aria-disabled", "true");
    await user.click(screen.getByRole("option", { name: "终局特异点" }));
    expect(invoke).toHaveBeenCalledWith("get_cn_main_story_plan", { chapterId: 108 });
    expect(screen.getByRole("combobox", { name: "起始节次" })).toHaveTextContent("从首节开始");
    await open("起始节次");
    await user.click(screen.getByRole("option", { name: /第2节 攻略战/ }));
    await user.type(screen.getByRole("textbox", { name: "预留自然体力" }), "17");
    if (enabled) {
      await user.click(auto);
      expect(screen.getByText(/特殊关卡自选队伍仍按该队伍流程出击/)).toBeVisible();
      expect(screen.queryByText(/关闭时优先按当前队伍战斗流程出击/)).toBeNull();
    } else {
      await user.click(pause);
    }
    await user.click(screen.getByRole("button", { name: "保存配置" }));
    expect(invoke).toHaveBeenCalledWith("update_cn_scheduler_task", {
      patch: { taskId: "main_story_push", priority: 25, resetBreaker: false,
        config: expect.objectContaining({
          projectId: "team-1", chapterId: 108, chapterLabel: "终局特异点", startFromQuestId: 10802,
          apReserve: 17, storyUniversalAuto: enabled, pauseOnSpecialQuests: enabled,
        }),
      },
    });
    const text = enabled ? "开启" : "关闭";
    const strategy = enabled ? "强制通用自动打法（忽略队伍流程）" : "按队伍流程出击";
    expect(await screen.findByText(`队伍：白纸化泛用队 · 终局特异点 · ${strategy} · 高难暂停${text} · 预留 17 AP`)).toBeVisible();
    expect(screen.queryByText("未配置")).toBeNull();
    await user.click(screen.getByRole("button", { name: "配置" }));
    expect(screen.getByRole("switch", { name: /主线通用自动打法/ })).toHaveAttribute("aria-checked", String(enabled));
    expect(screen.getByRole("switch", { name: /高难/ })).toHaveAttribute("aria-checked", String(enabled));
    expect(screen.getByRole("combobox", { name: "起始节次" })).toHaveTextContent("第2节");
    await user.click(screen.getByRole("combobox", { name: "主线章节" }));
    await user.click(screen.getByRole("option", { name: "新宿" }));
    await user.click(screen.getByRole("button", { name: "保存配置" }));
    expect(current.tasks[0].config).toMatchObject({ chapterId: 201, startFromQuestId: null });
  });

  it("shows a bound P25 task waiting for natural AP and its next run", async () => {
    const task = showStoryTask();
    task.config = { ...task.config, projectId: "team-1", chapterId: 108, chapterLabel: "终局特异点", storyUniversalAuto: false, apReserve: 8 };
    task.status = "waiting";
    task.lastMessage = "自然体不足";
    task.nextRunAt = new Date(2026, 11, 17, 13, 45).getTime() / 1000;
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    expect(await screen.findByText("等待回体")).toBeVisible();
    expect(screen.getByText("自然体不足 · 下次 13:45")).toBeVisible();
    expect(screen.getByText(/白纸化泛用队 · 终局特异点 · 按队伍流程出击 · 高难暂停开启 · 预留 8 AP/)).toBeVisible();
  });

  it.each(["主线等待终端体力核对", "设备未连接"])("keeps non-AP waits distinct on P25 (%s)", async reason => {
    const task = showStoryTask();
    task.config = { ...task.config, projectId: "team-1", chapterId: 108 };
    task.status = "waiting";
    task.lastMessage = reason;
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    expect(await screen.findByText(reason)).toBeVisible();
    expect(screen.getByText("等待排程")).toBeVisible();
    expect(screen.queryByText("等待回体")).toBeNull();
  });

  it("keeps the last section reachable by keyboard in a long P25 menu", async () => {
    const task = showStoryTask();
    task.config = { ...task.config, projectId: "team-1", chapterId: 108 };
    const previous = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => cmd === "get_cn_main_story_plan"
      ? { chapterId: 108, quests: Array.from({ length: 80 }, (_, i) => ({ questId: 10801 + i, name: `第${i + 1}节` })) }
      : previous(cmd, args));
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    await user.click(await screen.findByRole("button", { name: "配置" }));
    const dialog = screen.getByRole("dialog");
    const start = await screen.findByRole("combobox", { name: "起始节次" });
    await user.click(start);
    expect(dialog).toContainElement(screen.getByRole("listbox"));
    await user.keyboard("{End}");
    await waitFor(() => expect(screen.getByRole("option", { name: "第80节" })).toHaveFocus());
    await user.keyboard("{Enter}");
    expect(start).toHaveTextContent("第80节");
    await user.click(screen.getByRole("button", { name: "保存配置" }));
    expect(current.tasks[0].config.startFromQuestId).toBe(10880);
  });

  function showPodTask() {
    const farm = current.tasks[1];
    current.tasks = [{
      ...farm, id: "storm_pod_clear", kind: "stormPodClear", priority: 20,
      title: "白纸化 / 冠位戴冠战（风暴罐清理）", config: { ...farm.config, minStormPods: 1 },
    }];
  }

  it("refreshes raid groups and cautions only for a selected P20 raid", async () => {
    showPodTask();
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    await user.click(await screen.findByRole("button", { name: "配置" }));
    const raid = { questId: 4000806, title: "大蛇·冻土 追忆战α", war: "终章", spot: "Lostbelt-No.1",
      kind: "raid", ap: 40, stormPods: 0, recommendLv: "120★★★" };
    vi.mocked(invoke).mockResolvedValueOnce([...grandQuests, raid]);
    await user.click(await screen.findByRole("button", { name: "刷新关卡目录" }));
    expect(invoke).toHaveBeenCalledWith("get_cn_activity_quests", { refresh: true });
    expect(screen.queryByText(/有人值守跑通/)).not.toBeInTheDocument();
    await user.click(await screen.findByRole("combobox", { name: "冠位戴冠战与柱子战" }));
    expect(screen.getByText("终章 · Lostbelt-No.1")).toBeVisible();
    vi.mocked(invoke).mockResolvedValueOnce({ ...current.tasks[0].config, questId: raid.questId,
      questLabel: raid.title, apCost: 40, activityStormPods: 0, minStormPods: 0 });
    await user.click(screen.getByRole("option", { name: /追忆战α · 推荐 Lv.120★★★ · 40 AP/ }));
    expect(await screen.findByText(/有人值守跑通 2 场/)).toBeVisible();
    expect(screen.queryByText(/未看到终章/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "刷新关卡目录" })).toBeEnabled();
    expect(screen.getByLabelText("最低风暴罐起刷数")).toHaveValue("0");
  });

  it.each(grandQuests)("binds an advanced P20 team and saves the $stormPods-pod activity cost", async (quest) => {
    showPodTask();
    const user = userEvent.setup();
    renderWithTheme(
      <Theme appearance={quest.stormPods === 0 ? "dark" : "light"}>
        <SchedulerPage onBack={vi.fn()} projects={sampleProjects} />
      </Theme>,
    );
    await user.click(await screen.findByRole("button", { name: "配置" }));
    expect(invoke).toHaveBeenCalledWith("get_cn_activity_quests");
    await user.click(screen.getByRole("combobox", { name: "绑定队伍" }));
    expect(screen.getByRole("option", { name: "白纸化泛用队" })).toBeVisible();
    await user.click(screen.getByRole("option", { name: "术冠（戴冠/高级）" }));
    await user.click(screen.getByRole("combobox", { name: "冠位戴冠战" }));
    const previous = { ...current.tasks[0].config, projectId: "grand-team" };
    const draft = {
      ...previous, questId: quest.questId, questLabel: quest.title,
      apCost: quest.ap, minApToStart: quest.ap, activityStormPods: quest.stormPods, minStormPods: quest.stormPods,
    };
    vi.mocked(invoke).mockResolvedValueOnce(draft);
    await user.click(screen.getByRole("option", {
      name: `${quest.war.split("\n")[1]} · ${quest.title} · ${quest.ap} AP · ${quest.stormPods} 风暴罐`,
    }));
    expect(invoke).toHaveBeenCalledWith("draft_cn_scheduler_pod_target", {
      config: previous, activityQuestId: quest.questId,
    });
    expect(screen.getByLabelText("目标关卡 ID")).toHaveValue(String(quest.questId));
    expect(screen.getByLabelText("关卡备注名")).toHaveValue(quest.title);
    expect(screen.getByLabelText("单场 AP")).toHaveValue(String(quest.ap));
    expect(screen.getByLabelText("最低风暴罐起刷数")).toHaveValue(String(quest.stormPods));
    await user.click(screen.getByRole("button", { name: "保存配置" }));
    expect(current.tasks[0].config).toEqual(draft);
    if (!quest.stormPods) expect(await screen.findByText(/不消耗风暴罐/)).toBeVisible();
  });

  it("filters P20 grand duels by class inside the dialog portal so rider quests are directly reachable", async () => {
    showPodTask();
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    await user.click(await screen.findByRole("button", { name: "配置" }));
    const dialog = screen.getByRole("dialog");

    const classSelect = await screen.findByRole("combobox", { name: "戴冠职阶" });
    await user.click(classSelect);
    const classListbox = screen.getByRole("listbox");
    expect(dialog.contains(classListbox)).toBe(true);
    await user.click(screen.getByRole("option", { name: "骑兵" }));

    await user.click(screen.getByRole("combobox", { name: "冠位戴冠战" }));
    const questListbox = screen.getByRole("listbox");
    expect(dialog.contains(questListbox)).toBe(true);
    expect(screen.queryByRole("option", { name: /魔术师/ })).toBeNull();
    expect(screen.getByRole("option", { name: "手动输入普通白纸化自由本 ID" })).toBeVisible();
    const riderOption = screen.getByRole("option", { name: /骑兵 · 冠位钻研战Ⅱ/ });
    expect(riderOption).toBeVisible();

    const previous = { ...current.tasks[0].config };
    const draft = {
      ...previous, questId: 701, questLabel: "冠位钻研战Ⅱ",
      apCost: 40, minApToStart: 40, activityStormPods: 1, minStormPods: 1,
    };
    vi.mocked(invoke).mockResolvedValueOnce(draft);
    await user.click(riderOption);
    expect(invoke).toHaveBeenCalledWith("draft_cn_scheduler_pod_target", {
      config: previous, activityQuestId: 701,
    });
  });

  it("keeps an expired P20 target distinct until the user switches to a manual chapter ID", async () => {
    showPodTask();
    current.logs = [{
      timestamp: 1_796_700_000, level: "warn", taskId: "storm_pod_clear",
      message: "原限时关卡已结束，已停用本任务，请在调度台重新选关并启用。",
    }];
    Object.assign(current.tasks[0].config, {
      questId: 699, questLabel: "首周戴冠", activityStormPods: 0, minStormPods: 0, apCost: 20,
    });
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    await waitFor(() => expect(screen.getByRole("log")).toHaveTextContent("已停用本任务"));
    expect(screen.getByRole("log")).not.toHaveTextContent("重试");
    await user.click(await screen.findByRole("button", { name: "配置" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("不在当前开放目录");
    await user.click(screen.getByRole("combobox", { name: "冠位戴冠战" }));
    vi.mocked(invoke).mockResolvedValueOnce({
      ...current.tasks[0].config, questId: null, questLabel: null,
      activityStormPods: null, minStormPods: 3, apCost: 35, minApToStart: 85,
    });
    await user.click(screen.getByRole("option", { name: "手动输入普通白纸化自由本 ID" }));
    expect(invoke).toHaveBeenCalledWith("draft_cn_scheduler_pod_target", {
      config: current.tasks[0].config, activityQuestId: null,
    });
    await user.type(screen.getByLabelText("目标关卡 ID"), "93040401");
    await user.click(screen.getByRole("button", { name: "保存配置" }));
    expect(current.tasks[0].config).toMatchObject({
      questId: 93040401, questLabel: null, activityStormPods: null, minStormPods: 3, apCost: 35, minApToStart: 85,
    });
  });

  it("preserves the draft on lookup failure and saves only the resolved backend target on retry", async () => {
    showPodTask();
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    await user.click(await screen.findByRole("button", { name: "配置" }));
    const threshold = screen.getByLabelText("起刷 AP 阈值");
    await user.clear(threshold);
    await user.type(threshold, "85");
    const select = screen.getByRole("combobox", { name: "冠位戴冠战" });
    await user.click(select);
    vi.mocked(invoke).mockRejectedValueOnce(new Error("目录暂不可用"));
    await user.click(screen.getByRole("option", { name: /骑兵/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("未切换关卡");
    expect(threshold).toHaveValue("85");
    expect(screen.getByLabelText("目标关卡 ID")).toHaveValue("");
    await user.click(select);
    const previous = { ...current.tasks[0].config, minApToStart: 85 };
    const draft = {
      ...previous, questId: 701, questLabel: "后台更新后的骑冠", apCost: 20, activityStormPods: 1,
    };
    let resolve!: (value: typeof draft) => void;
    vi.mocked(invoke).mockReturnValueOnce(new Promise<typeof draft>((done) => { resolve = done; }));
    await user.click(screen.getByRole("option", { name: /骑兵/ }));
    expect(invoke).toHaveBeenCalledWith("draft_cn_scheduler_pod_target", { config: previous, activityQuestId: 701 });
    const save = screen.getByRole("button", { name: "保存配置" });
    expect(save).toBeDisabled();
    expect(threshold).toBeDisabled();
    resolve(draft);
    await waitFor(() => expect(save).toBeEnabled());
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByLabelText("单场 AP")).toHaveValue("20");
    expect(screen.getByText("本次配置的单场上限为 20 AP、1 风暴罐。")).toBeVisible();
    expect(screen.getByLabelText("关卡备注名")).toHaveValue(draft.questLabel);
    expect(threshold).toHaveValue("85");
    await user.click(save);
    expect(current.tasks[0].config).toEqual(draft);
  });

  it("keeps the existing manual P20 quest editable if the activity catalog fails", async () => {
    showPodTask();
    current.tasks[0].config.questId = 93040401;
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    const edit = await screen.findByRole("button", { name: "配置" });
    vi.mocked(invoke).mockRejectedValueOnce(new Error("离线"));
    await user.click(edit);
    expect(await screen.findByRole("alert")).toHaveTextContent("活动关卡目录读取失败");
    const input = screen.getByLabelText("目标关卡 ID");
    expect(input).toHaveValue("93040401");
    await user.clear(input);
    await user.type(input, "93040402");
    await user.click(screen.getByRole("button", { name: "保存配置" }));
    expect(current.tasks[0].config.questId).toBe(93040402);
    expect(current.tasks[0].config.activityStormPods).toBeUndefined();
  });

  it("disables all immediate runs only while the terminal HUD probe is pending", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    const buttons = await screen.findAllByRole("button", { name: "立即执行" });
    let finishProbe!: () => void;
    vi.mocked(invoke).mockReturnValueOnce(new Promise<void>((resolve) => { finishProbe = resolve; }));
    await user.click(screen.getByRole("button", { name: "读取终端体力" }));
    for (const button of buttons) expect(button).toBeDisabled();
    await user.click(buttons[0]);
    expect(invoke).not.toHaveBeenCalledWith("run_cn_scheduler_task_now", expect.anything());
    finishProbe();
    await waitFor(() => buttons.forEach((button) => expect(button).toBeEnabled()));
  });

  it("renders live AP/Storm Pod metrics, zero-waste shield, and toggles start/stop", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);

    expect(await screen.findByText("149 / 149")).toBeVisible();
    expect(screen.getByText("3 / 9")).toBeVisible();
    expect(screen.getByText("0 苹果 · 0 石 · 0 令咒")).toBeVisible();
    expect(screen.getByText("终端体力与风暴罐巡检")).toBeVisible();

    await user.click(screen.getByRole("button", { name: "启动自动调度" }));
    expect(invoke).toHaveBeenCalledWith("start_cn_scheduler");
    expect(await screen.findByRole("button", { name: "停止自动调度" })).toBeVisible();

    await user.click(screen.getByRole("button", { name: "停止自动调度" }));
    expect(invoke).toHaveBeenCalledWith("stop_cn_scheduler");
  });

  it("toggles tasks, edits task config, jumps task to queue front, probes HUD, and updates breaker policy", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    await screen.findByText("日常自然体清体（种火 / 自由本）");

    await user.click(screen.getByRole("switch", { name: "启用 日常自然体清体（种火 / 自由本）" }));
    expect(invoke).toHaveBeenCalledWith("update_cn_scheduler_task", {
      patch: { taskId: "natural_ap_farm", enabled: true },
    });

    await user.click(screen.getAllByRole("button", { name: "配置" })[1]);
    await user.click(screen.getByRole("combobox", { name: "绑定队伍" }));
    expect(screen.queryByRole("option", { name: /术冠/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: "白纸化泛用队" }));
    await user.type(screen.getByRole("textbox", { name: "目标关卡 ID" }), "93040401");
    await user.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "update_cn_scheduler_task",
        expect.objectContaining({
          patch: expect.objectContaining({
            taskId: "natural_ap_farm",
            config: expect.objectContaining({ projectId: "team-1", questId: 93040401 }),
          }),
        }),
      ),
    );

    await user.click(screen.getAllByRole("button", { name: "立即执行" })[0]);
    expect(invoke).toHaveBeenCalledWith("run_cn_scheduler_task_now", { taskId: "terminal_hud_check" });

    await user.click(screen.getByRole("button", { name: "读取终端体力" }));
    expect(invoke).toHaveBeenCalledWith("probe_cn_terminal_hud");

    await user.click(screen.getByRole("button", { name: "熔断与通知" }));
    await user.type(screen.getByRole("textbox", { name: "异常推送 Webhook" }), "https://example.invalid/hook");
    await user.click(screen.getByRole("button", { name: "保存设置" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "update_cn_scheduler_policy",
        expect.objectContaining({
          patch: expect.objectContaining({ webhookUrl: "https://example.invalid/hook" }),
        }),
      ),
    );
  });

  it("loads dynamic Part 2 to OC4 FreeQueue preset in ZeroApChapterClear task dialog", async () => {
    const presetIds = [301, 302, 303, 304, 305, 306, 307, 308, 310, 311, 402, 403, 404, 405];
    const base = makeState();
    base.tasks.push({
      id: "zero_ap_chapter_clear",
      kind: "zeroApChapterClear",
      title: "闲时 0 AP 自由关首通 / 主线物语",
      description: "体力休眠空窗自动清理 0 AP 自由关首通",
      enabled: false,
      priority: 40,
      resumePolicy: "restart",
      config: {
        apCost: 0,
        apReserve: 0,
        minApToStart: 0,
        minStormPods: 0,
        maxRunsPerCycle: 1,
        intervalMinutes: 15,
      },
      status: "idle",
      nextRunAt: null,
      lastRunAt: null,
      lastMessage: "",
      consecutiveFailures: 0,
      totalRuns: 0,
      manualRunRequested: false,
    });
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_scheduler_snapshot") return base;
      if (cmd === "get_cn_zero_ap_queue_preset") {
        return {
          presetId: "part2_to_oc4",
          label: "第2部 第1章 → 奏章Ⅳ（14 章 · 178 关）",
          chapterIds: presetIds,
          totalQuests: 178,
          claimedQuests: 0,
          chapters: [],
        };
      }
      if (cmd === "list_cn_free_chapters") {
        return { chapters: [{ id: 405, name: "奏章Ⅳ", questCount: 13 }], updated: 1 };
      }
      if (cmd === "update_cn_scheduler_task") return base;
      return null;
    });

    const user = userEvent.setup();
    renderWithTheme(<SchedulerPage onBack={vi.fn()} projects={sampleProjects} />);
    await screen.findByText("闲时 0 AP 自由关首通 / 主线物语");
    const editButtons = screen.getAllByRole("button", { name: "配置" });
    await user.click(editButtons[editButtons.length - 1]);

    expect(invoke).not.toHaveBeenCalledWith("get_cn_activity_quests");
    await user.click(screen.getByRole("combobox", { name: "绑定队伍" }));
    expect(screen.queryByRole("option", { name: /术冠/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: "白纸化泛用队" }));
    await user.click(screen.getByRole("combobox", { name: "目标 0 AP 章节" }));
    await user.click(await screen.findByRole("option", { name: /第2部 第1章 → 奏章Ⅳ（14 章 · 178 关）/ }));
    await user.click(screen.getByRole("checkbox", { name: /忽略已领台账/ }));
    await user.click(screen.getByRole("button", { name: "保存配置" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "update_cn_scheduler_task",
        expect.objectContaining({
          patch: expect.objectContaining({
            taskId: "zero_ap_chapter_clear",
            config: expect.objectContaining({
              chapterClearMode: "freeQueue",
              chapterIds: presetIds,
              ignoreLedger: true,
            }),
          }),
        }),
      ),
    );
  });

  it("uses the persisted scheduler revision in the mock dock summary", async () => {
    const { invokeDevMock } = await import("../../../devMock");
    const initial = await invokeDevMock<SchedulerState>("get_cn_scheduler_snapshot");
    expect(initial.stateRevision).toBe(0);
    const getDock = () => invokeDevMock<CnActiveWorkflows>("get_cn_active_workflows");
    const sleeping = (await getDock()).scheduler!;
    expect(sleeping.dockToken).toBe(`Sleeping:${initial.stateRevision}`);
    const running = await invokeDevMock<SchedulerState>("start_cn_scheduler");
    expect(running.stateRevision).toBe(initial.stateRevision + 1);
    const now = await invokeDevMock<SchedulerState>("run_cn_scheduler_task_now", { taskId: "terminal_hud_check" });
    expect(now.stateRevision).toBe(running.stateRevision);
    const items = [{ kind: "scheduler", token: sleeping.dockToken }];
    await invokeDevMock("dismiss_cn_workflow_dock_items", { items });
    expect((await getDock()).scheduler?.dockToken).toBe(`Running:${now.stateRevision}`);
    const stopped = await invokeDevMock<SchedulerState>("stop_cn_scheduler");
    expect(stopped.stateRevision).toBe(now.stateRevision + 1);
    expect((await getDock()).scheduler).toBeNull();
  });
});
