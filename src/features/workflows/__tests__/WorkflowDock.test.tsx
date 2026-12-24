import { Theme } from "@radix-ui/themes";
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke, listen } from "../../../tauri";
import type { CnActiveWorkflows } from "../../../types/activeWorkflows";
import type { BondWorkflow } from "../../../types/bondWorkflow";
import { WorkflowDock } from "../WorkflowDock";

vi.mock("../../../tauri", () => ({
  invoke: vi.fn(),
  listen: vi.fn(async () => () => {}),
}));

const emptyWorkflows = (overrides: Partial<CnActiveWorkflows> = {}): CnActiveWorkflows => ({
  ember: null,
  bond: null,
  maintenance: null,
  chapterClear: null,
  ...overrides,
});

beforeEach(() => {
  vi.resetAllMocks();
});

describe("WorkflowDock", () => {
  it("renders nothing when no background workflow is active and polls via one aggregated command", async () => {
    vi.mocked(invoke).mockResolvedValue(emptyWorkflows());
    renderWithTheme(<WorkflowDock />);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_cn_active_workflows"));
    expect(screen.queryByRole("region", { name: "后台任务进度" })).not.toBeInTheDocument();
  });

  it("renders a persisted ember batch with an attention badge and confirms only its workflow id", async () => {
    const user = userEvent.setup();
    const ember = {
      id: "saved-run",
      stage: "awaitingApproval" as const,
      target: { servant: "水妃摩根", current: 109, cap: 110, remaining: 0, portrait: [], thumbnail: [], serial: "s" },
      goal: 110,
      questId: 1,
      expectedAp: 20,
      runs: 1,
      completedRuns: 1,
      budget: null,
      batch: { servant: "水妃摩根", current: 109, cap: 110, goal: 110, remaining: 0, stars: [4, 4, 5, 5], experience: 496800, qp: 40080, portrait: [], badges: [] },
      message: "本批种火已选好",
      serial: "s",
      bondTicket: null,
      spentCards: 0,
      spentQp: 0,
      batches: 0,
      batchesSinceFarm: 0,
      refillRuns: 0,
    };
    vi.mocked(invoke)
      .mockResolvedValueOnce(emptyWorkflows({ ember }))
      .mockResolvedValueOnce({ ...ember, stage: "completed", message: "本批强化完成", batch: null });

    renderWithTheme(<WorkflowDock />);
    expect(await screen.findByText(/40,080 QP/)).toBeVisible();
    expect(screen.getByText("待你确认")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "确认本批强化" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("approve_cn_ember_workflow", { id: "saved-run" }));
    expect(await screen.findByText("本批强化完成")).toBeVisible();
    expect(screen.queryByRole("button", { name: "确认本批强化" })).toBeNull();
  });

  it("stops a returning ember workflow and shows cumulative spending during readingResult", async () => {
    const user = userEvent.setup();
    const ember = {
      id: "loop",
      stage: "readingResult" as const,
      target: { servant: "水妃摩根", current: 102, cap: 110, remaining: 0, portrait: [], thumbnail: [], serial: "s" },
      goal: 105,
      questId: 1,
      expectedAp: 20,
      runs: 1,
      completedRuns: 1,
      budget: { maxCards: 60, maxQp: 60000 },
      batch: null,
      message: "本批已完成，正在核对实际等级和经验",
      serial: "s",
      bondTicket: null,
      spentCards: 40,
      spentQp: 40000,
      batches: 2,
      batchesSinceFarm: 0,
      refillRuns: 0,
    };
    vi.mocked(invoke)
      .mockResolvedValueOnce(emptyWorkflows({ ember }))
      .mockResolvedValueOnce({ ...ember, stage: "stopped", message: "已停止" });

    renderWithTheme(<WorkflowDock />);
    expect(await screen.findByText("水妃摩根 · Lv. 102 → 105")).toBeVisible();
    expect(screen.getByText(/已完成 2 批 · 累计 40 张 \/ 40,000 QP/)).toBeVisible();
    expect(screen.getByText(/总预算 60 张 \/ 60,000 QP/)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "停止补刷与强化" }));
    expect(invoke).toHaveBeenCalledWith("stop_cn_ember_workflow", { id: "loop" });
    expect(await screen.findByText("已停止")).toBeVisible();
  });

  it("auto-previews a pending bond workflow and resumes remaining rounds only after confirmation", async () => {
    const initial: BondWorkflow = {
      id: "bond-1",
      phase: "awaitingPreview",
      servant: "阿尔托莉雅·潘德拉贡",
      level: 10,
      completedRuns: 3,
      remainingRuns: 5,
      quote: null,
      message: "已保存满绊对象",
      route: { questId: 93040504, ap: 21, title: "禁果之园", ember: false },
    };
    const quote = {
      servant: initial.servant,
      level: 10,
      previousCap: 10,
      nextCap: 11,
      lanterns: 1,
      ownedLanterns: 23,
      qp: 10000000,
      ownedQp: 20000000,
      portrait: [1],
    };
    let state: BondWorkflow = { ...initial };
    const resources = { lanterns: 23, qp: 20000000, runs: 0 };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") return emptyWorkflows({ bond: structuredClone(state) });
      if (cmd === "prepare_cn_bond_workflow") {
        state = { ...state, phase: "awaitingApproval", quote, message: "请核对梦火预览" };
        return structuredClone(state);
      }
      if (cmd === "apply_cn_bond_workflow") {
        resources.lanterns -= 1;
        resources.qp -= quote.qp;
        resources.runs += 5;
        state = { ...state, phase: "finished", message: "已启动原关卡的剩余场数" };
        return structuredClone(state);
      }
      return null;
    });

    const user = userEvent.setup();
    renderWithTheme(<WorkflowDock />);
    const confirm = await screen.findByRole("button", { name: "确认使用梦火并续刷" });
    expect(resources).toEqual({ lanterns: 23, qp: 20000000, runs: 0 });
    expect(screen.getByText(/10,000,000 QP/)).toBeVisible();
    await user.click(confirm);
    await waitFor(() => expect(screen.getByText("已启动原关卡的剩余场数")).toBeVisible());
    expect(resources).toEqual({ lanterns: 22, qp: 10000000, runs: 5 });
    expect(invoke).toHaveBeenCalledWith("apply_cn_bond_workflow", expect.objectContaining({ verify: false }));
  });

  it("handles submitted verification and manual return for bond workflows without catalog routes", async () => {
    const base: BondWorkflow = {
      id: "bond-2",
      phase: "submitted",
      servant: "梅林",
      level: 10,
      completedRuns: 1,
      remainingRuns: 4,
      quote: {
        servant: "梅林",
        level: 10,
        previousCap: 10,
        nextCap: 11,
        lanterns: 1,
        ownedLanterns: 5,
        qp: 10000000,
        ownedQp: 30000000,
        portrait: [1],
      },
      message: "请核对开放结果",
      route: null,
    };
    let state: BondWorkflow = { ...base };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") return emptyWorkflows({ bond: structuredClone(state) });
      if (cmd === "apply_cn_bond_workflow") {
        state = { ...state, phase: "opened", message: "请手动返回原关卡助战页" };
        return structuredClone(state);
      }
      if (cmd === "resume_cn_bond_workflow") {
        state = { ...state, phase: "finished", message: "已继续原任务" };
        return structuredClone(state);
      }
      return null;
    });

    const user = userEvent.setup();
    renderWithTheme(<WorkflowDock />);
    await user.click(await screen.findByRole("button", { name: "核对开放结果" }));
    expect(invoke).toHaveBeenCalledWith("apply_cn_bond_workflow", { id: "bond-2", verify: true });
    await user.click(await screen.findByRole("button", { name: "已返回原关助战，继续" }));
    expect(invoke).toHaveBeenCalledWith("resume_cn_bond_workflow", { id: "bond-2", manualReturned: true });
  });

  it("requires manual inventory acknowledgement without presenting a replay or cancellation", async () => {
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_cn_active_workflows" ?
      emptyWorkflows({ maintenance: {
        id: "inventory", phase: "paused", message: "待核对", completedRuns: 1, remainingRuns: 9,
        purchased: 0, manaPrismsSpent: 0, purchaseLimit: 0, manaPrismLimit: 0, rotations: 0,
        dreamfiresUsed: 0, dreamfireLimit: 0, enhanceTriggers: 1, enhancedBatches: 2,
        enhancedCards: 37, enhancedQp: 61000, needsVerification: true, pendingEnhancement: true,
        canRetry: false,
      } }) : null);
    renderWithTheme(<WorkflowDock />);
    const card = await screen.findByRole("region",{name:"自动续刷进度"});
    expect(card).toHaveTextContent("已核对 2 批 · 种火 37 张 · QP 61,000");
    expect(screen.queryByRole("button",{name:"停止任务"})).toBeNull();
    expect(screen.queryByRole("button",{name:"核对操作结果"})).toBeNull();
    await userEvent.setup().click(screen.getByRole("button",{name:"我已核对强化结果，结束本次任务"}));
    expect(invoke).toHaveBeenCalledWith("acknowledge_cn_inventory_batch",{id:"inventory"});
    expect(invoke).not.toHaveBeenCalledWith("retry_cn_battle_maintenance",expect.anything());
  });

  it("routes uncertain maintenance purchases to verification and omits retry while backend is busy", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) =>
      cmd === "get_cn_active_workflows"
        ? emptyWorkflows({
            maintenance: {
              id: "task",
              phase: "submitted",
              message: "购买结果待核对",
              completedRuns: 9,
              remainingRuns: 11,
              purchased: 9,
              manaPrismsSpent: 90,
              purchaseLimit: 20,
              manaPrismLimit: 200,
              rotations: 1,
              dreamfiresUsed: 2,
              dreamfireLimit: 3,
              needsVerification: true,
              canRetry: true,
            },
          })
        : null,
    );

    renderWithTheme(<WorkflowDock />);
    const region = await screen.findByRole("region", { name: "自动续刷进度" });
    expect(region).toHaveTextContent("已完成 9 场 · 剩余 11 场");
    expect(region).toHaveTextContent("已补购 9/20 罐");
    expect(region).toHaveTextContent("已自动喂梦火 2/3 次");
    await userEvent.setup().click(screen.getByRole("button", { name: "核对操作结果" }));
    expect(invoke).toHaveBeenCalledWith("retry_cn_battle_maintenance", { id: "task" });
  });

  it.each([
    ["跳过本关并继续", "skip_current_cn_chapter_clear_quest", false],
    ["撤退并重开本关（0 AP）", "retreat_and_retry_cn_chapter_clear_quest", true],
  ] as const)("routes paused queue action %s only on click", async (label, command, safe) => {
    const chapterClear = {
      id: "paused-queue", chapterId: 404, chapterName: "奏章Ⅲ", projectId: "p",
      stage: "paused" as const, mode: "freeQueue" as const,
      pausedInBattle: true, canSafeRetreatZeroAp: safe, currentQuestId: 1,
      quests: [{ questId: 1, title: "地点", spot: "地点", status: "paused" as const, completedRuns: 0, message: "" }],
      completedQuests: 0, skippedQuests: 0, totalQuests: 1, battleRuns: 0, message: "暂停",
    };
    vi.mocked(invoke).mockImplementation(async cmd =>
      cmd === "get_cn_active_workflows" ? emptyWorkflows({ chapterClear }) : { ...chapterClear, stage: "scanning" });
    renderWithTheme(<WorkflowDock />);
    const button = await screen.findByRole("button", { name: label });
    if (!safe) expect(screen.queryByRole("button", { name: /撤退并重开/ })).not.toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith(command, expect.anything());
    await userEvent.setup().click(button);
    expect(invoke).toHaveBeenCalledWith(command, { workflowId: chapterClear.id });
  });

  it("offers skipping the current chapter in WorkflowDock for paused multi-chapter freeQueue", async () => {
    const chapterClear = {
      id: "paused-heiankyo", chapterId: 307, chapterName: "平安京", projectId: "p",
      stage: "paused" as const, mode: "freeQueue" as const,
      pausedByActivityEnd: true, pausedInBattle: false, canSkipCurrentChapter: true, currentQuestId: 30702,
      quests: [
        { questId: 30702, chapterId: 307, title: "中川附近", spot: "贵族宅邸", status: "pending" as const, completedRuns: 0, message: "" },
        { questId: 30801, chapterId: 308, title: "康沃尔", spot: "康沃尔", status: "pending" as const, completedRuns: 0, message: "" },
      ],
      completedQuests: 0, skippedQuests: 3, totalQuests: 5, battleRuns: 0, message: "连续 3 关确认非 0 AP",
    };
    vi.mocked(invoke).mockImplementation(async cmd =>
      cmd === "get_cn_active_workflows" ? emptyWorkflows({ chapterClear }) : { ...chapterClear, stage: "scanning" });
    renderWithTheme(<WorkflowDock />);
    const btn = await screen.findByRole("button", { name: "跳过本章继续下一章" });
    await userEvent.setup().click(btn);
    expect(invoke).toHaveBeenCalledWith("skip_current_cn_chapter_clear_chapter", { workflowId: chapterClear.id });
  });

  it.each(["light", "dark"] as const)("offers the chapter action without preparing a dreamfire preview (%s)", async appearance => {
    const chapterClear = {
      id: "bond-paused", stage: "paused" as const, mode: "freeQueue" as const,
      currentQuestId: 1, chapterId: 404, chapterName: "奏章Ⅲ", projectId: "p",
      quests: [], completedQuests: 1, skippedQuests: 0, totalQuests: 2, battleRuns: 1,
      awaitingManualConfirmation: true, message: "候补用尽",
      bondRotation: { enabled: true, mode: "listed" as const, rotations: 2, needsVerification: false, advice: { b: "请核对礼装" },
        blocked: "候补用尽", canContinueWithoutRotation: true },
    };
    const closedTicket = {
      id: "old", phase: "cancelled" as const, servant: "阿拉什", level: 10,
      completedRuns: 1, remainingRuns: 0, quote: null, message: "已自动关闭",
      route: null, config: { chapterClear: true },
    };
    vi.mocked(invoke).mockImplementation(async cmd =>
      cmd === "get_cn_active_workflows" ? emptyWorkflows({ chapterClear, bond: closedTicket }) : { ...chapterClear, stage: "scanning" });
    renderWithTheme(<WorkflowDock />, {
      wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
    });
    const proceed = await screen.findByRole("button", { name: "不换人继续" });
    expect(screen.queryByText("已自动关闭")).toBeNull();
    expect(screen.getByText("请核对礼装")).toBeInTheDocument();
    expect(screen.getByText("已换人 2 次")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "重新核对并继续" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "取消并清除任务" })).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("prepare_cn_bond_workflow", expect.anything());
    await userEvent.setup().click(proceed);
    expect(invoke).toHaveBeenCalledWith("continue_cn_chapter_clear_without_rotation", { workflowId: chapterClear.id });
  });

  it("suppresses auto-preview for legacy chapter-suspect bond tickets even after chapter state changes while keeping manual actions", async () => {
    const suspectBond: BondWorkflow = {
      id: "legacy-bond",
      origin: "legacyUnknown",
      legacyChapterSuspect: true,
      phase: "awaitingPreview",
      servant: "森长可",
      level: 10,
      completedRuns: 1,
      remainingRuns: 0,
      quote: null,
      message: "已保存满绊从者和原任务，等待核对梦火预览",
      route: { questId: 93030705, ap: 0, title: "前线地下", ember: false },
    };
    let chapterListener: (() => void) | undefined;
    const { listen } = await import("../../../tauri");
    vi.mocked(listen).mockImplementation(async (event, cb) => {
      if (event === "cn-chapter-clear-workflow") chapterListener = cb as () => void;
      return () => {};
    });
    let polls = 0;
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") {
        polls += 1;
        // Poll 1 flags suspect; Poll 2 simulates chapter stopped/resumed so flag drops to false.
        return emptyWorkflows({
          bond: polls === 1 ? suspectBond : { ...suspectBond, legacyChapterSuspect: false },
        });
      }
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<WorkflowDock />);
    expect(await screen.findByText(/检测到旧版 0 AP 首通留下的疑似满绊提示/)).toBeVisible();
    // Trigger a refresh after chapter state change.
    chapterListener?.();
    await waitFor(() => expect(polls).toBeGreaterThanOrEqual(2));
    expect(invoke).not.toHaveBeenCalledWith("prepare_cn_bond_workflow", expect.anything());
    expect(screen.getByText(/检测到旧版 0 AP 首通留下的疑似满绊提示/)).toBeVisible();
    expect(screen.getByRole("button", { name: "重新读取梦火预览" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "取消梦火续刷" }));
    expect(invoke).toHaveBeenCalledWith("cancel_cn_bond_workflow", { id: "legacy-bond" });
  });

  it.each(["light", "dark"] as const)("offers verification for a stopped selection (%s)", async appearance => {
    const chapterClear = {
      id: "verify-swap", stage: "stopped" as const, mode: "freeQueue" as const,
      currentQuestId: 1, chapterId: 404, chapterName: "奏章Ⅲ", projectId: "p",
      quests: [], completedQuests: 0, skippedQuests: 0, totalQuests: 2, battleRuns: 0,
      message: "已保留换人回执",
      bondRotation: { enabled: true, mode: "listed" as const, rotations: 0, advice: {}, needsVerification: true },
    };
    vi.mocked(invoke).mockImplementation(async cmd =>
      cmd === "get_cn_active_workflows" ? emptyWorkflows({ chapterClear }) : { ...chapterClear, stage: "scanning" });
    renderWithTheme(<WorkflowDock />, {
      wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
    });
    const resume = await screen.findByRole("button", { name: "重新核对并继续" });
    expect(screen.getByRole("button", { name: "取消并清除任务" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: /不换人继续|停止清理|收起/ })).toBeNull();
    await userEvent.setup().click(resume);
    expect(invoke).toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", { workflowId: chapterClear.id });
  });

  it.each(["paused", "interrupted", "stopped"] as const)("clears a saved %s chapter without any device check", async stage => {
    const chapterClear = {
      id: "old", stage, currentQuestId: 1, chapterId: 404, chapterName: "奏章Ⅲ", projectId: "p",
      quests: [], completedQuests: 0, skippedQuests: 0, totalQuests: 1, battleRuns: 0, message: "离线",
    };
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_cn_active_workflows" ? emptyWorkflows({ chapterClear }) : null);
    renderWithTheme(<WorkflowDock />);
    await userEvent.setup().click(await screen.findByRole("button", { name: "取消并清除任务" }));
    expect(invoke).toHaveBeenCalledWith("cancel_cn_chapter_clear_workflow", { workflowId: "old" });
    expect(invoke).not.toHaveBeenCalledWith("check_adb");
    expect(screen.queryByText("离线")).not.toBeInTheDocument();
  });

  it.each([false, true])("shows the saved chapter AP policy and routes resume/open actions (natural=%s)", async (allowNaturalAp) => {
    const onOpenChapterClear = vi.fn();
    const chapterClear = {
      id: "cc-1",
      allowNaturalAp,
      chapterId: 400,
      chapterName: "奏章Ⅲ",
      projectId: "p1",
      stage: "paused" as const,
      quests: [],
      currentQuestId: 9401,
      completedQuests: 3,
      skippedQuests: 1,
      totalQuests: 8,
      battleRuns: 9,
      message: "请核对当前关卡 AP 后继续",
    };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") return emptyWorkflows({ chapterClear });
      if (cmd === "resume_cn_chapter_clear_workflow") return { ...chapterClear, stage: "scanning", message: "正在恢复" };
      return null;
    });

    const user = userEvent.setup();
    renderWithTheme(<WorkflowDock onOpenChapterClear={onOpenChapterClear} />);
    const region = await screen.findByRole("region", { name: "推图进度" });
    expect(region).toHaveTextContent("奏章Ⅲ");
    expect(region).toHaveTextContent("待你确认");
    expect(region).toHaveTextContent(allowNaturalAp ? "自然体 · 禁苹果/石/令咒" : "0 AP · 禁石 · 禁令咒 · 禁苹果/茶壶/风暴罐");
    expect(region).not.toHaveTextContent(allowNaturalAp ? "0 AP" : "自然体");
    await user.click(screen.getByRole("button", { name: "查看清单" }));
    expect(onOpenChapterClear).toHaveBeenCalledOnce();
    await user.click(screen.getByRole("button", { name: "重新核对并继续" }));
    expect(invoke).toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", { workflowId: "cc-1" });
  });

  it("displays Main Interlude story-list mode label and counters in the dock", async () => {
    const chapterClear = {
      id: "story-1",
      mode: "storyList" as const,
      chapterId: 8354,
      chapterName: "圣诞节2018（冥界的圣诞快乐）",
      projectId: "p1",
      stage: "entering" as const,
      quests: [],
      currentQuestId: 94046901,
      completedQuests: 3,
      skippedQuests: 0,
      totalQuests: 4,
      battleRuns: 2,
      message: "「第4节」：跳过剧情",
    };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") return emptyWorkflows({ chapterClear });
      return null;
    });

    renderWithTheme(<WorkflowDock />);
    const region = await screen.findByRole("region", { name: "推图进度" });
    expect(region).toHaveTextContent("主线物语 0 AP · 圣诞节2018（冥界的圣诞快乐）");
    expect(region).toHaveTextContent("已完成 3 节 · 累计 2 场战斗");
  });

  it("displays FreeQueue multi-chapter progress and skip breakdown in the dock", async () => {
    const chapterClear = {
      id: "queue-dock-1",
      mode: "freeQueue" as const,
      chapterId: 307,
      chapterName: "第2部 第5.5章 地狱界曼荼罗 平安京",
      projectId: "p1",
      stage: "scanning" as const,
      currentChapterIndex: 6,
      queuedChapterIds: [301, 302, 303, 304, 305, 306, 307, 308, 310, 311, 402, 403, 404, 405],
      chapters: Array.from({ length: 14 }, (_, idx) => ({
        chapterId: 301 + idx,
        chapterName: `章${idx + 1}`,
        status: idx < 6 ? "completed" as const : "pending" as const,
        totalQuests: 10,
        completedQuests: idx === 0 ? 5 : 0,
        skippedQuests: idx === 0 ? 5 : idx === 1 ? 3 : 0,
        skippedClaimed: idx === 0 ? 5 : 0,
        skippedNotZeroAp: idx === 1 ? 2 : 0,
        skippedLocked: idx === 1 ? 1 : 0,
        skippedNotFound: 0,
      })),
      quests: [],
      currentQuestId: 93030801,
      completedQuests: 5,
      skippedQuests: 8,
      totalQuests: 178,
      battleRuns: 15,
      message: "第 7/14 章 平安京 · 核对「朱雀门」的首通状态",
    };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") return emptyWorkflows({ chapterClear });
      return null;
    });

    renderWithTheme(<WorkflowDock />);
    const region = await screen.findByRole("region", { name: "推图进度" });
    expect(region).toHaveTextContent("多章 0 AP 首通 · 第 7/14 章 · 第2部 第5.5章 地狱界曼荼罗 平安京");
    expect(region).toHaveTextContent("首通 5 · 已领 5 · 非0AP 2 · 缺/锁 1 · 共 178 关");
  });

  it("displays Main Interlude full-auto chapter mode label and counters in the dock", async () => {
    const chapterClear = {
      id: "story-ch-1",
      mode: "storyChapter" as const,
      chapterId: 9135,
      chapterName: "非灵长生存圈 通古斯卡·圣域",
      projectId: "p1",
      stage: "scanning" as const,
      quests: [],
      currentQuestId: 94071003,
      completedQuests: 2,
      skippedQuests: 1,
      totalQuests: 19,
      battleRuns: 4,
      message: "正在寻路至「深邃的森林」核对「第3节 追求永恒者」",
    };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") return emptyWorkflows({ chapterClear });
      return null;
    });

    renderWithTheme(<WorkflowDock />);
    const region = await screen.findByRole("region", { name: "推图进度" });
    expect(region).toHaveTextContent("自动寻路核对");
    expect(region).toHaveTextContent("主线物语自动推进 · 非灵长生存圈 通古斯卡·圣域");
    expect(region).toHaveTextContent("已完成 2 节 · 跳过 1 节 · 共 19 节");
  });

  it("displays Alas scheduler live dock summary and routes open/stop actions", async () => {
    const onOpenScheduler = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") {
        return emptyWorkflows({
          scheduler: {
            phase: "sleeping",
            activeTaskTitle: null,
            nextWakeAt: 1_796_703_600,
            apCurrent: 32,
            apMax: 149,
            stormPods: 0,
            stormPodsMax: 9,
            message: "自然体 32 不足 40 AP，按 5 分钟/点休眠回体",
          },
        });
      }
      return null;
    });

    const user = userEvent.setup();
    renderWithTheme(<WorkflowDock onOpenScheduler={onOpenScheduler} />);
    const region = await screen.findByRole("region", { name: "自动调度器进度" });
    expect(region).toHaveTextContent("休眠回体中");
    expect(region).toHaveTextContent("AP 32/149 · 风暴罐 0/9");
    await user.click(screen.getByRole("button", { name: "打开调度台" }));
    expect(onOpenScheduler).toHaveBeenCalledOnce();
    await user.click(screen.getByRole("button", { name: "停止调度" }));
    expect(invoke).toHaveBeenCalledWith("stop_cn_scheduler");
  });

  it("shows safety guardrail badges and exports local redacted diagnostics from paused cards", async () => {
    const chapterClear = {
      id: "cc-diag",
      mode: "storyList" as const,
      chapterId: 9135,
      chapterName: "通古斯卡·圣域",
      projectId: "p1",
      stage: "paused" as const,
      quests: [],
      currentQuestId: 94071003,
      completedQuests: 1,
      skippedQuests: 0,
      totalQuests: 5,
      battleRuns: 2,
      message: "当前画面未检测到游戏菜单",
    };
    const maintenance = {
      id: "maint-diag",
      phase: "paused" as const,
      message: "未能核对风暴罐交换数量",
      completedRuns: 1,
      remainingRuns: 2,
      purchased: 0,
      manaPrismsSpent: 0,
      purchaseLimit: 9,
      manaPrismLimit: 90,
      rotations: 0,
      dreamfiresUsed: 0,
      dreamfireLimit: 0,
      needsVerification: false,
      canRetry: true,
    };
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_cn_active_workflows") {
        return emptyWorkflows({
          chapterClear,
          maintenance,
          scheduler: {
            phase: "circuitBroken",
            activeTaskTitle: "戴冠战",
            nextWakeAt: null,
            apCurrent: 80,
            apMax: 149,
            stormPods: 2,
            stormPodsMax: 9,
            message: "连续 3 次异常，已熔断暂停",
          },
        });
      }
      if (cmd === "export_workflow_diagnostic_bundle") {
        return "/tmp/mash-workflow-diag.zip";
      }
      return null;
    });

    const user = userEvent.setup();
    renderWithTheme(<WorkflowDock />);
    const chapterRegion = await screen.findByRole("region", { name: "推图进度" });
    expect(chapterRegion).toHaveTextContent("0 AP · 禁石 · 禁令咒");
    const maintenanceRegion = screen.getByRole("region", { name: "自动续刷进度" });
    expect(maintenanceRegion).toHaveTextContent("绿方块上限 90");

    const exportButtons = screen.getAllByRole("button", { name: "导出脱敏诊断包" });
    expect(exportButtons).toHaveLength(3);
    await user.click(exportButtons[0]);
    expect(invoke).toHaveBeenCalledWith("export_workflow_diagnostic_bundle", {
      workflowKind: "maintenance",
      reason: "未能核对风暴罐交换数量",
    });
    expect(await screen.findByText("已保存脱敏诊断包：/tmp/mash-workflow-diag.zip")).toBeVisible();
  });
});

