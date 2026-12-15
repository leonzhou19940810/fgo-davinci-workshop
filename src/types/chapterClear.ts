import type { QuestBattleIntel } from "./questGuide";

export type DataPackOrigin = "userPack" | "bundled" | "legacyCache";

export interface DataPackStatus {
  origin: DataPackOrigin;
  dataVersion: string;
  builtAt: number;
  updatedAt: number;
  questCount: number;
  mapCount: number;
  intelQuestCount?: number;
  staleDays: number;
}

export type MainInterludeRouteMode = "gateList" | "singleMap" | "listOnly";

export interface FreeChapter {
  id: number;
  name: string;
  questCount: number;
}

export interface FreeChapterCatalog {
  chapters: FreeChapter[];
  updated: number;
  dataPack?: DataPackStatus | null;
}

export interface MainInterludeSummary {
  id: number;
  name: string;
  questCount: number;
  quartzTotal: number;
  autoRouteMode?: MainInterludeRouteMode;
  gimmickNote: string;
}

export interface MainInterludeCatalog {
  chapters: MainInterludeSummary[];
  updated: number;
  dataPack?: DataPackStatus | null;
}

export interface ChapterClearQuest {
  clearDependencies?: number[];
  questId: number;
  name: string;
  spot: string;
  phaseCount: number | null;
  rewardCount: number | null;
  recommendLv?: number | null;
  noBattle?: boolean;
  noContinue?: boolean;
  battleIntel?: QuestBattleIntel | null;
}

export interface ChapterClearPlan {
  chapterId: number;
  chapterName: string;
  quests: ChapterClearQuest[];
}

export interface MainInterludePlan {
  chapterId: number;
  chapterName: string;
  autoRouteMode?: MainInterludeRouteMode;
  gimmickNote: string;
  quartzTotal: number;
  quests: ChapterClearQuest[];
}

export interface ZeroApQueuePresetChapter {
  id: number;
  name: string;
  questCount: number;
  claimedCount: number;
  group: "part2" | "ordealCall" | string;
}

export interface ZeroApQueuePreset {
  presetId: string;
  label: string;
  chapterIds: number[];
  totalQuests: number;
  claimedQuests: number;
  chapters: ZeroApQueuePresetChapter[];
}

export type ChapterClearMode = "free" | "freeQueue" | "storyList" | "storyChapter";
export type ChapterClearSkipReason =
  | "alreadyClaimed"
  | "claimedLedger"
  | "notZeroAp"
  | "locked"
  | "chapterNotFound"
  | "userStart"
  | "userSkipped";
export type ChapterClearStage = "scanning" | "entering" | "battling" | "verifying" | "completed" | "paused" | "stopped" | "interrupted";
export type ChapterClearQuestStatus = "pending" | "running" | "completed" | "skipped" | "paused";

export interface ChapterClearChapterSummary {
  chapterId: number;
  chapterName: string;
  status: ChapterClearQuestStatus;
  totalQuests: number;
  completedQuests: number;
  skippedQuests: number;
  skippedClaimed: number;
  skippedNotZeroAp: number;
  skippedLocked: number;
  skippedNotFound: number;
}

export interface ChapterClearWorkflow {
  allowNaturalAp?: boolean;
  id: string;
  mode?: ChapterClearMode;
  chapterId: number;
  chapterName: string;
  projectId: string;
  stage: ChapterClearStage;
  quests: {
    clearDependencies?: number[];
    questId: number;
    chapterId?: number;
    chapterName?: string;
    title: string;
    spot: string;
    status: ChapterClearQuestStatus;
    completedRuns: number;
    observedRemaining?: number | null;
    message: string;
    skipReason?: ChapterClearSkipReason | null;
    specialQuest?: boolean;
    assignedTeamName?: string | null;
  }[];
  chapters?: ChapterClearChapterSummary[];
  currentChapterIndex?: number;
  queuedChapterIds?: number[];
  pausedByActivityEnd?: boolean;
  ignoreLedger?: boolean;
  awaitingManualConfirmation?: boolean;
  pausedInBattle?: boolean;
  canSafeRetreatZeroAp?: boolean;
  currentQuestId: number | null;
  completedQuests: number;
  skippedQuests: number;
  totalQuests: number;
  battleRuns: number;
  message: string;
}

export function chapterPauseActions(workflow: ChapterClearWorkflow) {
  if (workflow.stage !== "paused" || workflow.awaitingManualConfirmation
    || (workflow.mode != null && workflow.mode !== "free" && workflow.mode !== "freeQueue")
    || !workflow.quests.some(q => q.questId === workflow.currentQuestId
      && q.status !== "completed" && q.status !== "skipped")) return [];

  const actions = [{ command: "skip_current_cn_chapter_clear_quest", label: "跳过本关并继续" }];
  if (workflow.canSafeRetreatZeroAp === true) {
    actions.push({ command: "retreat_and_retry_cn_chapter_clear_quest", label: "撤退并重开本关（0 AP）" });
  }
  return actions;
}

export interface ChapterClearStart {
  teamName: string;
  supportPinned?: boolean;
  start: (chapterId: number, allowNaturalAp: boolean) => Promise<ChapterClearWorkflow>;
  startQueue?: (options: {
    allowNaturalAp: boolean;
    chapterIds: number[];
    ignoreLedger?: boolean;
  }) => Promise<ChapterClearWorkflow>;
  startStoryList?: (options?: {
    chapterId?: number;
    chapterName?: string;
    pauseOnSpecialQuests?: boolean;
  }) => Promise<ChapterClearWorkflow>;
  startStoryChapter?: (options: {
    chapterId: number;
    startFromQuestId?: number | null;
    questTeamOverrides?: Record<number, string>;
  }) => Promise<ChapterClearWorkflow>;
}
