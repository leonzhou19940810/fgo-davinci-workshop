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
  group: "part1" | "part15" | "part2" | "ordealCall" | string;
}

export interface ZeroApQueuePreset {
  presetId: string;
  label: string;
  chapterIds: number[];
  totalQuests: number;
  claimedQuests: number;
  chapters: ZeroApQueuePresetChapter[];
}

export type MainStoryEra = "part1" | "part15" | "part2" | "ordealCall";
export type MainStoryRouteMode = "singleMap" | "listOnly" | "manualOnly";

export interface MainStorySummary {
  era: MainStoryEra;
  id: number;
  name: string;
  questCount: number;
  totalAp: number;
  specialCount: number;
  routeMode: MainStoryRouteMode;
  gimmickNote: string;
}

export interface MainStoryCatalog {
  chapters: MainStorySummary[];
  updated: number;
  dataPack: DataPackStatus | null;
}

export interface MainStoryQuest extends ChapterClearQuest {
  ap: number | null;
  specialQuest: boolean;
  manualOnly: boolean;
}

export interface MainStoryPlan {
  chapterId: number;
  chapterName: string;
  era: MainStoryEra;
  routeMode: MainStoryRouteMode;
  gimmickNote: string;
  quests: MainStoryQuest[];
}

export type StoryApPolicy =
  | { kind: "zeroOnly" }
  | { kind: "naturalAp"; maxApPerPhase: number | null; reserve: number };

export interface WaitingApStatus {
  neededAp: number;
  observedAp: number | null;
  wakeAt: number | null;
  reason: string;
}

export interface MainStoryPushOptions {
  allowAppleRecovery?: boolean;
  chapterId: number;
  startFromQuestId?: number | null;
  questTeamOverrides?: Record<number, string>;
  pauseOnSpecialQuests?: boolean;
  storyUniversalAuto?: boolean;
}

export type ChapterClearMode = "free" | "freeQueue" | "storyList" | "storyChapter" | "storyPush";
export type ChapterClearSkipReason =
  | "alreadyClaimed"
  | "claimedLedger"
  | "notZeroAp"
  | "locked"
  | "chapterNotFound"
  | "userStart"
  | "userSkipped";
export type ChapterClearStage = "scanning" | "entering" | "battling" | "verifying" | "waitingAp" | "completed" | "paused" | "stopped" | "interrupted";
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
  dockRevision?: number;
  allowAppleRecovery?: boolean;
  useTeapot?: boolean;
  readonly bondRotation?: {
    readonly enabled: boolean;
    readonly mode: "autofill" | "listed";
    readonly targetBondLevel?: number | null;
    readonly rotations: number;
    readonly advice: Readonly<Record<string, string>>;
    readonly blocked?: string | null;
    readonly needsVerification: boolean;
    readonly canContinueWithoutRotation?: boolean;
  };
  allowNaturalAp?: boolean;
  apPolicy?: StoryApPolicy;
  waitingAp?: WaitingApStatus | null;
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
    catalogAp?: number | null;
    catalogPhases?: number | null;
    specialReason?: string | null;
    assignedTeamName?: string | null;
  }[];
  chapters?: ChapterClearChapterSummary[];
  currentChapterIndex?: number;
  queuedChapterIds?: number[];
  storyChapterCount?: number;
  pausedByActivityEnd?: boolean;
  ignoreLedger?: boolean;
  awaitingManualConfirmation?: boolean;
  pausedInBattle?: boolean;
  canSafeRetreatZeroAp?: boolean;
  canForceEnterUnreadAp?: boolean;
  unreadApPause?: { id: string; questId?: number; title: string; chapterHeader: string; progress: number; total: number };
  canSkipCurrentChapter?: boolean;
  currentQuestId: number | null;
  completedQuests: number;
  skippedQuests: number;
  totalQuests: number;
  battleRuns: number;
  message: string;
}

export function chapterCanResume(workflow: ChapterClearWorkflow) {
  return workflow.stage === "waitingAp" || workflow.stage === "paused" || workflow.stage === "interrupted"
    || (workflow.stage === "stopped" && workflow.bondRotation?.needsVerification === true);
}

