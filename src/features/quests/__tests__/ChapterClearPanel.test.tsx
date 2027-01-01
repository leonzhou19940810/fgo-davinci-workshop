import { useState } from "react";
import { Theme } from "@radix-ui/themes";
import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke, listen } from "../../../tauri";
import type { BattleApRecoveryItem } from "../../../types/project";
import type {
  ChapterClearPlan,
  ChapterClearWorkflow,
  FreeChapterCatalog,
  MainInterludeCatalog,
  MainInterludePlan,
  MainStoryCatalog,
  MainStoryPlan,
  MainStoryPushOptions,
} from "../../../types/chapterClear";
import { ChapterClearPanel } from "../ChapterClearPanel";
import { QuestGuide } from "../QuestGuide";

vi.mock("../../../tauri", () => ({ invoke: vi.fn(), listen: vi.fn(), convertFileSrc: (path: string) => path }));
const catalog: FreeChapterCatalog = { chapters: [
  { id: 1, name: "第一特异点", questCount: 1 },
  { id: 404, name: "奏章Ⅲ 新灵长后继战 原型肇始", questCount: 3 },
], updated: 1, dataPack: { origin: "bundled", dataVersion: "2026.12.08", builtAt: 1, updatedAt: 1, questCount: 15353, mapCount: 299, staleDays: 0 } };
const plan: ChapterClearPlan = { chapterId: 404, chapterName: catalog.chapters[1].name, quests: [
  { questId: 401, name: "月球之巅", spot: "哈利法塔", phaseCount: 3, rewardCount: 1 },
  { questId: 402, name: "幻想巡游", spot: "？？？", phaseCount: 3, rewardCount: 1 },
  { questId: 403, name: "太空通道", spot: "航路", phaseCount: 3, rewardCount: 1 },
] };
const initial: ChapterClearWorkflow = { id: "clear-1", chapterId: 404, chapterName: plan.chapterName, projectId: "team-1",
  stage: "scanning", quests: plan.quests.map(quest => ({ questId: quest.questId, title: quest.name, spot: quest.spot,
    status: "pending", completedRuns: 0, observedRemaining: null, message: "" })), currentQuestId: 401,
  completedQuests: 0, skippedQuests: 0, totalQuests: 3, battleRuns: 0, message: "正在核对关卡" };
const mainInterludes: MainInterludeCatalog = {
  chapters: [
    {
      id: 8354,
      name: "圣诞节2018（冥界的圣诞快乐）",
      questCount: 8,
      quartzTotal: 7,
      autoRouteMode: "gateList",
      gimmickNote: "迦勒底之门单列表剧情关，支持全自动队列或当前列表推进",
    },
    {
      id: 9136,
      name: "德川回天迷宫 大奥",
      questCount: 34,
      quartzTotal: 34,
      autoRouteMode: "listOnly",
      gimmickNote: "迷宫格需手动选路，仅列圣晶石节点；打开房间列表后可自动推剧情",
    },
  ],
  updated: 1,
  dataPack: { origin: "bundled", dataVersion: "2026.12.08", builtAt: 1, updatedAt: 1, questCount: 15353, mapCount: 299, staleDays: 20 },
};
const christmasPlan: MainInterludePlan = {
  chapterId: 8354,
  chapterName: "圣诞节2018（冥界的圣诞快乐）",
  autoRouteMode: "gateList",
  gimmickNote: mainInterludes.chapters[0].gimmickNote,
  quartzTotal: 7,
  quests: [
    { questId: 94046901, name: "第1节 雪降冥界", spot: "再复刻圣诞节2018_迦勒底之门显示用", phaseCount: 1, rewardCount: 1, recommendLv: 1, noBattle: true, noContinue: false },
    { questId: 94046908, name: "第8节 花映深渊", spot: "再复刻圣诞节2018_迦勒底之门显示用", phaseCount: 3, rewardCount: null, recommendLv: 90, noBattle: false, noContinue: true },
  ],
};
const ookuPlan: MainInterludePlan = {
  chapterId: 9136,
  chapterName: "德川回天迷宫 大奥",
  autoRouteMode: "listOnly",
  gimmickNote: mainInterludes.chapters[1].gimmickNote,
  quartzTotal: 34,
  quests: [
    { questId: 94071902, name: "第一幕 「德川的邀请」", spot: "御锭口", phaseCount: 3, rewardCount: 1, recommendLv: 80, noBattle: false, noContinue: false },
  ],
};
const mainStory: MainStoryCatalog = {
  updated: 1, dataPack: null,
  chapters: [
    { era: "part1", id: 108, name: "终局特异点", questCount: 3, totalAp: 42, specialCount: 2, routeMode: "singleMap", gimmickNote: "请核对魔神柱专队" },
    { era: "part15", id: 201, name: "新宿", questCount: 1, totalAp: 18, specialCount: 0, routeMode: "listOnly", gimmickNote: "打开剧情列表" },
    { era: "part2", id: 311, name: "LB7 黄金树海纪行", questCount: 132, totalAp: 850, specialCount: 30, routeMode: "manualOnly", gimmickNote: "涉及特殊远征与昼夜机制" },
    { era: "ordealCall", id: 404, name: "奏章Ⅲ", questCount: 3, totalAp: 35, specialCount: 1, routeMode: "singleMap", gimmickNote: "" },
  ],
};
const storyPlan: MainStoryPlan = {
  chapterId: 108, chapterName: "终局特异点", era: "part1", routeMode: "singleMap", gimmickNote: "请核对魔神柱专队",
  quests: ["第1节 序幕", "第2节 交锋", "第3节 终幕"].map((name, i) => ({
    ...plan.quests[i], name, questId: 10801 + i, ap: 14, specialQuest: i > 0, manualOnly: false,
  })),
};
const openFreeQuests = () => userEvent.click(screen.getByRole("radio", { name: "自由关首通" }));
let state: ChapterClearWorkflow | null;
let listeners: Map<string, () => void>;
let unsubscribed: string[];
beforeEach(() => {
  vi.resetAllMocks(); state = null; listeners = new Map(); unsubscribed = [];
  vi.mocked(listen).mockImplementation(async (name, callback) => {
    listeners.set(name, () => callback({ event: name, id: 1, payload: { id: "not-trusted" } }));
    return () => { unsubscribed.push(name); listeners.delete(name); };
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "list_cn_free_chapters") return structuredClone(catalog);
    if (command === "get_cn_scheduler_snapshot") return {
      tasks: [{ kind: "storyPush", config: { storyUniversalAuto: false, pauseOnSpecialQuests: true } }],
    };
    if (command === "list_cn_main_story_chapters") return structuredClone(mainStory);
    if (command === "get_cn_main_story_plan") return structuredClone(storyPlan);
    if (command === "list_cn_main_interludes") return structuredClone(mainInterludes);
    if (command === "get_cn_main_interlude_plan") return args?.chapterId === 9136
      ? structuredClone(ookuPlan)
      : structuredClone(christmasPlan);
    if (command === "get_cn_chapter_clear_plan") return args?.chapterId === 1
      ? { chapterId: 1, chapterName: "第一特异点", quests: [{ ...plan.quests[0], questId: 1, name: "郊外" }] }
      : structuredClone(plan);
    if (command === "get_cn_chapter_clear_workflow") return structuredClone(state);
    if (command === "continue_cn_chapter_clear_without_rotation" || command === "skip_current_cn_chapter_clear_quest" || command === "retreat_and_retry_cn_chapter_clear_quest") {
      state = { ...state!, stage: "scanning", message: "正在继续" };
      return structuredClone(state);
    }
    if (command === "retry_skipped_cn_chapter_clear_workflow") {
      state = { ...state!, stage: "scanning", message: "仅核对锁定关卡" };
      return structuredClone(state);
    }
    if (command === "resume_cn_chapter_clear_workflow" || command === "confirm_unread_ap_once") { state = { ...state!, stage: "scanning", message: "重新核对中" }; return structuredClone(state); }
    if (command === "stop_cn_chapter_clear_workflow") { state = { ...state!, stage: "stopped", message: "已停止，保留已核对进度" }; return structuredClone(state); }
    if (command === "search_cn_quests") return { total: 0, quests: [], items: {}, updated: 1 };
    return null;
  });
});
function starter() {
  return {
    teamName: "预配置队伍",
    start: vi.fn(async (chapterId: number) => {
      state = { ...structuredClone(initial), chapterId };
      return structuredClone(state);
    }),
    startStoryPush: vi.fn(async (options: MainStoryPushOptions) => {
      state = { ...initial, mode: "storyPush", allowAppleRecovery: options.allowAppleRecovery, chapterId: options.chapterId, chapterName: "终局特异点", message: "正在核对主线" };
      return structuredClone(state);
    }),
    startStoryList: vi.fn(async (options?: { chapterId?: number; chapterName?: string }) => {
      state = {
        id: "story-1",
        mode: "storyList",
        chapterId: options?.chapterId ?? 0,
        chapterName: options?.chapterName ?? "当前主线物语剧情列表",
        projectId: "team-1",
        stage: "scanning",
        quests: [],
        currentQuestId: null,
        completedQuests: 0,
        skippedQuests: 0,
        totalQuests: 0,
        battleRuns: 0,
        message: "正在扫描当前画面的 0 AP 剧情关卡",
      };
      return structuredClone(state);
    }),
    startStoryChapter: vi.fn(async (options: { chapterId: number; startFromQuestId?: number | null }) => {
      state = {
        id: "story-ch-1",
        mode: "storyChapter",
        chapterId: options.chapterId,
        chapterName: "圣诞节2018（冥界的圣诞快乐）",
        projectId: "team-1",
        stage: "scanning",
        quests: christmasPlan.quests.map((q, i) => ({
          questId: q.questId,
          title: q.name,
          spot: q.spot,
          status: options.startFromQuestId && i === 0 ? "skipped" : "pending",
          completedRuns: 0,
          observedRemaining: q.phaseCount,
          message: options.startFromQuestId && i === 0 ? "已按所选起始节次跳过" : "待自动寻路核对",
        })),
        currentQuestId: options.startFromQuestId ?? christmasPlan.quests[0].questId,
        completedQuests: 0,
        skippedQuests: options.startFromQuestId ? 1 : 0,
        totalQuests: 2,
        battleRuns: 0,
        message: "正在自动寻路并核对主线物语进度",
      };
      return structuredClone(state);
    }),
  };
}

