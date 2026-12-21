export type SchedulerPhase = "stopped" | "running" | "sleeping" | "paused" | "circuitBroken";
export type ResumePolicy = "restart" | "manual";
export type TaskStatus = "idle" | "ready" | "running" | "waiting" | "completed" | "disabledByBreaker";
export type ScheduledTaskKind =
  | "terminalHudCheck"
  | "stormPodClear"
  | "storyPush"
  | "naturalApFarm"
  | "zeroApChapterClear"
  | "dailyFriendSummon";

export interface SchedulerTaskConfig {
  projectId?: string | null;
  questId?: number | null;
  questLabel?: string | null;
  /** P20 activity entry cost per run. Zero is a free entry, absent means a chapter quest. */
  activityStormPods?: number | null;
  chapterId?: number | null;
  chapterIds?: number[] | null;
  chapterLabel?: string | null;
  chapterClearMode?: string | null;
  ignoreLedger?: boolean;
  startFromQuestId?: number | null;
  pauseOnSpecialQuests?: boolean | null;
  storyUniversalAuto?: boolean;
  apCost: number;
  apReserve: number;
  minApToStart: number;
  minStormPods: number;
  maxRunsPerCycle: number;
  intervalMinutes: number;
}

export interface ScheduledTaskEntry {
  id: string;
  kind: ScheduledTaskKind;
  title: string;
  description: string;
  enabled: boolean;
  priority: number;
  resumePolicy: ResumePolicy;
  config: SchedulerTaskConfig;
  status: TaskStatus;
  nextRunAt?: number | null;
  lastRunAt?: number | null;
  lastMessage: string;
  consecutiveFailures: number;
  totalRuns: number;
  manualRunRequested: boolean;
  activeWorkflowId?: string | null;
}

export interface TerminalHudSnapshot {
  serial?: string | null;
  selectionRevision?: number | null;
  capturedAt: number;
  onTerminal: boolean;
  apCurrent: number | null;
  apMax: number | null;
  stormPods: number | null;
  stormPodsMax: number | null;
  stormPodsSlotState?: "present" | "absent" | "unknown";
  masterLevel: number | null;
  masterLevelCap: number | null;
  estimatedApFullAt: number | null;
  evidence: string;
}

export interface SchedulerPolicy {
  allowApRecovery: boolean;
  allowTeapot: boolean;
  allowCommandSpellRevive: boolean;
  maxConsecutiveTaskFailures: number;
  maxConsecutiveGlobalFailures: number;
  webhookUrl?: string | null;
}

export interface SchedulerLogEntry {
  timestamp: number;
  level: "info" | "warn" | "error" | string;
  taskId?: string | null;
  message: string;
}

export interface SchedulerState {
  stateRevision: number;
  phase: SchedulerPhase;
  activeTaskId?: string | null;
  nextWakeAt?: number | null;
  message: string;
  consecutiveGlobalFailures: number;
  policy: SchedulerPolicy;
  hud?: TerminalHudSnapshot | null;
  tasks: ScheduledTaskEntry[];
  logs: SchedulerLogEntry[];
  serial?: string | null;
}

export interface SchedulerDockSummary {
  dockToken?: string;
  phase: SchedulerPhase;
  activeTaskTitle?: string | null;
  nextWakeAt?: number | null;
  apCurrent?: number | null;
  apMax?: number | null;
  stormPods?: number | null;
  stormPodsMax?: number | null;
  message: string;
}

export interface SchedulerTaskPatch {
  taskId: string;
  enabled?: boolean;
  priority?: number;
  resetBreaker?: boolean;
  config?: SchedulerTaskConfig;
}

export interface SchedulerPolicyPatch {
  allowTeapot?: boolean;
  maxConsecutiveTaskFailures?: number;
  maxConsecutiveGlobalFailures?: number;
  webhookUrl?: string;
}
