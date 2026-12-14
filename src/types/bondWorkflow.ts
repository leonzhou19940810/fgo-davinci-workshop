export type BondPhase = "awaitingPreview" | "awaitingApproval" | "submitted" | "opened" | "resuming" | "finished" | "cancelled";
export interface BondQuote {
  servant: string;
  level: number;
  previousCap: number;
  nextCap: number;
  lanterns: number;
  ownedLanterns: number;
  qp: number;
  ownedQp: number;
  portrait: number[];
}
export interface BondWorkflow {
  executing?: boolean;
  id: string;
  phase: BondPhase;
  servant: string;
  level: number;
  completedRuns: number;
  remainingRuns: number | null;
  quote: BondQuote | null;
  message: string;
  route: { questId: number; ap: number; title: string; ember: boolean } | null;
}