it.each(["awaitingPreview", "awaitingApproval", "submitted", "finished"] as const)(
  "shows automatic dreamfire receipts at %s without starting another operation", async phase => {
    const bond = {
      id: "auto", phase, servant: "从者甲", servantId: 7, level: 10, completedRuns: 2, remainingRuns: 1,
      autoPolicy: { enabled: true, whitelistServantIds: [7], maxPerTask: 3, maxPerServant: 1, minLanternsReserve: 5, minQpReserve: 50000000 },
      autoSubmitted: phase === "submitted" || phase === "finished", priorUsedInTask: 1, priorUsedForServant: 0,
      quote: phase === "awaitingPreview" ? null : { servant: "从者甲", level: 10, previousCap: 10, nextCap: 11,
        lanterns: 1, ownedLanterns: 8, qp: 10000000, ownedQp: 60000000, portrait: [7] },
      route: null, message: phase === "finished" ? "已开始剩余场次" : "自动梦火暂停，请核对实机库存",
    };
    vi.mocked(invoke).mockResolvedValue(emptyWorkflows({ bond }));
    renderWithTheme(<WorkflowDock />);
    const region = await screen.findByRole("region", { name: "梦火与续刷进度" });
    expect(region).toHaveTextContent(bond.message);
    expect(region).toHaveTextContent("自动梦火 · 从者 #7");
    if (phase === "finished") expect(region).toHaveTextContent("任务累计 2/3 次");
    if (phase === "submitted") {
      expect(screen.getByRole("button", { name: "核对开放结果" })).toBeVisible();
      expect(screen.queryByRole("button", { name: /确认使用梦火/ })).toBeNull();
    }
    expect(invoke).toHaveBeenCalledExactlyOnceWith("get_cn_active_workflows");
  },
);