it("spends AP by default and follows the team's apples until the player opts out", async () => {
  const user = userEvent.setup();
  const start = { ...starter(), apRecoveryItems: ["rainbow", "gold", "copper"] as BattleApRecoveryItem[] };
  renderWithTheme(<ChapterClearPanel start={start} />);
  await openFreeQuests();
  await screen.findByText("月球之巅");
  const spend = screen.getByRole("checkbox", { name: "照常消耗体力" });
  const apples = screen.getByRole("checkbox", { name: "体力不足时自动吃苹果" });
  expect(spend).toBeChecked();
  expect(apples).toBeChecked();
  expect(screen.getByText(/的设置使用：黄金果实、赤铜果实，.*不会用圣晶石/)).toBeVisible();
  expect(screen.getByText("消耗体力 · 自动吃苹果")).toBeVisible();
  expect(screen.getByText("禁石 · 禁令咒 · 禁茶壶/风暴罐")).toBeVisible();

  await user.click(apples);
  expect(screen.getByText("消耗体力 · 不吃苹果")).toBeVisible();
  await user.click(apples);
  await user.click(screen.getByRole("button", { name: "用「预配置队伍」开始首通清理" }));
  expect(start.start).toHaveBeenCalledExactlyOnceWith(404, { allowNaturalAp: true, allowAppleRecovery: true, useTeapot: false });
});

it("cannot promise apples that the team has not configured, and never eats them in 0 AP mode", async () => {
  const user = userEvent.setup();
  const plain = { ...starter(), apRecoveryItems: ["rainbow"] as BattleApRecoveryItem[] };
  const { unmount } = renderWithTheme(<ChapterClearPanel start={plain} />);
  await openFreeQuests();
  await screen.findByText("月球之巅");
  const apples = screen.getByRole("checkbox", { name: "体力不足时自动吃苹果" });
  expect(apples).toBeDisabled();
  expect(apples).not.toBeChecked();
  expect(screen.getByText(/当前队伍没有设置苹果/)).toBeVisible();
  unmount();

  const start = { ...starter(), apRecoveryItems: ["gold"] as BattleApRecoveryItem[] };
  renderWithTheme(<ChapterClearPanel start={start} />);
  await openFreeQuests();
  await screen.findByText("月球之巅");
  await user.click(screen.getByRole("checkbox", { name: "照常消耗体力" }));
  expect(screen.queryByRole("checkbox", { name: "体力不足时自动吃苹果" })).toBeNull();
  expect(screen.getByText("只打 0 AP")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "用「预配置队伍」开始 0 AP 首通清理" }));
  expect(start.start).toHaveBeenCalledExactlyOnceWith(404, { allowNaturalAp: false, allowAppleRecovery: false, useTeapot: false });
});

it("prioritizes Ordeal Call III and starts only after an explicit click with the configured team", async () => {
  const user = userEvent.setup(), start = starter();
  renderWithTheme(<ChapterClearPanel start={start} />);
  await openFreeQuests();
  expect(await screen.findByText("月球之巅")).toBeVisible();
  expect(screen.getByRole("combobox", { name: "首通章节" })).toHaveTextContent("奏章Ⅲ");
  expect(screen.getAllByText("待核对")).toHaveLength(3);
  expect(screen.queryByText("首通完成")).not.toBeInTheDocument();
  expect(start.start).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "用「预配置队伍」开始首通清理" }));
  expect(start.start).toHaveBeenCalledExactlyOnceWith(404, { allowNaturalAp: true, allowAppleRecovery: false, useTeapot: false });
  expect(await screen.findByText("正在核对关卡")).toBeVisible();
  expect(screen.getByRole("button", { name: "停止清理" })).toBeEnabled();
  expect(screen.getByRole("combobox", { name: "首通章节" })).toBeDisabled();
});

it("allows chapter selection and never presents catalog phases as player progress", async () => {
  const user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel />);
  await openFreeQuests();
  await screen.findByText("月球之巅");
  expect(screen.getByText("先在编队配置队伍与战斗指令，再开始首通清理。")).toBeVisible();
  expect(screen.queryByText(/剩余 3 个进行度/)).not.toBeInTheDocument();
  await user.click(screen.getByRole("combobox", { name: "首通章节" }));
  await user.click(screen.getByRole("option", { name: "第一特异点 · 1 关" }));
  expect(await screen.findByText("郊外")).toBeVisible();
  expect(screen.queryByText("幻想巡游")).not.toBeInTheDocument();
  expect(invoke).toHaveBeenCalledWith("get_cn_chapter_clear_plan", { chapterId: 1 });
});

it("shows clear, already claimed and unknown results separately and resumes the same stored workflow", async () => {
  state = { ...structuredClone(initial), stage: "paused", completedQuests: 1, skippedQuests: 1, battleRuns: 2,
    message: "当前关卡首通状态尚未识别，请重新核对", quests: [
      { ...initial.quests[0], status: "completed", completedRuns: 2, observedRemaining: 0 },
      { ...initial.quests[1], status: "skipped" },
      { ...initial.quests[2], status: "paused", message: "首通状态未识别" },
    ] };
  const user = userEvent.setup();renderWithTheme(<ChapterClearPanel />);
  expect(await screen.findByText("首通状态未识别")).toBeVisible();
  expect(screen.getByText("首通完成")).toBeVisible();
  expect(screen.getByText("已领取，跳过")).toBeVisible();
  expect(screen.getByText("待核对")).toBeVisible();
  expect(screen.queryByText(/获得.*圣晶石/)).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "重新核对并继续" }));
  expect(invoke).toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", { workflowId: "clear-1" });
  expect(await screen.findByText("重新核对中")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "停止清理" }));
  expect(invoke).toHaveBeenCalledWith("stop_cn_chapter_clear_workflow", { workflowId: "clear-1" });
  expect(await screen.findByText("已停止，保留已核对进度")).toBeVisible();
});

it.each([
  ["跳过本关并继续", "skip_current_cn_chapter_clear_quest", false],
  ["撤退并重开本关（0 AP）", "retreat_and_retry_cn_chapter_clear_quest", true],
] as const)("only sends the current workflow for %s", async (label, command, safe) => {
  state = { ...structuredClone(initial), stage: "paused", pausedInBattle: true, canSafeRetreatZeroAp: safe };
  renderWithTheme(<ChapterClearPanel />);
  const button = await screen.findByRole("button", { name: label });
  if (!safe) expect(screen.queryByRole("button", { name: /撤退并重开/ })).not.toBeInTheDocument();
  expect(invoke).not.toHaveBeenCalledWith(command, expect.anything());
  await userEvent.setup().click(button);
  expect(invoke).toHaveBeenCalledWith(command, { workflowId: "clear-1" });
  await waitFor(() => expect(screen.queryByRole("button", { name: label })).not.toBeInTheDocument());
});

it("hides free quest actions during a special quest confirmation", async () => {
  state = { ...structuredClone(initial), stage: "paused", awaitingManualConfirmation: true };
  renderWithTheme(<ChapterClearPanel />);
  await screen.findByRole("button", { name: "重新核对并继续" });
  expect(screen.queryByRole("button", { name: /跳过本关|撤退并重开/ })).not.toBeInTheDocument();
});

it("refreshes authoritative state on events instead of trusting their payload", async () => {
  const view = renderWithTheme(<ChapterClearPanel />);
  await openFreeQuests();
  await screen.findByText("月球之巅");
  state = { ...structuredClone(initial), stage: "interrupted", message: "连接中断，继续前重新核对" };
  await act(async () => listeners.get("cn-chapter-clear-workflow")?.());
  expect(await screen.findByText("连接中断，继续前重新核对")).toBeVisible();
  expect(screen.getByRole("button", { name: "重新核对并继续" })).toBeVisible();
  state = null;
  await act(async () => listeners.get("profile-changed")?.());
  await waitFor(() => expect(screen.queryByText("连接中断，继续前重新核对")).not.toBeInTheDocument());
  expect(screen.queryByRole("button", { name: "重新核对并继续" })).not.toBeInTheDocument();
  view.unmount();
  await waitFor(() => expect(unsubscribed.sort()).toEqual(["cn-chapter-clear-workflow", "profile-changed"]));
});

it("keeps failed reads retryable without suggesting the chapter is finished", async () => {
  const original = vi.mocked(invoke).getMockImplementation()!;
  let failed = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "list_cn_free_chapters" && failed) throw new Error("网络未连接");
    return original(command, args);
  });
  const user = userEvent.setup();renderWithTheme(<ChapterClearPanel start={starter()} />);
  await openFreeQuests();
  expect(await screen.findByRole("alert")).toHaveTextContent("章节读取失败：网络未连接");
  expect(screen.queryByText("清理完成")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: /开始首通清理/ })).toBeDisabled();
  failed = false;
  await user.click(screen.getByRole("button", { name: "刷新清单与进度" }));
  expect(await screen.findByText("月球之巅")).toBeVisible();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

