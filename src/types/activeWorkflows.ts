import type { BattleMaintenanceSummary } from "./battleMaintenance";
import type { BondWorkflow } from "./bondWorkflow";
import type { ChapterClearWorkflow } from "./chapterClear";
import type { EmberWorkflow } from "./emberWorkflow";
import type { SchedulerDockSummary } from "./scheduler";

export interface CnActiveWorkflows {
  ember: EmberWorkflow | null;
  bond: BondWorkflow | null;
  maintenance: BattleMaintenanceSummary | null;
  chapterClear: ChapterClearWorkflow | null;
  scheduler?: SchedulerDockSummary | null;
}