it("keeps all interrupted return actions available alongside an unrelated running battle", async () => {
  vi.mocked(invoke).mockResolvedValue(emptyWorkflows({
    bond: {
      id: "old-ticket", phase: "resuming", executing: false, servant: "从者甲", level: 10,
      completedRuns: 3, remainingRuns: 5, message: "梦火已开放", quote: null,
      route: { questId: 123, ap: 21, title: "原关卡", ember: false },
    },
    maintenance: {
      id: "other-task", phase: "running", message: "无关战斗", completedRuns: 0, remainingRuns: 2,
      purchased: 0, manaPrismsSpent: 0, purchaseLimit: 0, manaPrismLimit: 0, rotations: 0,
      dreamfiresUsed: 0, dreamfireLimit: 0, needsVerification: false, canRetry: false,
    },
  }));
  renderWithTheme(<WorkflowDock />);
  expect(await screen.findByText("无关战斗")).toBeVisible();
  for (const name of ["重新返回原关卡续刷", "已手动返回，继续", "关闭续刷提示（保留已开放记录）"]) {
    expect(screen.getByRole("button", { name })).toBeEnabled();
  }
  expect(screen.queryByRole("button", { name: /确认使用梦火/ })).toBeNull();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("get_cn_active_workflows");
});

it.each(["重新返回原关卡续刷", "已手动返回，继续", "关闭续刷提示（保留已开放记录）", "执行中"])(
  "interrupted dreamfire return %s only acts on the continuation", async action => {
    const bond = {
      id: "resume", phase: "resuming" as const, executing: action === "执行中", servant: "从者甲", level: 10,
      completedRuns: 3, remainingRuns: 5, autoSubmitted: true, priorUsedInTask: 1, servantId: 7,
      autoPolicy: { maxPerTask: 3 }, message: "已开放",
      route: { questId: 123, ap: 21, title: "原关卡", ember: false },
      quote: { servant: "从者甲", level: 10, previousCap: 10, nextCap: 11, lanterns: 1,
        ownedLanterns: 6, qp: 10000000, ownedQp: 60000000, portrait: [7] },
    };
    vi.mocked(invoke).mockResolvedValue(emptyWorkflows({ bond }));
    renderWithTheme(<WorkflowDock />);
    expect(await screen.findByRole("region", { name: "梦火与续刷进度" })).toHaveTextContent("任务累计 2/3 次");
    expect(screen.queryByRole("button", { name: /确认使用梦火/ })).toBeNull();
    if (bond.executing) {
      expect(screen.queryByRole("button", { name: /重新返回|已手动返回|关闭续刷/ })).toBeNull();
      return;
    }
    await userEvent.setup().click(screen.getByRole("button", { name: action }));
    expect(invoke).toHaveBeenCalledWith(action.startsWith("关闭") ? "cancel_cn_bond_workflow" : "resume_cn_bond_workflow",
      { id: bond.id, ...(action.startsWith("已手动") ? { manualReturned: true } : {}) });
    expect(vi.mocked(invoke).mock.calls.map(([cmd]) => cmd)).not.toContain("apply_cn_bond_workflow");
  },
);