it.each([true, false])("preserves the current team’s story draft when cancelling another team’s workflow (has draft: %s)", async (hasDraft) => {
  const foreignWorkflow: ChapterClearWorkflow = {
    ...structuredClone(initial),
    mode: "storyPush",
    chapterId: 108,
    chapterName: "终局特异点",
    projectId: "team-1",
    stage: "paused",
    message: "另一编队暂停",
  };
  state = foreignWorkflow;
  const original = vi.mocked(invoke).getMockImplementation()!;
  let finishCancel!: () => void;
  let pendingCancel = false;
  let staleRead = false;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "get_cn_chapter_clear_workflow") {
      if (staleRead) {
        staleRead = false;
        return structuredClone(foreignWorkflow);
      }
      return pendingCancel ? structuredClone(foreignWorkflow) : structuredClone(state);
    }
    if (command === "cancel_cn_chapter_clear_workflow") {
      pendingCancel = true;
      return new Promise<void>(resolve => {
        finishCancel = () => {
          pendingCancel = false;
          state = null;
          staleRead = true;
          resolve();
        };
      });
    }
    return original(command, args);
  });

  function CurrentTeamPanel() {
    const [draft, setDraft] = useState<MainStoryPushOptions | undefined>(hasDraft ? {
      chapterId: 201,
      startFromQuestId: 20101,
      questTeamOverrides: { 20102: "team-2" },
      storyUniversalAuto: false,
      pauseOnSpecialQuests: false,
    } : undefined);
    return <>
      <output data-testid="story-draft">{draft?.chapterId ?? "empty"}</output>
      <ChapterClearPanel start={starter()} storyPushDraft={draft} onStoryPushDraftChange={setDraft} />
    </>;
  }

  const user = userEvent.setup();
  renderWithTheme(<CurrentTeamPanel />);
  expect(await screen.findByText("另一编队暂停")).toBeVisible();
  expect(screen.getByTestId("story-draft")).toHaveTextContent(hasDraft ? "201" : "empty");
  await user.click(screen.getByRole("button", { name: "取消并清除任务" }));
  await waitFor(() => expect(finishCancel).toBeTypeOf("function"));
  await act(async () => finishCancel());
  expect(screen.getByTestId("story-draft")).toHaveTextContent(hasDraft ? "201" : "empty");
});

it("keeps the same paused workflow after a failed resume and permits retry", async () => {
  state = { ...structuredClone(initial), stage: "paused", message: "费用已变化" };
  const original = vi.mocked(invoke).getMockImplementation()!;
  let failed = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "resume_cn_chapter_clear_workflow" && failed) throw new Error("设备未连接");
    return original(command, args);
  });
  const user = userEvent.setup();renderWithTheme(<ChapterClearPanel />);
  await user.click(await screen.findByRole("button", { name: "重新核对并继续" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("设备未连接");
  expect(screen.getByText("费用已变化")).toBeVisible();
  failed = false;
  await user.click(screen.getByRole("button", { name: "重新核对并继续" }));
  expect(await screen.findByText("重新核对中")).toBeVisible();
});

it("ignores an old profile read that resolves after the new profile", async () => {
  const original = vi.mocked(invoke).getMockImplementation()!;
  let finishOld!: (value: ChapterClearWorkflow) => void;
  let reads = 0;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "get_cn_chapter_clear_workflow" && reads++ === 0) return new Promise<ChapterClearWorkflow>(resolve => { finishOld = resolve; });
    return original(command, args);
  });
  renderWithTheme(<ChapterClearPanel />);
  await openFreeQuests();
  await screen.findByText("月球之巅");
  await act(async () => listeners.get("profile-changed")?.());
  await act(async () => finishOld({ ...initial, stage: "battling", message: "旧配置战斗" }));
  expect(screen.queryByText("旧配置战斗")).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "停止清理" })).not.toBeInTheDocument();
});

it("opens the chapter flow from the quest guide and retains the query when returning", async () => {
  const user = userEvent.setup();renderWithTheme(<QuestGuide onBack={vi.fn()} chapterClear={starter()} />);
  await user.type(screen.getByRole("textbox", { name: "搜索关卡" }), "奏章");
  await user.click(screen.getByRole("tab", { name: "推图" }));
  const panel = await screen.findByRole("region", { name: "推图" });
  await openFreeQuests();
  expect(await within(panel).findByText("幻想巡游")).toBeVisible();
  expect(screen.queryByRole("button", { name: "下一页" })).not.toBeInTheDocument();
  await user.click(screen.getByRole("tab", { name: "关卡查询" }));
  expect(screen.getByRole("textbox", { name: "搜索关卡" })).toHaveValue("奏章");
});

it("lets players jump to team formation editing from chapter clear with or without an active team", async () => {
  const user = userEvent.setup();
  const onEditTeam = vi.fn();
  const { rerender } = renderWithTheme(<ChapterClearPanel start={starter()} onEditTeam={onEditTeam} />);
  await openFreeQuests();
  await screen.findByText("月球之巅");
  await user.click(screen.getByRole("button", { name: "编辑编队" }));
  expect(onEditTeam).toHaveBeenCalledTimes(1);

  rerender(<ChapterClearPanel onEditTeam={onEditTeam} />);
  await user.click(screen.getByRole("button", { name: "前往编队" }));
  expect(onEditTeam).toHaveBeenCalledTimes(2);
});

it("switches to Main Interlude 0 AP story mode, previews whitelisted chapters, supports mid-chapter auto-routing, and keeps list-only chapters safe", async () => {
  const user = userEvent.setup();
  const start = starter();
  renderWithTheme(<ChapterClearPanel start={start} />);
  await openFreeQuests();
  expect(await screen.findByText("月球之巅")).toBeVisible();
  expect(screen.getByText("离线包 2026.12.08")).toBeVisible();

  await user.click(screen.getByRole("radio", { name: "主线物语" }));
  expect(await screen.findByText("圣诞节2018（冥界的圣诞快乐）")).toBeVisible();
  expect(screen.getByText("德川回天迷宫 大奥")).toBeVisible();
  // Stale data pack (>14d) shows non-blocking badge without disabling start buttons.
  expect(screen.getByText(/已过 20 天，建议刷新/)).toBeVisible();
  expect(screen.getByText("支持全自动寻路")).toBeVisible();
  expect(screen.getByText("仅推当前列表")).toBeVisible();

  // List-only chapter (9136 Ooku) must NOT expose full-auto routing button.
  await user.click(screen.getAllByRole("button", { name: "查看清单" })[1]);
  expect(await screen.findByText("第一幕 「德川的邀请」")).toBeVisible();
  expect(screen.queryByRole("button", { name: /全自动章节推进/ })).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "用「预配置队伍」开始当前列表剧情推进" })).toBeEnabled();

  // Auto-routable chapter (8354 Christmas) shows metadata tags + mid-chapter start selector + both buttons.
  await user.click(screen.getByRole("combobox", { name: "主线物语参考章节" }));
  await user.click(screen.getByRole("option", { name: /圣诞节2018/ }));
  expect(await screen.findByText("第1节 雪降冥界")).toBeVisible();
  expect(screen.getByText("纯剧情")).toBeVisible();
  expect(screen.getByText("推荐 Lv.90")).toBeVisible();
  expect(screen.getByText("不可续关")).toBeVisible();
  expect(screen.getByRole("button", { name: "仅推当前打开列表" })).toBeEnabled();

  await user.click(screen.getByRole("button", { name: "从此节开始" }));
  await user.click(screen.getByRole("button", { name: "用「预配置队伍」全自动章节推进（自动寻路）" }));
  expect(start.startStoryChapter).toHaveBeenCalledExactlyOnceWith({
    chapterId: 8354,
    startFromQuestId: 94046908,
    allowNaturalAp: true,
    allowAppleRecovery: false,
  });
  expect(await screen.findByText("正在自动寻路并核对主线物语进度")).toBeVisible();
  expect(screen.getByText("已完成 0 节 · 已跳过 1 节 · 共 2 节")).toBeVisible();
  expect(screen.getByRole("button", { name: "停止清理" })).toBeEnabled();
});

it.each(["light", "dark"] as const)("queues only auto-routable interludes in catalog order in %s mode", async appearance => {
  const original = vi.mocked(invoke).getMockImplementation()!;
  const chapters: MainInterludeCatalog["chapters"] = [
    ...mainInterludes.chapters,
    { ...mainInterludes.chapters[0], id: 9189, name: "迪拜", autoRouteMode: "singleMap" },
    { ...mainInterludes.chapters[0], id: 9135, name: "通古斯卡", autoRouteMode: "singleMap" },
  ];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "list_cn_main_interludes") return { ...mainInterludes, chapters };
    if (command === "get_cn_main_interlude_plan" && args?.chapterId !== 8354) {
      const chapter = chapters.find(ch => ch.id === args?.chapterId)!;
      return { ...christmasPlan, chapterId: chapter.id, chapterName: chapter.name, quests: [] };
    }
    return original(command, args);
  });
  const user = userEvent.setup();
  const start = { ...starter(), apRecoveryItems: ["gold"] as BattleApRecoveryItem[] };
  renderWithTheme(<ChapterClearPanel start={start} />, {
    wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
  });
  await user.click(screen.getByRole("radio", { name: "主线物语" }));
  await user.click(await screen.findByRole("button", { name: "多章勾选" }));
  const chapter = (name: RegExp) => screen.getByRole("checkbox", { name });
  expect(screen.queryByRole("checkbox", { name: /大奥/ })).toBeNull();
  await user.click(screen.getByRole("button", { name: "全部勾选" }));
  for (const name of [/圣诞节2018/, /迪拜/, /通古斯卡/]) expect(chapter(name)).toBeChecked();
  await user.click(screen.getByRole("button", { name: "取消全部" }));
  expect(screen.queryByRole("button", { name: /连推/ })).toBeNull();
  expect(screen.getByRole("button", { name: /全自动章节推进/ })).toBeEnabled();
  for (const name of [/通古斯卡/, /迪拜/, /圣诞节2018/]) {
    expect(chapter(name)).not.toBeChecked();
    await user.click(chapter(name));
  }
  await user.click(await screen.findByRole("button", { name: "从此节开始" }));
  await user.click(chapter(/特殊关先暂停选队/));
  await user.click(screen.getByRole("button", { name: "收起多章勾选" }));
  await user.click(screen.getByRole("button", { name: /连推 3 章/ }));
  expect(start.startStoryChapter).toHaveBeenCalledExactlyOnceWith({
    chapterId: 8354, queuedChapterIds: [9189, 9135], startFromQuestId: 94046908,
    pauseOnSpecialQuests: true, allowNaturalAp: true, allowAppleRecovery: true,
  });
  expect(start.startStoryList).not.toHaveBeenCalled();
});