export function chapterCanDiscard(workflow: ChapterClearWorkflow) {
  return workflow.stage === "waitingAp" || workflow.stage === "paused" || workflow.stage === "interrupted" || workflow.stage === "stopped"
    || (workflow.stage === "completed" && workflow.bondRotation?.needsVerification === true);
}

export function chapterPauseActions(workflow: ChapterClearWorkflow): {
  command: string; label: string; title?: string; pauseId?: string;
}[] {
  if (workflow.bondRotation?.needsVerification) return [];
  if (workflow.mode === "storyPush" && workflow.stage === "paused"
    && workflow.apPolicy?.kind === "naturalAp" && workflow.canForceEnterUnreadAp === true
    && workflow.unreadApPause?.id && workflow.unreadApPause.questId
    && (workflow.chapterId === 0 || workflow.unreadApPause.questId === workflow.currentQuestId)
    && !workflow.awaitingManualConfirmation && !workflow.pausedInBattle) {
    return [{
      command: "confirm_unread_ap_once", label: "已核对，强制进入本关",
      title: "仅放行当前这一关，仍保留道具消耗与禁石/令咒保护", pauseId: workflow.unreadApPause.id,
    }];
  }
  if (workflow.bondRotation?.canContinueWithoutRotation
    && (workflow.stage === "paused" || workflow.stage === "interrupted")
    && (workflow.mode == null || workflow.mode === "free" || workflow.mode === "freeQueue")) {
    return [{ command: "continue_cn_chapter_clear_without_rotation", label: "不换人继续" }];
  }
  if (workflow.stage !== "paused" || workflow.awaitingManualConfirmation
    || (workflow.mode != null && workflow.mode !== "free" && workflow.mode !== "freeQueue")) return [];
  const currentQuest = workflow.quests.find(q => q.questId === workflow.currentQuestId
    && q.status !== "completed" && q.status !== "skipped");
  if (!currentQuest) return [];

  const actions = [{ command: "skip_current_cn_chapter_clear_quest", label: "跳过本关并继续" }];
  if (workflow.mode === "freeQueue" && workflow.canSkipCurrentChapter === true && !workflow.pausedInBattle) {
    const currentChapterId = currentQuest.chapterId || workflow.chapterId;
    const hasAnotherChapter = workflow.quests.some(q => (q.chapterId || workflow.chapterId) !== currentChapterId
      && q.status !== "completed" && q.status !== "skipped");
    if (hasAnotherChapter || workflow.pausedByActivityEnd === true) {
      actions.push({
        command: "skip_current_cn_chapter_clear_chapter",
        label: hasAnotherChapter ? "跳过本章继续下一章" : "跳过本章剩余关卡",
      });
    }
  }
  if (workflow.canSafeRetreatZeroAp === true) {
    actions.push({ command: "retreat_and_retry_cn_chapter_clear_quest", label: "撤退并重开本关（0 AP）" });
  }
  return actions;
}

export interface ChapterClearStart {
  apRecoveryItems?: import("./project").BattleApRecoveryItem[];
  teamName: string;
  supportPinned?: boolean;
  bondRotationSummary?: Readonly<Pick<import("./project").BondRotationSettings, "enabled" | "autoFill">> | null;
  start: (chapterId: number, options: { allowNaturalAp: boolean; allowAppleRecovery: boolean; useTeapot: boolean }) => Promise<ChapterClearWorkflow>;
  startQueue?: (options: {
    allowNaturalAp: boolean;
    allowAppleRecovery: boolean;
    useTeapot: boolean;
    chapterIds: number[];
    ignoreLedger?: boolean;
  }) => Promise<ChapterClearWorkflow>;
  startStoryPush?: (options: MainStoryPushOptions) => Promise<ChapterClearWorkflow>;
  startStoryList?: (options?: {
    chapterId?: number;
    chapterName?: string;
    pauseOnSpecialQuests?: boolean;
    allowNaturalAp?: boolean;
    allowAppleRecovery?: boolean;
  }) => Promise<ChapterClearWorkflow>;
  startStoryChapter?: (options: {
    chapterId: number;
    queuedChapterIds?: number[];
    pauseOnSpecialQuests?: boolean;
    startFromQuestId?: number | null;
    questTeamOverrides?: Record<number, string>;
    allowNaturalAp?: boolean;
    allowAppleRecovery?: boolean;
  }) => Promise<ChapterClearWorkflow>;
}
