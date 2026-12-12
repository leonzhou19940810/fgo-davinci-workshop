import type { EmberBatch } from "./emberPlan";
export interface EmberTarget {
  servant: string;
  current: number;
  cap: number;
  remaining: number;
  portrait: number[];
  thumbnail: number[];
  hp?: number | null;
  attack?: number | null;
  serial: string;
}
export interface EmberContinuationDraft { target: EmberTarget; goal: number }
export interface EmberBudget { maxCards: number; maxQp: number }
export interface EmberWorkflow {
  id: string;
  stage: "preparing" | "farming" | "returning" | "preparingBatch" | "awaitingApproval" | "awaitingBond" | "applying" | "readingResult" | "awaitingResources" | "completed" | "stopped" | "failed" | "interrupted";
  target: EmberTarget;
  goal: number;
  questId: number;
  expectedAp: number;
  runs: number;
  completedRuns: number;
  budget: EmberBudget | null;
  batch: EmberBatch | null;
  message: string;
  serial: string | null;
  bondTicket: string | null;
  spentCards: number;
  spentQp: number;
  batches: number;
  batchesSinceFarm: number;
  refillRuns: number;
}
