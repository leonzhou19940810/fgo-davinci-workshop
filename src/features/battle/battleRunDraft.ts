import type {
  ApRecoveryOrder,
  BattleApRecoveryItem,
  BattleApRecoveryLimits,
  BattleRepeatMode,
  Project
} from "../../types/project";
import { MAX_AP_RECOVERY_LIMIT } from "./BattlePage";
import { AP_RECOVERY_OPTIONS, UNLIMITED_AP_RECOVERY_LIMITS } from "./battleRecoveryOptions";

export interface BattleProjectDraft {
  projectId: string;
  repeatMode: BattleRepeatMode;
  repeatCount: number | null;
  apRecoveryItems: BattleApRecoveryItem[];
  apRecoveryOrder: ApRecoveryOrder;
  apRecoveryLimits: BattleApRecoveryLimits;
}

function projectRepeatMode(project: Project | null | undefined): BattleRepeatMode {
  if (project?.repeatMode === "infinite" || project?.repeatMode === "count") {
    return project.repeatMode;
  }
  if (project?.repeatMission) {
    return "infinite";
  }
  return "single";
}

function projectRepeatCount(project: Project | null | undefined): number | null {
  const count = project?.repeatCount;
  return typeof count === "number" && Number.isInteger(count) && count > 0 ? count : null;
}

function orderedApRecoveryItems(project: Project | null | undefined): BattleApRecoveryItem[] {
  const configured = project?.apRecoveryItems ?? [];
  return AP_RECOVERY_OPTIONS.map((option) => option.value).filter((value) =>
    configured.includes(value)
  );
}

function projectApRecoveryLimits(project: Project | null | undefined): BattleApRecoveryLimits {
  const configured = project?.apRecoveryLimits;
  return AP_RECOVERY_OPTIONS.reduce<BattleApRecoveryLimits>(
    (limits, option) => {
      const value = configured?.[option.value];
      limits[option.value] =
        typeof value === "number" && Number.isInteger(value) && value > 0
          ? Math.min(value, MAX_AP_RECOVERY_LIMIT)
          : null;
      return limits;
    },
    { ...UNLIMITED_AP_RECOVERY_LIMITS }
  );
}

export function projectDraftFromProject(project: Project): BattleProjectDraft {
  return {
    projectId: project.id,
    repeatMode: projectRepeatMode(project),
    repeatCount: projectRepeatCount(project),
    apRecoveryItems: orderedApRecoveryItems(project),
    apRecoveryOrder: project.apRecoveryOrder ?? "largeFirst",
    apRecoveryLimits: projectApRecoveryLimits(project),
  };
}

export function applyDraftToProject(
  project: Project,
  draft: BattleProjectDraft
): Project {
  return {
    ...project,
    repeatMission: draft.repeatMode !== "single",
    repeatMode: draft.repeatMode,
    repeatCount: draft.repeatCount,
    apRecoveryItems: draft.apRecoveryItems,
    apRecoveryOrder: draft.apRecoveryOrder,
    apRecoveryLimits: draft.apRecoveryLimits,
  };
}
