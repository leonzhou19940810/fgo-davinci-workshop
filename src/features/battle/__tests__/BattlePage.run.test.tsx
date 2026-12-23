import { describe,expect,it,vi } from "vitest";

import { act,screen,waitFor } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";




import type { Project } from "../../../types/project";





import { mockProjectCommands } from "./helpers/BattlePageFixtures";

import { renderBattlePage } from "./helpers/BattlePageFixtures";

import { PROJECT } from "./helpers/BattlePageFixtures";

import { CASTER } from "./helpers/BattlePageFixtures";

import { SABER } from "./helpers/BattlePageFixtures";

import { BERSERKER } from "./helpers/BattlePageFixtures";
describe("BattlePage", () => {


  it("recovers the start button when shared status reports a startup error", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    const { finishRun } = renderBattlePage(PROJECT);

    await user.click(await screen.findByRole("button", { name: "开始任务" }));
    expect(screen.getByRole("button", { name: "停止任务" })).toBeEnabled();

    act(() => finishRun("error"));

    expect(screen.getByRole("button", { name: "开始任务" })).toBeEnabled();
  });


  it("passes support score, skill, and NP requirements to automation", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      supportStarMapScoreMin: 62,
      supportGrandStarMapScoreMin: 16,
      supportNoblePhantasmLevelMin: 2,
      supportSkillLevelMins: [10, null, 9],
      supportAppendSkillLevelMins: [null, 10, null, null, 6],
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          supportStarMapScoreMin: 62,
          supportGrandStarMapScoreMin: 16,
          supportNoblePhantasmLevelMin: 2,
          supportSkillLevelMins: [10, null, 9],
          supportAppendSkillLevelMins: [null, 10, null, null, 6],
        }),
      });
    });
  });


  it("passes the command-card critical chance preference to automation", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      preferHigherCriticalChance: true,
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          preferHigherCriticalChance: true,
        }),
      });
    });
  });


  it("passes the selected support servant variant to automation", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      supportServantId: 444,
      supportServantVariantKey: "444:1",
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          supportServantId: 444,
          supportServantVariantKey: "444:1",
        }),
      });
    });
  });


  it("passes grand support craft essence requirements to automation", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      supportGrandMode: true,
      supportGrandCraftEssenceIds: [1001, null, 1003],
      supportGrandCraftEssenceIdLists: [[1001, 1002], [], [1003]],
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          supportGrandMode: true,
          supportGrandCraftEssenceIds: [1001, null, 1003],
          supportGrandCraftEssenceIdLists: [[1001, 1002], [], [1003]],
        }),
      });
    });
  });


  it("blocks grand battle start until at least one grand servant is selected", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    const callbacks = renderBattlePage({
      ...PROJECT,
      advancedMode: true,
      grandServants: [],
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    expect(screen.getByText("无法开始战斗")).toBeInTheDocument();
    expect(screen.getByText("戴冠战需要选择 1 到 2 名冠位从者")).toBeInTheDocument();
    expect(callbacks.onAutomationStart).not.toHaveBeenCalled();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === "start_automation")).toBe(false);
  });


  it("requires both single and aoe roles before starting a lancer grand battle", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    const callbacks = renderBattlePage({
      ...PROJECT,
      advancedMode: true,
      grandClass: "lancer",
      grandServants: [
        { slotIndex: 0, npCard: "auto", priority: "damage", lancerRole: "single" },
      ],
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    expect(screen.getByText("枪阶戴冠战需要分别选择单体和光炮从者")).toBeInTheDocument();
    expect(callbacks.onAutomationStart).not.toHaveBeenCalled();
  });


  it("returns to command configuration for missing special roles without starting a task", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    const callbacks = renderBattlePage({ ...PROJECT, advancedMode: true, grandClass: "lancer", grandServants: [] });
    await user.click(await screen.findByRole("button", { name: "开始任务" }));
    await user.click(screen.getByRole("button", { name: "检查冠位配置" }));
    expect(callbacks.onBack).toHaveBeenCalledOnce();
    expect(callbacks.onAutomationStart).not.toHaveBeenCalled();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === "start_automation")).toBe(false);
    expect(screen.queryByText("无法开始战斗")).not.toBeInTheDocument();
  });


  it("starts with the backend-linked owned grand without asking to select the role again", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    const linkedMain = { formationLinked: true, memberId: "slot-0", slotIndex: 0, servantId: CASTER.id, isSupport: false, role: "main" as const, npCard: "auto" as const, priority: "damage" as const };
    const callbacks = renderBattlePage({
      ...PROJECT, advancedMode: true, grandClass: "caster", supportServantId: CASTER.id,
      slots: PROJECT.slots.map((slot, index) => index === 0 ? { ...slot, servantId: CASTER.id, ownedGrandMode: true } : slot),
      grandServants: [linkedMain],
    });
    await user.click(await screen.findByRole("button", { name: "开始任务" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("start_automation", { config: expect.objectContaining({ grandClass: "caster", grandServants: [linkedMain] }) }));
    expect(callbacks.onAutomationStart).toHaveBeenCalledOnce();
    expect(screen.queryByText("无法开始战斗")).not.toBeInTheDocument();
  });


  it("defaults legacy grand battle projects to saber without blocking other classes", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      advancedMode: true,
      grandServants: [{ slotIndex: 0, npCard: "auto", priority: "damage" }],
      slots: [
        { id: "slot-0", type: "servant", servantId: CASTER.id },
        { id: "slot-1", type: "servant", servantId: null },
        { id: "slot-2", type: "support", servantId: null },
        { id: "slot-3", type: "servant", servantId: null },
        { id: "slot-4", type: "servant", servantId: null },
        { id: "slot-5", type: "servant", servantId: null },
      ],
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          grandClass: "saber",
          grandServants: [{ slotIndex: 0, npCard: "auto", priority: "damage" }],
        }),
      });
    });
  });


  it("starts berserker grand battle even when a grand servant slot is not berserker", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      advancedMode: true,
      grandClass: "berserker",
      grandServants: [{ slotIndex: 0, npCard: "auto", priority: "damage" }],
      slots: [
        { id: "slot-0", type: "servant", servantId: SABER.id },
        { id: "slot-1", type: "servant", servantId: null },
        { id: "slot-2", type: "support", servantId: null },
        { id: "slot-3", type: "servant", servantId: null },
        { id: "slot-4", type: "servant", servantId: null },
        { id: "slot-5", type: "servant", servantId: null },
      ],
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          grandClass: "berserker",
          grandServants: [{ slotIndex: 0, npCard: "auto", priority: "damage" }],
        }),
      });
    });
  });


  it("starts berserker grand battle when all selected servants match", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      advancedMode: true,
      grandClass: "berserker",
      supportServantId: BERSERKER.id,
      grandServants: [{ slotIndex: 0, npCard: "auto", priority: "damage" }],
      slots: [
        { id: "slot-0", type: "servant", servantId: BERSERKER.id },
        { id: "slot-1", type: "servant", servantId: null },
        { id: "slot-2", type: "support", servantId: null },
        { id: "slot-3", type: "servant", servantId: null },
        { id: "slot-4", type: "servant", servantId: null },
        { id: "slot-5", type: "servant", servantId: null },
      ],
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          grandClass: "berserker",
          grandServants: [{ slotIndex: 0, npCard: "auto", priority: "damage" }],
        }),
      });
    });
  });


  it("persists count mode and repeat count from the inline stepper", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      repeatMission: true,
      repeatMode: "count",
      repeatCount: 11,
    });

    await user.click(await screen.findByRole("button", { name: "增加重复次数" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_project", {
        project: expect.objectContaining({
          id: "project-1",
          repeatMission: true,
          repeatMode: "count",
          repeatCount: 12,
        }),
      });
    });
  });


  it("shows run progress in the count control and footer while running", () => {
    mockProjectCommands();
    renderBattlePage(
      {
        ...PROJECT,
        repeatMission: true,
        repeatMode: "count",
        repeatCount: 10,
      },
      [SABER, BERSERKER, CASTER],
      {
        phase: "running",
        startedAtMs: 0,
        endedAtMs: null,
        lastCompletedAtMs: 1_000,
        completedRuns: 1,
        maxRuns: 10,
        apRecoveryUsage: { gold: 0, silver: 0, bronze: 0, copper: 0, rainbow: 0 },
      },
    );

    expect(screen.queryByRole("spinbutton", { name: "重复次数" })).not.toBeInTheDocument();
    expect(screen.getByText("1/10")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "开始任务" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "停止任务" })).toBeEnabled();
  });


  it("removes the standalone advanced settings entry", () => {
    mockProjectCommands();
    renderBattlePage(PROJECT);
    expect(screen.queryByRole("button", { name: "高级设置" })).not.toBeInTheDocument();
  });


  it.each(["correspondingClass", "allClasses", "both"] as const)(
    "passes the saved support class filter mode %s to automation",
    async (supportClassFilterMode) => {
      const user = userEvent.setup();
      mockProjectCommands();
      renderBattlePage({ ...PROJECT, recognitionSettings: { supportClassFilterMode } });
      await user.click(await screen.findByRole("button", { name: "开始任务" }));
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith("start_automation", {
          config: expect.objectContaining({ supportClassFilterMode }),
        });
      });
    },
  );


  it("passes enabled five-star CE drop stop settings to automation", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      recognitionSettings: {
        stopOnFiveStarCeDrop: true,
        fiveStarCeDropTargetCount: 3,
      },
    });

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          stopOnFiveStarCeDrop: true,
          fiveStarCeDropTargetCount: 3,
        }),
      });
    });
  });


  it("passes disabled five-star CE drop stop settings to automation by default", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage(PROJECT);

    await user.click(await screen.findByRole("button", { name: "开始任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          stopOnFiveStarCeDrop: false,
          fiveStarCeDropTargetCount: 1,
        }),
      });
    });
  });


  it("saves saint quartz on switch toggle and warns before start", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage(PROJECT);

    await user.click(await screen.findByRole("checkbox", { name: /圣晶石/ }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_project", {
        project: expect.objectContaining({
          id: "project-1",
          apRecoveryItems: ["rainbow"],
        }),
      });
    });

    await user.click(screen.getByRole("button", { name: "开始任务" }));

    expect(screen.getByText("确认开始任务")).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === "start_automation")).toBe(false);

    await user.click(screen.getByRole("button", { name: "确认开始" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          apRecoveryItems: ["rainbow"],
        }),
      });
    });
  });


  it("waits for acknowledged run settings before starting and uses the backend reply", async () => {
    const user = userEvent.setup();
    let accept!: (project: Project) => void;
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "update_project"
      ? new Promise<Project>(resolve => { accept = resolve; }) : null);
    const initial: Project = { ...PROJECT, repeatMission: true, repeatMode: "count", repeatCount: 2 };
    const callbacks = renderBattlePage(initial);
    await user.click(await screen.findByRole("button", { name: "增加重复次数" }));
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    expect(invoke).toHaveBeenCalledWith("update_project", { project: expect.objectContaining({ repeatCount: 3 }) });
    expect(callbacks.onAutomationStart).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith("start_automation", expect.anything());
    await act(async () => { accept({ ...initial, repeatCount: 4 }); });
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("start_automation", {
      config: expect.objectContaining({ maxMissionRuns: 4 }),
    }));
  });

  it("rechecks the acknowledged rainbow authorization after a delayed save", async () => {
    const user = userEvent.setup();
    let accept!: (project: Project) => void;
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "update_project"
      ? new Promise<Project>(resolve => { accept = resolve; }) : null);
    const initial: Project = { ...PROJECT, repeatMission: true, repeatMode: "count", repeatCount: 2 };
    const callbacks = renderBattlePage(initial);
    await user.click(await screen.findByRole("button", { name: "增加重复次数" }));
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    await act(async () => { accept({ ...initial, repeatCount: 3, apRecoveryItems: ["rainbow"] }); });
    expect(await screen.findByRole("button", { name: "确认开始" })).toBeVisible();
    expect(callbacks.onAutomationStart).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith("start_automation", expect.anything());
  });

  it("hides the selected stop-after-current action when the task completes", async () => {
    mockProjectCommands();
    const user = userEvent.setup();
    const { finishRun } = renderBattlePage(PROJECT);
    await user.click(screen.getByRole("button", { name: "开始任务" }));
    await user.click(screen.getByRole("button", { name: "运行完当前轮次后停止" }));
    await screen.findByRole("button", { name: "本轮结束后将停止" });

    act(() => finishRun("finished"));

    expect(screen.getByRole("button", { name: "开始任务" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "本轮结束后将停止" })).not.toBeInTheDocument();
  });


  it("keeps the task active until the backend confirms the stop", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    const callbacks = renderBattlePage(PROJECT);

    await user.click(await screen.findByRole("button", { name: "开始任务" }));
    await user.click(screen.getByRole("button", { name: "停止任务" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("stop_automation");
      expect(callbacks.onLogEntry).toHaveBeenCalledWith("已请求停止自动化");
      expect(screen.getByRole("button", { name: "返回" })).toBeDisabled();
    });
  });
});