it("shows the saved interlude position after restart and through the last chapter", async () => {
  state = {
    ...initial, mode: "storyChapter", stage: "interrupted", chapterId: 9135, chapterName: "通古斯卡",
    storyChapterCount: 3, queuedChapterIds: [9189], battleRuns: 9,
  };
  const user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  expect(await screen.findByText("第 2/3 章 · 通古斯卡")).toBeVisible();
  expect(screen.getByText("累计完成 9 场战斗")).toBeVisible();
  expect(screen.queryByRole("button", { name: "多章勾选" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "重新核对并继续" }));
  expect(invoke).toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", { workflowId: initial.id });
  state = { ...state, chapterId: 9189, chapterName: "迪拜", queuedChapterIds: [], stage: "battling", battleRuns: 12 };
  await act(async () => listeners.get("cn-chapter-clear-workflow")?.());
  expect(await screen.findByText("第 3/3 章 · 迪拜")).toBeVisible();
  expect(screen.getByText("累计完成 12 场战斗")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "停止清理" }));
  expect(invoke).toHaveBeenCalledWith("stop_cn_chapter_clear_workflow", { workflowId: initial.id });
});

it("labels special story quests, lets players assign per-quest teams or pause before special quests, and supports switching teams on resume", async () => {
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "list_projects") {
      return [
        { id: "team-1", name: "所长通刷队", advancedMode: false },
        { id: "boss-1", name: "高难单体队", advancedMode: false },
        { id: "grand-1", name: "术冠", advancedMode: true },
      ];
    }
    return original(command, args);
  });

  const user = userEvent.setup();
  const start = starter();
  renderWithTheme(<ChapterClearPanel start={start} />);
  await openFreeQuests();
  await screen.findByText("月球之巅");
  // Both free-quest (`chapter_clear`) and story (`story_clear`) modes forbid Command Spells.
  expect(screen.getByText("禁石 · 禁令咒 · 禁茶壶/风暴罐")).toBeVisible();

  await user.click(screen.getByRole("radio", { name: "主线物语" }));
  await screen.findByText("圣诞节2018（冥界的圣诞快乐）");

  // Toggle pause-on-special-quests in StoryList mode and verify payload.
  await user.click(screen.getByRole("checkbox", { name: /当前列表遇特殊\/高难关先暂停选队/ }));
  await user.click(screen.getByRole("button", { name: "用「预配置队伍」开始当前列表剧情推进" }));
  expect(start.startStoryList).toHaveBeenCalledWith({
    chapterId: 0,
    chapterName: "当前主线物语剧情列表",
    pauseOnSpecialQuests: true,
    allowNaturalAp: true,
    allowAppleRecovery: false,
  });

  // Pause the story workflow on a special quest and verify team switch dropdown on resume (excludes advancedMode grand team).
  state = {
    id: "story-1",
    mode: "storyList",
    chapterId: 0,
    chapterName: "当前主线物语剧情列表",
    projectId: "team-1",
    stage: "paused",
    quests: [
      {
        questId: 94061010,
        title: "R-36M2-Voevoda 攻略战",
        spot: "当前剧情列表",
        status: "paused",
        completedRuns: 0,
        observedRemaining: 1,
        message: "特殊关卡：等待确认或切换队伍",
        specialQuest: true,
        assignedTeamName: null,
      },
    ],
    currentQuestId: 94061010,
    completedQuests: 0,
    skippedQuests: 0,
    totalQuests: 1,
    battleRuns: 0,
    message: "检测到特殊关卡「R-36M2-Voevoda 攻略战」，已按设置暂停",
  };
  await act(async () => listeners.get("cn-chapter-clear-workflow")?.());
  expect(await screen.findByText("特殊关卡")).toBeVisible();
  expect(screen.getByText("只打 0 AP")).toBeVisible();
  expect(screen.getByRole("button", { name: "导出脱敏诊断包" })).toBeEnabled();
  await user.click(screen.getByRole("combobox", { name: "继续时切换队伍" }));
  expect(screen.queryByRole("option", { name: /术冠/ })).not.toBeInTheDocument();
  await user.click(screen.getByRole("option", { name: "切换队伍：高难单体队" }));
  await user.click(screen.getByRole("button", { name: "重新核对并继续" }));
  expect(invoke).toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", {
    workflowId: "story-1",
    overrideProjectId: "boss-1",
  });

  // Stop workflow, inspect Christmas chapter, verify special badge & per-quest override dropdown.
  await user.click(screen.getByRole("button", { name: "停止清理" }));
  await user.click(screen.getByRole("combobox", { name: "主线物语参考章节" }));
  await user.click(screen.getByRole("option", { name: /圣诞节2018/ }));
  expect(await screen.findByText("特殊关卡 · 可自选队伍")).toBeVisible();
  await user.click(screen.getByRole("combobox", { name: "第8节 花映深渊 队伍" }));
  await user.click(screen.getByRole("option", { name: "指定：高难单体队" }));
  await user.click(screen.getByRole("button", { name: "用「预配置队伍」全自动章节推进（自动寻路）" }));
  expect(start.startStoryChapter).toHaveBeenCalledWith({
    chapterId: 8354,
    startFromQuestId: null,
    questTeamOverrides: { 94046908: "boss-1" },
    allowNaturalAp: true,
    allowAppleRecovery: false,
  });
});

it("displays Chaldea/Atlas battle intel (Break bars, classes, traits, CN restrictions, hints) in ChapterClearPanel and supports on-demand intel in QuestGuide", async () => {
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "get_cn_main_interlude_plan") {
      return {
        ...structuredClone(christmasPlan),
        quests: [
          {
            questId: 94141303,
            name: "迪拜的白色墙壁与冷漠的黑色比基尼",
            spot: "酒店",
            phaseCount: 2,
            rewardCount: 1,
            recommendLv: 50,
            noBattle: false,
            noContinue: false,
            battleIntel: {
              specialReasons: ["固定助战强敌", "禁用令咒/御主技能"],
              enemyClasses: ["狂", "枪"],
              maxBreakBars: 2,
              maxEnemyHp: 188249,
              bosses: [
                {
                  name: "珀西瓦尔",
                  className: "枪",
                  hpBars: [77896, 110353],
                  traits: ["男性", "地", "从者"],
                  fromCallDeck: false,
                },
              ],
              restrictions: ["哈贝特洛特不可出击"],
              supportOnly: true,
              disableContinue: false,
              disableCommandSpells: true,
              disableMasterSkills: true,
              hasFieldGimmick: false,
              hasCallDeck: false,
              fieldTraits: ["燃烧"],
              hints: ["优先破除防御强化。"],
              phaseSummaries: ["2波 · 狂/枪 · Break 2管"],
            },
          },
        ],
      };
    }
    if (command === "search_cn_quests") {
      return {
        total: 1,
        quests: [
          {
            id: 93040150,
            name: "【高难度】极寒的强者",
            war: "白纸化地球",
            spot: "极地",
            kind: "free",
            ap: 5,
            openedAt: 1,
            closedAt: 9999999999,
            runs: 0,
            rates: {},
          },
        ],
        items: {},
        updated: 1,
      };
    }
    if (command === "get_cn_quest_battle_intel" && args?.questId === 93040150) {
      return {
        specialReasons: ["高难度关卡", "Break 3管"],
        enemyClasses: ["骑", "降"],
        maxBreakBars: 3,
        maxEnemyHp: 481139,
        bosses: [
          {
            name: "暗之高扬斯卡娅",
            className: "降",
            hpBars: [57492, 100611, 150916],
            traits: ["神性", "魔性", "猛兽"],
            fromCallDeck: false,
          },
        ],
        restrictions: [],
        supportOnly: false,
        disableContinue: false,
        disableCommandSpells: false,
        disableMasterSkills: false,
        hasFieldGimmick: true,
        hasCallDeck: false,
        fieldTraits: ["都市"],
        hints: ["注意猛兽特攻。"],
        phaseSummaries: ["1波 · 骑/降 · Break 3管"],
      };
    }
    return original(command, args);
  });

  const user = userEvent.setup();
  renderWithTheme(<QuestGuide onBack={vi.fn()} chapterClear={starter()} />);

  // On-demand battle intel in QuestGuide search tab
  await user.click(await screen.findByRole("button", { name: "【高难度】极寒的强者" }));
  await user.click(screen.getByRole("button", { name: "查看敌方/机制情报" }));
  expect(await screen.findByText(/暗之高扬斯卡娅（降 5.7万 \/ 10.1万 \/ 15.1万/)).toBeVisible();
  expect(screen.getByText(/官方攻略提示：注意猛兽特攻。/)).toBeVisible();
  expect(invoke).toHaveBeenCalledWith("get_cn_quest_battle_intel", { questId: 93040150 });

  // Pre-bundled battle intel flags Lv.50 forced-support Dubai boss as special in ChapterClearPanel
  await user.click(screen.getByRole("tab", { name: "推图" }));
  await user.click(screen.getByRole("radio", { name: "主线物语" }));
  await user.click((await screen.findAllByRole("button", { name: "查看清单" }))[0]);
  expect(await screen.findByText("特殊关卡 · 固定助战")).toBeVisible();
  expect(screen.getByText("Break 2管")).toBeVisible();
  expect(screen.getByText(/珀西瓦尔（枪 7.8万 \/ 11万/)).toBeVisible();
  expect(screen.getByText(/编队限制：哈贝特洛特不可出击/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "查看官方攻略提示" }));
  expect(screen.getByText("攻略提示：优先破除防御强化。")).toBeVisible();
});

