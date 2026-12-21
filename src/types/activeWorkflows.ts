import type { BattleMaintenanceSummary } from "./battleMaintenance";
import type { BondWorkflow } from "./bondWorkflow";
import type { ChapterClearWorkflow } from "./chapterClear";
import type { EmberWorkflow } from "./emberWorkflow";
import type { SchedulerDockSummary } from "./scheduler";

export type { SchedulerDockSummary } from "./scheduler";

export interface DismissWorkflowDockItem {
  kind: keyof CnActiveWorkflows;
  token: string;
}

export interface CnActiveWorkflows {
  ember: EmberWorkflow | null;
  bond: BondWorkflow | null;
  maintenance: BattleMaintenanceSummary | null;
  chapterClear: ChapterClearWorkflow | null;
  scheduler?: SchedulerDockSummary | null;
}

export function schedulerToken(scheduler: NonNullable<CnActiveWorkflows["scheduler"]>) {
  return scheduler.dockToken ?? `${scheduler.phase}:${scheduler.message}`;
}

export function dismissibleItems({ ember, bond, maintenance, chapterClear, scheduler }: CnActiveWorkflows) {
  const items: DismissWorkflowDockItem[] = [];
  if (ember && ["completed", "stopped", "failed", "interrupted", "awaitingResources"].includes(ember.stage)) {
    items.push({ kind: "ember", token: ember.id });
  }
  if (bond && (bond.phase === "finished" || bond.phase === "cancelled")) {
    items.push({ kind: "bond", token: bond.id });
  }
  if (maintenance && !maintenance.canRetry && !maintenance.needsVerification
    && (maintenance.phase === "finished" || maintenance.phase === "cancelled")) {
    items.push({ kind: "maintenance", token: maintenance.id });
  }
  if (chapterClear && !chapterClear.bondRotation?.needsVerification
    && (chapterClear.stage === "completed" || chapterClear.stage === "stopped")) {
    items.push({ kind: "chapterClear", token: `${chapterClear.id}:${chapterClear.dockRevision ?? 0}` });
  }
  if (scheduler && (scheduler.phase === "paused" || scheduler.phase === "circuitBroken")) {
    items.push({ kind: "scheduler", token: schedulerToken(scheduler) });
  }
  return items;
}
