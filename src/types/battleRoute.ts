/** One-use route identity; a quotation is distinct from confirmed entry. */
export interface PendingBattleRoute {
  awaitingEntry?: boolean;
  token: string;
  questId: number;
  title: string;
  ap: number;
  ember: boolean;
  activity: { stormPods: number; kind: string } | null;
}
