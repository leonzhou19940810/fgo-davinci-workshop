import type { InventoryEnhanceSettings } from "./project";

export interface EmberNeed { cards: number; batches: number; qp: number }

export interface ServantFeed {
  stage: "idle" | "running" | "finished" | "stopped" | "failed" | "needsCheck";
  message: string;
  policy: InventoryEnhanceSettings;
  goal: number;
  batches: number;
  cards: number;
  qp: number;
  /** Same-class or ALL embers, without great successes. Null when nobody can level. */
  needs: { fourStar: EmberNeed; fiveStar: EmberNeed } | null;
  useGrails: boolean;
  grails: number;
  /** At most this much on the way to the goal. Null when no cap is in the way. */
  grailNeeds: { grails: number; coins: number; qp: number } | null;
}
