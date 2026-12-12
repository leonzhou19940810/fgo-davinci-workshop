import type { Server } from "./server";

export interface AccountResourceCounts {
  status: "available" | "notSynced" | "serverMismatch";
  server: Server;
  capturedAt: number | null;
  syncedAt: number | null;
  itemsCapturedAt: number | null;
  masterCapturedAt: number | null;
  counts: {
    gold: number | null;
    silver: number | null;
    blue: number | null;
    copper: number | null;
    saintQuartz: number | null;
    stormPods: number | null;
    manaPrisms: number | null;
  };
}