it.each(["scanning", "paused", "waitingAp"] as const)("shows a natural AP push in the dock (%s)", async stage => {
  const user = userEvent.setup();
  const chapterClear = {
    allowAppleRecovery: stage === "scanning",
    id: "main-1", mode: "storyPush" as const, stage, chapterId: 108, chapterName: "终局特异点",
    projectId: "p1", quests: [], currentQuestId: 10802, completedQuests: 1, skippedQuests: 0,
    totalQuests: 4, battleRuns: 2, message: "核对主线任务",
    waitingAp: { neededAp: 17, observedAp: 5, wakeAt: new Date(2026, 11, 17, 19, 23).getTime() / 1000, reason: "自然体不足" },
  };
  vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_cn_active_workflows"
    ? emptyWorkflows({ chapterClear }) : { ...chapterClear, stage: "stopped" });
  renderWithTheme(<WorkflowDock />);
  const region = await screen.findByRole("region", { name: "推图进度" });
  expect(region).toHaveTextContent("主线推进 · 终局特异点");
  expect(region).toHaveTextContent("已完成 1 节 · 跳过 0 节 · 共 4 节");
  expect(region).toHaveTextContent(chapterClear.allowAppleRecovery ? "自然体 · 自动吃苹果" : "消耗自然体力");
  expect(region).toHaveTextContent(chapterClear.allowAppleRecovery ? "禁石 · 禁令咒 · 禁茶壶/风暴罐" : "禁苹果 · 禁石 · 禁令咒");
  expect(region).not.toHaveTextContent(/0 AP|storyPush|waitingAp|首通/);
  expect(region).toHaveTextContent({ scanning: "核对主线进度", paused: "已暂停", waitingAp: "等待回体" }[stage]);
  if (stage === "waitingAp") {
    expect(region).toHaveTextContent(/本节需要 17 AP · 当前实测 5 AP · 预计回体完成 .*19:23/);
    expect(screen.getByRole("button", { name: "重新核对并继续" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "停止" }));
    expect(invoke).toHaveBeenCalledWith("stop_cn_chapter_clear_workflow", { workflowId: "main-1" });
  } else {
    expect(region).not.toHaveTextContent(/预计回体完成/);
  }
});

