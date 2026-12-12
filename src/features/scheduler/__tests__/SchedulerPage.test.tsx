import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke, listen } from "../../../tauri";
import type { Project } from "../../../types/project";
import type { SchedulerState } from "../../../types/scheduler";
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
];

function makeState(overrides: Partial<SchedulerState> = {}): SchedulerState {
  const now = 1_796_700_000;
  return {
    phase: "stopped",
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

  beforeEach(() => {
    vi.resetAllMocks();
    current = makeState();
    vi.mocked(listen).mockResolvedValue(() => {});
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_cn_scheduler_snapshot") return structuredClone(current);
      if (cmd === "start_cn_scheduler") {
        current = { ...current, phase: "running", message: "调度器已启动" };
        return structuredClone(current);
      }
      if (cmd === "stop_cn_scheduler") {
        current = { ...current, phase: "stopped", message: "已手动停止自动调度" };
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
        current = { ...current, phase: "running", activeTaskId: (args as { taskId: string }).taskId, message: "已插队执行" };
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
});