it("supports one-click Part 2 to OC4 multi-chapter queue selection, grouped progress, and retry skipped", async () => {
  const preset = {
    presetId: "part2_to_oc4",
    label: "第2部 第1章 → 奏章Ⅳ（14 章 · 178 关）",
    chapterIds: [301, 302, 303, 304, 305, 306, 307, 308, 310, 311, 402, 403, 404, 405],
    totalQuests: 178,
    claimedQuests: 2,
    chapters: [
      { id: 301, name: "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅", questCount: 14, claimedCount: 2, group: "part2" },
      { id: 302, name: "Lostbelt No.2 无间冰焰世纪 诸神黄昏", questCount: 11, claimedCount: 0, group: "part2" },
      { id: 303, name: "Lostbelt No.3 人智统合真国 SIN", questCount: 11, claimedCount: 0, group: "part2" },
      { id: 304, name: "Lostbelt No.4 创世灭亡轮回 由伽·刹多罗", questCount: 10, claimedCount: 0, group: "part2" },
      { id: 305, name: "Lostbelt No.5 神代巨神海洋 亚特兰蒂斯", questCount: 9, claimedCount: 0, group: "part2" },
      { id: 306, name: "Lostbelt No.5 星间都市山脉 奥林波斯", questCount: 11, claimedCount: 0, group: "part2" },
      { id: 307, name: "第2部 第5.5章 地狱界曼荼罗 平安京", questCount: 13, claimedCount: 0, group: "part2" },
      { id: 308, name: "Lostbelt No.6 妖精圆桌领域 阿瓦隆·勒·菲", questCount: 16, claimedCount: 0, group: "part2" },
      { id: 310, name: "第2部 第6.5章 死想显现界域 Traum", questCount: 16, claimedCount: 0, group: "part2" },
      { id: 311, name: "Lostbelt No.7 黄金树海纪行 纳维·米克特兰", questCount: 16, claimedCount: 0, group: "part2" },
      { id: 402, name: "奏章Ⅰ 虚数罗针内界 平面之月", questCount: 11, claimedCount: 0, group: "ordealCall" },
      { id: 403, name: "奏章Ⅱ 不可逆废弃孔 伊底", questCount: 12, claimedCount: 0, group: "ordealCall" },
      { id: 404, name: "奏章Ⅲ 新灵长后继战 原型肇始", questCount: 15, claimedCount: 0, group: "ordealCall" },
      { id: 405, name: "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯", questCount: 13, claimedCount: 0, group: "ordealCall" },
    ],
  };
  const queueWorkflow: ChapterClearWorkflow = {
    id: "queue-1",
    mode: "freeQueue",
    chapterId: 307,
    chapterName: "第2部 第5.5章 地狱界曼荼罗 平安京",
    projectId: "team-1",
    stage: "completed",
    currentChapterIndex: 1,
    queuedChapterIds: preset.chapterIds,
    chapters: [
      {
        chapterId: 301,
        chapterName: "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅",
        status: "completed",
        totalQuests: 2,
        completedQuests: 1,
        skippedQuests: 1,
        skippedClaimed: 1,
        skippedNotZeroAp: 0,
        skippedLocked: 0,
        skippedNotFound: 0,
      },
      {
        chapterId: 307,
        chapterName: "第2部 第5.5章 地狱界曼荼罗 平安京",
        status: "skipped",
        totalQuests: 1,
        completedQuests: 0,
        skippedQuests: 1,
        skippedClaimed: 0,
        skippedNotZeroAp: 1,
        skippedLocked: 0,
        skippedNotFound: 0,
      },
    ],
    quests: [
      { questId: 30101, chapterId: 301, chapterName: "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅", title: "冰原", spot: "A", status: "completed", completedRuns: 3, message: "已完成" },
      { questId: 30102, chapterId: 301, chapterName: "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅", title: "冻土", spot: "B", status: "skipped", skipReason: "claimedLedger", completedRuns: 0, message: "台账命中" },
      { questId: 30701, chapterId: 307, chapterName: "第2部 第5.5章 地狱界曼荼罗 平安京", title: "朱雀门", spot: "C", status: "skipped", skipReason: "notZeroAp", completedRuns: 0, message: "当前消耗 21 AP" },
    ],
    currentQuestId: null,
    completedQuests: 1,
    skippedQuests: 2,
    totalQuests: 3,
    battleRuns: 3,
    message: "多章 0 AP 首通完成",
  };

  let activeWf: ChapterClearWorkflow | null = null;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "get_cn_chapter_clear_workflow") return activeWf;
    if (command === "list_cn_free_chapters") return catalog;
    if (command === "get_cn_chapter_clear_plan") return plan;
    if (command === "list_cn_free_queue_presets") return [preset];
    if (command === "list_projects") return [];
    if (command === "retry_skipped_cn_chapter_clear_workflow") {
      activeWf = { ...queueWorkflow, stage: "scanning", message: "重新核对 1 个此前跳过的自由关" };
      return activeWf;
    }
    return null;
  });

  const startQueue = vi.fn(async () => {
    activeWf = queueWorkflow;
    return queueWorkflow;
  });
  const user = userEvent.setup();
  renderWithTheme(
    <ChapterClearPanel start={{ teamName: "所长通刷队", start: vi.fn(), startQueue }} />,
  );

  await openFreeQuests();
  const presetBtn = await screen.findByRole("button", { name: /一键勾选 第2部 第1章 → 奏章Ⅳ/ });
  await user.click(presetBtn);
  await user.click(screen.getByRole("checkbox", { name: /忽略已领台账/ }));
  const launchBtn = screen.getByRole("button", { name: /开始多章连清（14 章 · 178 关）/ });
  await user.click(launchBtn);
  expect(startQueue).toHaveBeenCalledWith({
    chapterIds: preset.chapterIds,
    ignoreLedger: true,
    allowNaturalAp: true,
    allowAppleRecovery: false,
    useTeapot: false,
  });

  expect(await screen.findByText(/第 2\/2 章 · 第2部 第5.5章 地狱界曼荼罗 平安京/)).toBeVisible();
  expect(screen.getByText("台账跳过")).toBeVisible();
  expect(screen.getByText("非 0 AP 跳过")).toBeVisible();

  await user.click(screen.getByRole("button", { name: "仅重试跳过关卡（1）" }));
  expect(invoke).toHaveBeenCalledWith("retry_skipped_cn_chapter_clear_workflow", { workflowId: "queue-1", allowNaturalAp: true, allowAppleRecovery: false, useTeapot: false });
});

it("uses startQueue even when only 1 chapter is checked in the custom multi-chapter picker", async () => {
  const preset = {
    presetId: "part2_to_oc4",
    label: "第2部 第1章 → 奏章Ⅳ（14 章 · 178 关）",
    chapterIds: [301, 404],
    totalQuests: 29,
    claimedQuests: 0,
    chapters: [
      { id: 301, name: "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅", questCount: 14, claimedCount: 0, group: "part2" },
      { id: 404, name: "奏章Ⅲ 新灵长后继战 原型肇始", questCount: 15, claimedCount: 0, group: "ordealCall" },
    ],
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "get_cn_chapter_clear_workflow") return null;
    if (command === "list_cn_free_chapters") return catalog;
    if (command === "get_cn_chapter_clear_plan") return plan;
    if (command === "list_cn_free_queue_presets") return [preset];
    if (command === "list_projects") return [];
    return null;
  });

  const startSingle = vi.fn(async () => initial);
  const startQueue = vi.fn(async () => ({ ...initial, mode: "freeQueue" as const, queuedChapterIds: [301] }));
  const user = userEvent.setup();
  renderWithTheme(
    <ChapterClearPanel start={{ teamName: "所长通刷队", start: startSingle, startQueue }} />,
  );

  await openFreeQuests();
  // Dropdown defaults to 404; open custom picker and check ONLY 301 -> must invoke startQueue([301]), NOT start(404)!
  await user.click(await screen.findByRole("button", { name: "自定义多章勾选" }));
  await user.click(screen.getByRole("checkbox", { name: /Lostbelt No\.1 永久冻土帝国/ }));
  await user.click(screen.getByRole("button", { name: /开始多章连清（1 章 · 14 关）/ }));

  expect(startQueue).toHaveBeenCalledWith({ chapterIds: [301], ignoreLedger: false, allowNaturalAp: true, allowAppleRecovery: false, useTeapot: false });
  expect(startSingle).not.toHaveBeenCalled();
});

it("ticks parts 1 and 1.5 together and starts them in story order with a teapot per battle", async () => {
  const preset = (presetId: string, label: string, group: string, ids: number[]) => ({
    presetId, label, chapterIds: ids, totalQuests: ids.length * 10, claimedQuests: 0,
    chapters: ids.map(id => ({ id, name: `章节${id}`, questCount: 10, claimedCount: 0, group })),
  });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "get_cn_chapter_clear_workflow") return null;
    if (command === "list_cn_free_chapters") return catalog;
    if (command === "get_cn_chapter_clear_plan") return plan;
    if (command === "list_cn_free_queue_presets") return [
      preset("part1", "第1部 特异点F → 第七特异点", "part1", [100, 101]),
      preset("part15", "1.5部 亚种特异点Ⅰ → Ⅳ", "part15", [201]),
      preset("part2_to_oc4", "第2部 第1章 → 奏章Ⅳ", "part2", [301]),
    ];
    return null;
  });
  const startQueue = vi.fn(async () => initial);
  const user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel start={{ teamName: "所长通刷队", start: vi.fn(), startQueue }} />);
  await openFreeQuests();

  // Later part first: the queue still follows the story.
  await user.click(await screen.findByRole("button", { name: /一键勾选 1\.5部/ }));
  await user.click(screen.getByRole("button", { name: /一键勾选 第1部/ }));
  expect(screen.getByText("第 1 部（特异点F～第七特异点）")).toBeVisible();
  expect(screen.getByRole("checkbox", { name: /章节301/ })).not.toBeChecked();
  await user.click(screen.getByRole("button", { name: /取消勾选 第1部/ }));
  expect(screen.getByText(/已选 1 章 · 10 关/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: /一键勾选 第1部/ }));

  const teapot = screen.getByRole("checkbox", { name: "每场使用茶壶" });
  expect(teapot).not.toBeChecked();
  expect(screen.getByText("禁石 · 禁令咒 · 禁茶壶/风暴罐")).toBeVisible();
  await user.click(teapot);
  expect(screen.getByText("有茶壶就用 · 禁石 · 禁令咒 · 禁风暴罐")).toBeVisible();
  await user.click(screen.getByRole("button", { name: /开始多章连清（3 章 · 30 关）/ }));
  expect(startQueue).toHaveBeenCalledExactlyOnceWith({
    chapterIds: [100, 101, 201], ignoreLedger: false, allowNaturalAp: true, allowAppleRecovery: false, useTeapot: true,
  });
});

