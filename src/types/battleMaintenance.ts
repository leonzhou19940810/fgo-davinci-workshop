import type { AutoDreamfireSettings, BondRotationSettings, StormPodRestockSettings } from "./project";

export interface DreamfireReceipt {
  autoPolicy?: AutoDreamfireSettings | null;
  servantId?: number | null;
  priorUsedForServant?: number;
  priorUsedInTask?: number;
  autoSubmitted?: boolean;
}

export interface RotationCandidate {
  servantId: number;
  name: string;
  className: string;
  bondLevel: number | null;
  bondCap: number | null;
  owned: boolean | null;
}

export interface BattleMaintenanceSettings {
  restock: StormPodRestockSettings;
  rotation: BondRotationSettings;
  autoDreamfire: AutoDreamfireSettings;
  recommendationBaseBond: number;
  rotationOptions: {
    slots: { slotId: string; slotIndex: number; servantId: number | null; name: string; lockedReason: string | null }[];
    candidates: RotationCandidate[];
    snapshotCapturedAt: number | null;
    warning: string | null;
  };
}

export interface BattleMaintenanceSummary {
  id: string;
  phase: "running" | "restockPending" | "submitted" | "returning" | "paused" | "finished" | "cancelled";
  message: string;
  completedRuns: number;
  remainingRuns: number | null;
  purchased: number;
  manaPrismsSpent: number;
  purchaseLimit: number;
  manaPrismLimit: number;
  rotations: number;
  rotationAdvice?: Record<string, string>;
  dreamfiresUsed: number;
  dreamfireLimit: number;
  needsVerification: boolean;
  canRetry: boolean;
}