it.each(["light", "dark"] as const)("binds the dock confirmation to the unread AP pause in %s mode", async appearance => {
  const user = userEvent.setup();
  const chapterClear: NonNullable<CnActiveWorkflows["chapterClear"]> = {
    id: "main-1", mode: "storyPush", stage: "paused", chapterId: 0, chapterName: "当前地图",
    projectId: "p1", quests: [], currentQuestId: null, completedQuests: 0, skippedQuests: 0,
    totalQuests: 0, battleRuns: 0, message: "未能读清关卡「格洛斯特」的当前 AP",
    apPolicy: { kind: "naturalAp", maxApPerPhase: 40, reserve: 0 }, canForceEnterUnreadAp: true,
    unreadApPause: { id: "pause-1", questId: 3000910, title: "格洛斯特（Ⅱ）", chapterHeader: "妖精圆桌领域", progress: 0, total: 3 },
  };
  vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_cn_active_workflows"
    ? emptyWorkflows({ chapterClear }) : { ...chapterClear, stage: "scanning" });
  renderWithTheme(<Theme appearance={appearance}><WorkflowDock /></Theme>);
  const button = await screen.findByRole("button", { name: "已核对，强制进入本关" });
  expect(button).toHaveAttribute("title", "仅放行当前这一关，仍保留道具消耗与禁石/令咒保护");
  await user.click(button);
  expect(invoke).toHaveBeenCalledWith("confirm_unread_ap_once", { workflowId: "main-1", pauseId: "pause-1" });
  await waitFor(() => expect(screen.queryByRole("button", { name: "已核对，强制进入本关" })).toBeNull());
});