it("retries only eligible single-chapter skips, excluding previously claimed rewards", async () => {
  state = { ...structuredClone(initial), mode: "free", stage: "completed", skippedQuests: 2, quests: [
    { ...initial.quests[0], status: "skipped", skipReason: "locked" },
    { ...initial.quests[1], status: "skipped", skipReason: "alreadyClaimed" },
    { ...initial.quests[2], status: "completed" },
  ] };
  renderWithTheme(<ChapterClearPanel />);
  await openFreeQuests();
  // The switch on the page decides, not what the finished run used.
  await userEvent.setup().click(screen.getByRole("checkbox", { name: "每场使用茶壶" }));
  await userEvent.setup().click(await screen.findByRole("button", { name: "仅重试跳过关卡（1）" }));
  expect(invoke).toHaveBeenCalledWith("retry_skipped_cn_chapter_clear_workflow", { workflowId: "clear-1", allowNaturalAp: true, allowAppleRecovery: false, useTeapot: true });
  expect(await screen.findByText("仅核对锁定关卡")).toBeVisible();
  expect(screen.queryByRole("button", { name: /仅重试跳过关卡/ })).toBeNull();
});

it.each([
  [false, false, "未开启（满绊时核对本关后暂停）"],
  [true, true, "已开启（自动补全）"],
  [true, false, "已开启（手动候补）"],
] as const)("shows saved rotation in free quests only (%s, %s)", async (enabled, autoFill, label) => {
  const user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel start={{ ...starter(), bondRotationSummary: { enabled, autoFill } }} />);
  await openFreeQuests();
  expect(await screen.findByText(`满绊换人：${label}`)).toBeInTheDocument();
  await user.click(screen.getByRole("radio", { name: "主线物语" }));
  expect(screen.queryByText(/满绊换人/)).not.toBeInTheDocument();
});

it.each(["light", "dark"] as const)("keeps a claimed row complete while offering chapter-only bond recovery (%s)", async appearance => {
  state = {
    ...structuredClone(initial), mode: "free", stage: "paused", awaitingManualConfirmation: true,
    battleRuns: 1, completedQuests: 1, message: "本场首通已计入",
    bondRotation: { enabled: true, mode: "autofill", rotations: 1, needsVerification: false, advice: { a: "保留原礼装" },
      blocked: "候补用尽", canContinueWithoutRotation: true },
  };
  state.quests[0].status = "completed";
  const edit = vi.fn();
  renderWithTheme(<ChapterClearPanel start={starter()} onEditTeam={edit} />, {
    wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
  });
  const user = userEvent.setup();
  const proceed = await screen.findByRole("button", { name: "不换人继续" });
  expect(screen.getByText("已换人 1 次")).toBeInTheDocument();
  expect(screen.getByText("保留原礼装")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "跳过本关并继续" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "编辑编队" }));
  expect(edit).toHaveBeenCalledOnce();
  await user.click(proceed);
  expect(invoke).toHaveBeenCalledWith("continue_cn_chapter_clear_without_rotation", { workflowId: initial.id });
  await screen.findByText("正在继续");
  expect(screen.queryByRole("button", { name: "不换人继续" })).toBeNull();
});

it.each(["light", "dark"] as const)("keeps a stopped selection locked until verified or explicitly cleared (%s)", async appearance => {
  const locked = vi.fn();
  state = {
    ...structuredClone(initial), stage: "battling",
    bondRotation: { enabled: true, mode: "listed", rotations: 0, advice: {}, needsVerification: true },
  };
  renderWithTheme(<ChapterClearPanel start={starter()} onLockedChange={locked} />, {
    wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
  });
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "停止清理" }));
  const resume = await screen.findByRole("button", { name: "重新核对并继续" });
  expect(locked).toHaveBeenLastCalledWith(true);
  expect(screen.queryByRole("button", { name: /首通清理/ })).toBeNull();
  expect(screen.queryByRole("button", { name: "不换人继续" })).toBeNull();
  expect(screen.queryByRole("button", { name: "停止清理" })).toBeNull();
  expect(screen.getByRole("button", { name: "取消并清除任务" })).toBeEnabled();
  await user.click(resume);
  expect(invoke).toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", { workflowId: initial.id });
  expect(await screen.findByText("重新核对中")).toBeVisible();
});

it("allows explicit discard when all quests finished before a pending swap could be checked", async () => {
  state = {
    ...structuredClone(initial), stage: "completed", completedQuests: initial.totalQuests,
    quests: initial.quests.map(q => ({ ...q, status: "completed" })),
    bondRotation: { enabled: true, mode: "listed", rotations: 0, advice: {}, needsVerification: true },
  };
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  const cancel = await screen.findByRole("button", { name: "取消并清除任务" });
  expect(screen.queryByRole("button", { name: /首通清理/ })).toBeNull();
  await userEvent.setup().click(cancel);
  expect(invoke).toHaveBeenCalledWith("cancel_cn_chapter_clear_workflow", { workflowId: initial.id });
});

it("forwards selected overrideProjectId when clicking continue without rotation on a paused freeQueue workflow", async () => {
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "list_projects") {
      return [
        { id: "team-1", name: "所长通刷队", advancedMode: false },
        { id: "team-2", name: "备用速刷队", advancedMode: false },
      ];
    }
    if (command === "continue_cn_chapter_clear_without_rotation") {
      return { ...state!, stage: "scanning", message: "已切换至「备用速刷队」，重新读取关卡进度后继续" };
    }
    return original(command, args);
  });
  state = {
    ...structuredClone(initial),
    mode: "freeQueue",
    stage: "paused",
    awaitingManualConfirmation: true,
    message: "候补用尽",
    bondRotation: {
      enabled: true,
      mode: "listed",
      rotations: 1,
      needsVerification: false,
      advice: {},
      blocked: "候补用尽",
      canContinueWithoutRotation: true,
    },
  };
  const user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  await user.click(await screen.findByRole("combobox", { name: "继续时切换队伍" }));
  await user.click(screen.getByRole("option", { name: "切换队伍：备用速刷队" }));
  await user.click(screen.getByRole("button", { name: "不换人继续" }));
  expect(invoke).toHaveBeenCalledWith("continue_cn_chapter_clear_without_rotation", {
    workflowId: initial.id,
    overrideProjectId: "team-2",
  });
});

it("offers skipping the current chapter on a paused multi-chapter freeQueue and hides it when paused in battle or backend disallows", async () => {
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "skip_current_cn_chapter_clear_chapter") {
      return { ...state!, stage: "scanning", message: "已手动跳过本章剩余关卡，继续核对下一章" };
    }
    return original(command, args);
  });
  const baseFreeQueue: ChapterClearWorkflow = {
    ...structuredClone(initial),
    mode: "freeQueue",
    chapterId: 307,
    chapterName: "第2部 第5.5章 地狱界曼荼罗 平安京",
    stage: "paused",
    pausedByActivityEnd: true,
    pausedInBattle: false,
    canSkipCurrentChapter: true,
    currentQuestId: 30702,
    quests: [
      { questId: 30701, chapterId: 307, chapterName: "平安京", title: "侍从池领", spot: "七条四坊", status: "skipped", skipReason: "notZeroAp", completedRuns: 0, message: "21 AP" },
      { questId: 30702, chapterId: 307, chapterName: "平安京", title: "中川附近", spot: "贵族宅邸", status: "pending", completedRuns: 0, message: "待读取" },
      { questId: 30801, chapterId: 308, chapterName: "阿瓦隆", title: "康沃尔", spot: "康沃尔", status: "pending", completedRuns: 0, message: "待读取" },
    ],
    message: "连续 3 关确认非 0 AP，当前没有首通 0 AP 活动，已暂停。要继续请重新开始并勾选「照常消耗体力」",
  };
  state = structuredClone(baseFreeQueue);
  const user = userEvent.setup();
  const first = renderWithTheme(<ChapterClearPanel start={starter()} />);
  const skipChapterBtn = await screen.findByRole("button", { name: "跳过本章继续下一章" });
  await user.click(skipChapterBtn);
  expect(invoke).toHaveBeenCalledWith("skip_current_cn_chapter_clear_chapter", { workflowId: initial.id });
  first.unmount();

  state = { ...structuredClone(baseFreeQueue), pausedInBattle: true, canSkipCurrentChapter: false };
  const second = renderWithTheme(<ChapterClearPanel start={starter()} />);
  await screen.findByRole("button", { name: "跳过本关并继续" });
  expect(screen.queryByRole("button", { name: /跳过本章/ })).not.toBeInTheDocument();
  second.unmount();

  state = { ...structuredClone(baseFreeQueue), pausedInBattle: false, canSkipCurrentChapter: false };
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  await screen.findByRole("button", { name: "跳过本关并继续" });
  expect(screen.queryByRole("button", { name: /跳过本章/ })).not.toBeInTheDocument();
});

it("separates the three modes and only permits manual progression for LB7", async () => {
  const start = starter(), user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel start={start} />);
  const tabs = screen.getAllByRole("radio");
  expect(tabs).toHaveLength(3);
  ["主线推进", "主线物语", "自由关首通"].forEach((name, i) => expect(tabs[i]).toHaveAccessibleName(name));
  expect(screen.getByText("消耗自然体力")).toBeVisible();
  expect(screen.getByText("禁苹果 · 禁石 · 禁令咒")).toBeVisible();
  expect(screen.queryByText(/^0 AP/)).toBeNull();
  const chapter = screen.getByRole("combobox", { name: "主线章节" });
  expect(chapter).toHaveTextContent("当前地图快速续推（停在终端或章节地图，按「下一个」推进）");
  await user.click(chapter);
  for (const era of ["第 1 部", "1.5 部", "第 2 部", "奏章"]) expect(screen.getByText(era)).toBeVisible();
  expect(screen.getAllByRole("option")[0]).toHaveTextContent("当前地图快速续推");
  await user.click(screen.getByRole("option", { name: /LB7 黄金树海纪行/ }));
  expect(screen.getByText("仅支持手动推进")).toBeVisible();
  expect(screen.getByText("涉及特殊远征与昼夜机制")).toBeVisible();
  expect(screen.getByRole("button", { name: /开始主线推进/ })).toBeDisabled();
  expect(invoke).not.toHaveBeenCalledWith("get_cn_main_story_plan", expect.anything());
  await user.click(screen.getByRole("radio", { name: "主线物语" }));
  expect(screen.getByRole("checkbox", { name: "照常消耗体力" })).toBeChecked();
  expect(screen.getByText(/平时每个阶段 5 AP/)).toBeVisible();
  expect(screen.queryByText("消耗自然体力")).toBeNull();
  await openFreeQuests();
  expect(screen.getByRole("checkbox", { name: "照常消耗体力" })).toBeChecked();
  expect(start.startStoryPush).not.toHaveBeenCalled();
});

