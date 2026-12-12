import type { BondRotationSettings, StormPodRestockSettings } from "./project";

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
  needsVerification: boolean;
  canRetry: boolean;
}