describe("persistent workflow dock dismissal", () => {
  const scheduler = { phase: "paused" as const, message: "上次自动调度会话已中断", dockToken: "paused:42" };
  const chapterClear = {
    id: "same", stage: "completed" as const, chapterId: 1, chapterName: "奏章", projectId: "p", quests: [],
    currentQuestId: null, completedQuests: 1, skippedQuests: 0, totalQuests: 1, battleRuns: 1, message: "已完成",
  };

  it("sends the exact token for one card and applies the returned snapshot", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(emptyWorkflows({ scheduler })).mockResolvedValueOnce(emptyWorkflows());
    renderWithTheme(<WorkflowDock />);
    const dismiss = await screen.findByRole("button", { name: "收起" });
    expect(screen.queryByRole("button", { name: "全部收起" })).toBeNull();
    await userEvent.setup().click(dismiss);
    expect(invoke).toHaveBeenCalledWith("dismiss_cn_workflow_dock_items", {
      items: [{ kind: "scheduler", token: "paused:42" }],
    });
    expect(screen.queryByRole("region", { name: "后台任务进度" })).toBeNull();
  });

  it.each(["light", "dark"] as const)("dismisses only eligible cards in one batch in %s mode", async appearance => {
    const ember: NonNullable<CnActiveWorkflows["ember"]> = {
      id: "active", stage: "farming", message: "正在补刷",
      target: { servant: "测试", current: 80, cap: 90, remaining: 0, portrait: [], thumbnail: [], serial: "s" },
      goal: 90, questId: 1, expectedAp: 20, runs: 1, completedRuns: 0, budget: null, batch: null,
      serial: "s", bondTicket: null, spentCards: 0, spentQp: 0, batches: 0, batchesSinceFarm: 0, refillRuns: 0,
    };
    vi.mocked(invoke).mockResolvedValueOnce(emptyWorkflows({
      ember,
      bond: {
        id: "b", phase: "cancelled", servant: "测试", level: 10, completedRuns: 1,
        remainingRuns: 1, quote: null, message: "已取消梦火", route: null,
      },
      maintenance: {
        id: "m", phase: "cancelled", message: "已停止续刷", completedRuns: 1, remainingRuns: null, purchased: 0,
        manaPrismsSpent: 0, purchaseLimit: 0, manaPrismLimit: 0, rotations: 0, dreamfiresUsed: 0,
        dreamfireLimit: 0, needsVerification: false, canRetry: false,
      },
      chapterClear: { ...chapterClear, id: "c" },
      scheduler,
    })).mockResolvedValueOnce(emptyWorkflows({ ember }));
    renderWithTheme(<WorkflowDock />, { wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme> });
    await userEvent.setup().click(await screen.findByRole("button", { name: "全部收起" }));
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith("dismiss_cn_workflow_dock_items", {
      items: [
        { kind: "bond", token: "b" }, { kind: "maintenance", token: "m" },
        { kind: "chapterClear", token: "c:0" }, { kind: "scheduler", token: "paused:42" },
      ],
    });
    expect(screen.getByText("正在补刷")).toBeVisible();
    expect(screen.queryByRole("button", { name: /收起/ })).toBeNull();
  });

  it("keeps raw mock workflows and reopens a retried chapter despite stale clicks", async () => {
    const { createMockWorkflowDock } = await import("../../../devMock/workflows");
    const dock = createMockWorkflowDock();
    const live = emptyWorkflows({ chapterClear, scheduler: { phase: "paused", message: "中断", dockToken: "Paused:4" } });
    const items = [{ kind: "chapterClear", token: "same:0" }, { kind: "scheduler", token: "Paused:4" }] as const;
    expect(dock(live, items)).toMatchObject({ chapterClear: null, scheduler: null });
    expect(dock(live, [], true)).toEqual(live);
    expect(dock(live)).toMatchObject({ chapterClear: null, scheduler: null });
    const retry = { ...live, chapterClear: { ...chapterClear, dockRevision: 1 } };
    expect(dock(retry, items).chapterClear).toEqual(retry.chapterClear);
    const paused = { ...live, chapterClear: { ...chapterClear, stage: "paused" as const } };
    expect(dock(paused, items).chapterClear).toEqual(paused.chapterClear);
  });

  it("uses the new chapter execution token even if a retry finishes between polls", async () => {
    vi.mocked(invoke)
      .mockResolvedValueOnce(emptyWorkflows({ chapterClear }))
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce(emptyWorkflows({ chapterClear: { ...chapterClear, dockRevision: 1 } }))
      .mockResolvedValueOnce(emptyWorkflows());
    renderWithTheme(<WorkflowDock />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "收起" }));
    expect(invoke).toHaveBeenLastCalledWith("dismiss_cn_workflow_dock_items", {
      items: [{ kind: "chapterClear", token: "same:0" }],
    });
    const event = "cn-chapter-clear-workflow";
    const subscription = vi.mocked(listen).mock.calls.find(([name]) => name === event);
    await act(async () => subscription![1]({ event, id: 1, payload: null }));
    await user.click(screen.getByRole("button", { name: "收起" }));
    expect(invoke).toHaveBeenLastCalledWith("dismiss_cn_workflow_dock_items", {
      items: [{ kind: "chapterClear", token: "same:1" }],
    });
    expect(screen.queryByText("已完成")).toBeNull();
  });

  it("applies a newer dock event even when an older dismissal reply arrives last", async () => {
    let finish!: (value: CnActiveWorkflows) => void;
    const reply = new Promise<CnActiveWorkflows>(resolve => { finish = resolve; });
    vi.mocked(invoke)
      .mockResolvedValueOnce(emptyWorkflows({ scheduler }))
      .mockReturnValueOnce(reply)
      .mockResolvedValueOnce(emptyWorkflows({ scheduler: { ...scheduler, dockToken: "paused:44" } }))
      .mockResolvedValueOnce(emptyWorkflows());
    renderWithTheme(<WorkflowDock />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "收起" }));
    const event = "cn-workflow-dock-updated";
    const subscription = vi.mocked(listen).mock.calls.find(([name]) => name === event);
    expect(subscription).toBeDefined();
    await act(async () => subscription![1]({ event, id: 1, payload: null }));
    await act(async () => finish(emptyWorkflows()));
    await user.click(screen.getByRole("button", { name: "收起" }));
    expect(invoke).toHaveBeenLastCalledWith("dismiss_cn_workflow_dock_items", {
      items: [{ kind: "scheduler", token: "paused:44" }],
    });
  });

  it("does not count a hidden scheduler or a maintenance receipt awaiting verification", async () => {
    vi.mocked(invoke).mockResolvedValue(emptyWorkflows({
      scheduler,
      bond: {
        id: "b", phase: "cancelled", servant: "测试", level: 10, completedRuns: 1,
        remainingRuns: 1, quote: null, message: "已取消梦火", route: null,
      },
      maintenance: {
        id: "m", phase: "cancelled", message: "待核对", completedRuns: 1, remainingRuns: null, purchased: 0,
        manaPrismsSpent: 0, purchaseLimit: 0, manaPrismLimit: 0, rotations: 0, dreamfiresUsed: 0,
        dreamfireLimit: 0, needsVerification: true, canRetry: false,
      },
    }));
    renderWithTheme(<WorkflowDock hideSchedulerCard />);
    expect(await screen.findByText("待核对")).toBeVisible();
    expect(screen.getAllByRole("button", { name: "收起" })).toHaveLength(1);
    expect(screen.queryByRole("button", { name: "全部收起" })).toBeNull();
  });

  it("keeps the card and reports a failed write, then accepts a legacy null response", async () => {
    vi.mocked(invoke)
      .mockResolvedValueOnce(emptyWorkflows({ scheduler: { phase: "paused", message: "已中断" } }))
      .mockRejectedValueOnce(new Error("无法保存收起记录"))
      .mockResolvedValueOnce(null);
    renderWithTheme(<WorkflowDock />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "收起" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("无法保存收起记录");
    expect(invoke).toHaveBeenLastCalledWith("dismiss_cn_workflow_dock_items", {
      items: [{ kind: "scheduler", token: "paused:已中断" }],
    });
    await user.click(screen.getByRole("button", { name: "收起" }));
    expect(screen.queryByText("已中断")).toBeNull();
  });
});