it.each(["light", "dark"] as const)("explains the default team flow and warns when it is overridden in %s mode", async appearance => {
  const user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel start={starter()} />, {
    wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
  });
  await waitFor(() => expect(screen.getByRole("button", { name: /开始主线推进/ })).toBeEnabled());
  const auto = screen.getByRole("checkbox", { name: "强制主线通用自动打法（忽略队伍流程，自动开技能 + 宝具优先）" });
  const fallback = "关闭时优先按当前队伍战斗流程出击；未配置指令或超时回合会自动开技能并宝具优先兜底";
  const quickWarning = "已开启：将忽略当前队伍的 3T 指令，每回合自动开可用技能并宝具优先（快速续推暂停换队会替换默认队伍并沿用此开关）";
  const warning = "已开启：将忽略默认队伍的 3T 指令，每回合自动开可用技能并宝具优先（特殊关卡自选队伍仍按该队伍流程出击）";
  expect(auto).not.toBeChecked();
  expect(screen.getByText(fallback)).toHaveAttribute("data-accent-color", "gray");
  expect(screen.queryByText(warning)).toBeNull();
  await user.click(auto);
  expect(screen.getByText(quickWarning)).toHaveAttribute("data-accent-color", "amber");
  expect(screen.queryByText(warning)).toBeNull();
  await user.click(screen.getByRole("combobox", { name: "主线章节" }));
  await user.click(screen.getByRole("option", { name: "终局特异点" }));
  expect(screen.queryByText(quickWarning)).toBeNull();
  expect(screen.getByText(warning)).toBeVisible();
  expect(screen.getByText(warning)).toHaveAttribute("data-accent-color", "amber");
  expect(screen.queryByText(fallback)).toBeNull();
  await user.click(auto);
  expect(screen.getByText(fallback)).toBeVisible();
  expect(screen.queryByText(warning)).toBeNull();
});

it("uses the catalog's special flags, selected start, team and pause overrides only for the chosen story", async () => {
  const user = userEvent.setup(), start = starter();
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (cmd, args) => cmd === "list_projects"
    ? [{ id: "boss", name: "专队" }, { id: "grand", name: "冠位队", advancedMode: true }]
    : original(cmd, args));
  renderWithTheme(<ChapterClearPanel start={start} />);
  await user.click(screen.getByRole("combobox", { name: "主线章节" }));
  await user.click(screen.getByRole("option", { name: "终局特异点" }));
  expect(invoke).toHaveBeenCalledWith("get_cn_main_story_plan", { chapterId: 108 });
  expect(screen.getByText("3 节 · 预计总 AP 42 · 高难 2 节")).toBeVisible();
  expect(screen.getByText("请核对魔神柱专队")).toBeVisible();
  const auto = screen.getByRole("checkbox", { name: /主线通用自动打法/ });
  const pause = screen.getByRole("checkbox", { name: "高难 / 特殊战进入前暂停" });
  expect(auto).not.toBeChecked();
  expect(pause).toBeChecked();
  await user.click(auto);
  await user.click(pause);
  const from = screen.getByRole("combobox", { name: "起始节次" });
  expect(from).toHaveTextContent("从首节开始");
  await user.click(from);
  await user.click(screen.getByRole("option", { name: /第2节 交锋/ }));
  expect(screen.queryByRole("combobox", { name: /第1节 序幕 队伍/ })).toBeNull();
  await user.click(screen.getByRole("combobox", { name: "第2节 交锋 队伍" }));
  expect(screen.queryByRole("option", { name: /冠位队/ })).toBeNull();
  await user.click(screen.getByRole("option", { name: "指定：专队" }));
  await user.click(screen.getByRole("combobox", { name: "第3节 终幕 队伍" }));
  await user.click(screen.getByRole("option", { name: "到本关暂停选队" }));
  await user.click(screen.getByRole("button", { name: /开始主线推进/ }));
  expect(start.startStoryPush).toHaveBeenCalledExactlyOnceWith({
    chapterId: 108, startFromQuestId: 10802, questTeamOverrides: { 10802: "boss", 10803: "__pause__" },
    storyUniversalAuto: true, pauseOnSpecialQuests: false,
  });
  expect(await screen.findByText("核对主线进度")).toBeVisible();
  expect(screen.getAllByText("待推进")).toHaveLength(3);
  expect(start.startStoryChapter).not.toHaveBeenCalled();
});

it("reloads the profile defaults and drops the previous chapter draft while mounted", async () => {
  const user = userEvent.setup();
  const original = vi.mocked(invoke).getMockImplementation()!;
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  await user.click(screen.getByRole("combobox", { name: "主线章节" }));
  await user.click(await screen.findByRole("option", { name: "终局特异点" }));
  expect(screen.getByRole("checkbox", { name: /主线通用自动打法/ })).not.toBeChecked();
  vi.mocked(invoke).mockImplementation(async (cmd, args) => cmd === "get_cn_scheduler_snapshot"
    ? { tasks: [{ kind: "storyPush", config: { storyUniversalAuto: true, pauseOnSpecialQuests: false } }] }
    : original(cmd, args));
  await act(async () => listeners.get("profile-changed")?.());
  expect(screen.getByRole("combobox", { name: "主线章节" })).toHaveTextContent("当前地图快速续推");
  expect(screen.getByRole("checkbox", { name: /主线通用自动打法/ })).toBeChecked();
  expect(screen.getByRole("checkbox", { name: "高难 / 特殊战进入前暂停" })).not.toBeChecked();
});

it("keeps manual commands after editing the team and returning to story push", async () => {
  const user = userEvent.setup(), start = starter();
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (cmd, args) => cmd === "get_cn_scheduler_snapshot"
    ? { tasks: [{ kind: "storyPush", config: { storyUniversalAuto: true, pauseOnSpecialQuests: true } }] }
    : original(cmd, args));
  function RoundTrip() {
    const [draft, setDraft] = useState<MainStoryPushOptions>();
    const [editing, setEditing] = useState(false);
    return editing ? <button onClick={() => setEditing(false)}>返回推图</button> : (
      <QuestGuide onBack={vi.fn()} chapterClearRequest={1} chapterClear={start}
        storyPushDraft={draft} onStoryPushDraftChange={setDraft} onEditTeam={() => setEditing(true)} />
    );
  }
  renderWithTheme(<RoundTrip />);
  const auto = () => screen.getByRole("checkbox", { name: /主线通用自动打法/ });
  await waitFor(() => expect(auto()).toBeChecked());
  await user.click(auto());
  await user.click(screen.getByRole("button", { name: "编辑编队" }));
  await user.click(screen.getByRole("button", { name: "返回推图" }));
  await waitFor(() => expect(screen.getByRole("button", { name: /开始主线推进/ })).toBeEnabled());
  expect(auto()).not.toBeChecked();
  await user.click(screen.getByRole("button", { name: /开始主线推进/ }));
  expect(start.startStoryPush).toHaveBeenCalledWith(expect.objectContaining({ storyUniversalAuto: false }));
});

it("renders manual story options from Rust independently of the scheduled task", async () => {
  const start = starter();
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (cmd, args) => cmd === "get_cn_scheduler_snapshot"
    ? { tasks: [{ kind: "storyPush", config: { storyUniversalAuto: false, pauseOnSpecialQuests: false } }] }
    : original(cmd, args));
  renderWithTheme(<ChapterClearPanel start={start} />);
  await userEvent.click(await screen.findByRole("button", { name: /开始主线推进/ }));
  expect(invoke).toHaveBeenCalledWith("get_cn_scheduler_snapshot", { defaultsOnly: true });
  expect(start.startStoryPush).toHaveBeenCalledWith(expect.objectContaining({
    storyUniversalAuto: false, pauseOnSpecialQuests: false,
  }));
});

it("clears the old starting section and overrides when switching to a quick push", async () => {
  const user = userEvent.setup(), start = starter();
  renderWithTheme(<ChapterClearPanel start={start} />);
  const chapter = screen.getByRole("combobox", { name: "主线章节" });
  await user.click(chapter);
  await user.click(screen.getByRole("option", { name: "终局特异点" }));
  await user.click(screen.getByRole("combobox", { name: "起始节次" }));
  await user.click(screen.getByRole("option", { name: /第3节/ }));
  await user.click(screen.getByRole("combobox", { name: "第3节 终幕 队伍" }));
  await user.click(screen.getByRole("option", { name: "到本关暂停选队" }));
  await user.click(chapter);
  await user.click(screen.getByRole("option", { name: /当前地图快速续推/ }));
  expect(screen.queryByRole("combobox", { name: "起始节次" })).toBeNull();
  await user.click(screen.getByRole("button", { name: /开始主线推进/ }));
  expect(start.startStoryPush).toHaveBeenCalledExactlyOnceWith({
    chapterId: 0, startFromQuestId: null, questTeamOverrides: {}, storyUniversalAuto: false, pauseOnSpecialQuests: true,
  });
});

it.each([
  ["free", "自由关首通"], ["freeQueue", "自由关首通"], ["storyList", "主线物语"],
  ["storyChapter", "主线物语"], ["storyPush", "主线推进"],
] as const)("restores the %s workflow to its own tab", async (mode, tab) => {
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  await openFreeQuests();
  state = { ...initial, mode, stage: "paused", message: "核对暂停进度" };
  await act(async () => listeners.get("cn-chapter-clear-workflow")?.());
  expect(await screen.findByText("核对暂停进度")).toBeVisible();
  expect(screen.getByRole("radio", { name: tab })).toBeChecked();
  expect(screen.getByRole("button", { name: "重新核对并继续" })).toBeEnabled();
  expect(screen.queryByRole("button", { name: /开始主线推进/ })).toBeNull();
});

it("displays observed AP and local wake time and resumes or stops the same waiting push", async () => {
  const wakeAt = new Date(2026, 11, 17, 15, 42).getTime() / 1000;
  state = { ...initial, mode: "storyPush", stage: "waitingAp", message: "自然体不足",
    waitingAp: { neededAp: 21, observedAp: 7, wakeAt, reason: "自然体不足" } };
  const user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  expect(await screen.findByText("等待回体")).toBeVisible();
  expect(screen.getByText(/本节需要 21 AP · 当前实测 7 AP · 预计回体完成 .*15:42/)).toBeVisible();
  expect(screen.queryByText(/^0 AP/)).toBeNull();
  expect(screen.queryByRole("button", { name: /跳过本关/ })).toBeNull();
  expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
  await user.click(screen.getByRole("button", { name: "重新核对并继续" }));
  expect(invoke).toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", { workflowId: initial.id });
  expect(await screen.findByText("核对主线进度")).toBeVisible();
  expect(screen.queryByText(/预计回体完成/)).toBeNull();
  await user.click(screen.getByRole("button", { name: "停止" }));
  expect(invoke).toHaveBeenCalledWith("stop_cn_chapter_clear_workflow", { workflowId: initial.id });
});

it("keeps the current map available if the chapter catalog fails and can retry the catalog", async () => {
  const user = userEvent.setup(), start = starter();
  const original = vi.mocked(invoke).getMockImplementation()!;
  let offline = true;
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === "list_cn_main_story_chapters" && offline) throw new Error("离线包未就绪");
    return original(cmd, args);
  });
  renderWithTheme(<ChapterClearPanel start={start} />);
  expect(await screen.findByRole("alert")).toHaveTextContent("离线包未就绪");
  expect(screen.getByRole("button", { name: /开始主线推进/ })).toBeEnabled();
  offline = false;
  await user.click(screen.getByRole("button", { name: "刷新清单与进度" }));
  expect(screen.queryByRole("alert")).toBeNull();
  await user.click(screen.getByRole("combobox", { name: "主线章节" }));
  expect(screen.getByRole("option", { name: "终局特异点" })).toBeVisible();
});

it("ignores a late plan after switching to a manual chapter", async () => {
  const user = userEvent.setup();
  const original = vi.mocked(invoke).getMockImplementation()!;
  let resolvePlan!: (value: MainStoryPlan) => void;
  vi.mocked(invoke).mockImplementation(async (cmd, args) => cmd === "get_cn_main_story_plan"
    ? new Promise<MainStoryPlan>(resolve => { resolvePlan = resolve; })
    : original(cmd, args));
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  const chapter = screen.getByRole("combobox", { name: "主线章节" });
  await user.click(chapter);
  await user.click(screen.getByRole("option", { name: "终局特异点" }));
  expect(screen.getByText("正在读取节次…")).toBeVisible();
  await user.click(chapter);
  await user.click(screen.getByRole("option", { name: /LB7/ }));
  await act(async () => resolvePlan(storyPlan));
  expect(screen.queryByText("第1节 序幕")).toBeNull();
  expect(screen.queryByRole("combobox", { name: "起始节次" })).toBeNull();
  expect(screen.getByRole("button", { name: /开始主线推进/ })).toBeDisabled();
});

it.each(["light", "dark"] as const)("does not invent an AP balance or wake time in %s mode", async appearance => {
  state = { ...initial, mode: "storyPush", stage: "waitingAp", quests: [],
    waitingAp: { neededAp: 23, observedAp: null, wakeAt: null, reason: "待核对" } };
  renderWithTheme(<Theme appearance={appearance}><ChapterClearPanel start={starter()} /></Theme>);
  expect(await screen.findByText(/本节需要 23 AP · 当前实测 未知 · 预计回体完成 待核对/)).toBeVisible();
  expect(screen.getByRole("button", { name: "重新核对并继续" })).toBeEnabled();
});

it("opts into only the selected team's apples for manual story push", async () => {
  const start = starter();
  const user = userEvent.setup();
  const { rerender } = renderWithTheme(<ChapterClearPanel start={{ ...start, apRecoveryItems: ["rainbow"] }} />);
  const checkbox = await screen.findByRole("checkbox", { name: /允许自动吃苹果/ });
  expect(checkbox).not.toBeChecked();
  await user.click(checkbox);
  expect(screen.getByText(/当前队伍未配置可用的苹果/)).toBeVisible();
  expect(screen.getByText("自然体 · 自动吃苹果")).toBeVisible();
  expect(screen.getByText("禁石 · 禁令咒 · 禁茶壶/风暴罐")).toBeVisible();
  rerender(<ChapterClearPanel start={{ ...start, apRecoveryItems: ["rainbow", "silver", "gold"] }} />);
  expect(await screen.findByText(/已配置苹果：黄金果实、白银果实（自动排除圣晶石）/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: /开始主线推进/ }));
  expect(start.startStoryPush).toHaveBeenCalledWith(expect.objectContaining({ allowAppleRecovery: true }));
});

it("retains apple consent only on the locked workflow and requires a new opt-in after completion", async () => {
  const user = userEvent.setup(), start = starter();
  renderWithTheme(<ChapterClearPanel start={{ ...start, apRecoveryItems: ["gold"] }} />);
  await user.click(await screen.findByRole("checkbox", { name: /允许自动吃苹果/ }));
  await user.click(screen.getByRole("button", { name: /开始主线推进/ }));
  expect(await screen.findByText("核对主线进度")).toBeVisible();
  expect(screen.getByText("自然体 · 自动吃苹果")).toBeVisible();
  state = { ...state!, stage: "completed" };
  await act(async () => listeners.get("cn-chapter-clear-workflow")?.());
  expect(await screen.findByRole("checkbox", { name: /允许自动吃苹果/ })).not.toBeChecked();
  expect(screen.getByText("禁苹果 · 禁石 · 禁令咒")).toBeVisible();
  await user.click(screen.getByRole("button", { name: /开始主线推进/ }));
  expect(start.startStoryPush.mock.calls.map(([options]) => options.allowAppleRecovery)).toEqual([true, false]);
});

it.each([true, false])("an unlocked draft ignores completed workflow apple consent %s", async saved => {
  state = { ...initial, mode: "storyPush", chapterId: 0, stage: "completed", allowAppleRecovery: saved };
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  const checkbox = await screen.findByRole("checkbox", { name: /允许自动吃苹果/ });
  if (!saved) await userEvent.click(checkbox);
  expect(screen.getByText(saved ? "禁苹果 · 禁石 · 禁令咒" : "自然体 · 自动吃苹果")).toBeVisible();
});

const unreadApWorkflow: ChapterClearWorkflow = {
  ...initial, mode: "storyPush", stage: "paused", canForceEnterUnreadAp: true,
  apPolicy: { kind: "naturalAp", maxApPerPhase: 40, reserve: 0 },
  unreadApPause: { id: "pause-16", questId: 401, title: "格洛斯特（Ⅱ）", chapterHeader: "妖精圆桌领域", progress: 1, total: 3 },
  message: "未能读清关卡「格洛斯特（Ⅱ）」的当前 AP",
};

it.each(["light", "dark"] as const)("confirms only the displayed unread AP pause in %s mode", async appearance => {
  state = structuredClone(unreadApWorkflow);
  const user = userEvent.setup();
  renderWithTheme(<Theme appearance={appearance}><ChapterClearPanel start={starter()} /></Theme>);
  const confirm = await screen.findByRole("button", { name: "已核对，强制进入本关" });
  expect(confirm).toHaveAttribute("title", "仅放行当前这一关，仍保留道具消耗与禁石/令咒保护");
  expect(screen.getByRole("button", { name: "重新核对并继续" })).toBeEnabled();
  expect(screen.queryByRole("button", { name: "跳过本关并继续" })).toBeNull();
  await user.click(confirm);
  expect(invoke).toHaveBeenCalledWith("confirm_unread_ap_once", { workflowId: initial.id, pauseId: "pause-16" });
  expect(invoke).not.toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", expect.anything());
  await waitFor(() => expect(screen.queryByRole("button", { name: "已核对，强制进入本关" })).toBeNull());
});

it("ordinary retry never confirms an unread AP pause", async () => {
  state = structuredClone(unreadApWorkflow);
  const user = userEvent.setup();
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  await user.click(await screen.findByRole("button", { name: "重新核对并继续" }));
  expect(invoke).toHaveBeenCalledWith("resume_cn_chapter_clear_workflow", { workflowId: initial.id });
  expect(invoke).not.toHaveBeenCalledWith("confirm_unread_ap_once", expect.anything());
});

it.each([
  { mode: "storyList" }, { mode: "storyChapter" }, { apPolicy: { kind: "zeroOnly" } },
  { stage: "waitingAp" }, { stage: "interrupted" }, { awaitingManualConfirmation: true },
  { pausedInBattle: true }, { canForceEnterUnreadAp: false }, { unreadApPause: undefined },
  { currentQuestId: 402 },
  { unreadApPause: { ...unreadApWorkflow.unreadApPause!, questId: undefined } },
] as const)("hides unread AP confirmation for an ineligible workflow %j", async patch => {
  state = { ...unreadApWorkflow, ...patch };
  renderWithTheme(<ChapterClearPanel start={starter()} />);
  await screen.findByRole("button", { name: "重新核对并继续" });
  expect(screen.queryByRole("button", { name: "已核对，强制进入本关" })).toBeNull();
});
