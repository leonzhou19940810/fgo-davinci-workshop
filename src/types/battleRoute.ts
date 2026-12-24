/** One-use route identity; a quotation is distinct from confirmed entry. */
export interface PendingBattleRoute {
  awaitingEntry?: boolean;
  token: string;
  questId: number;
  /** 本次点入原关后刚弹出行动力回复；仅供紧接着的那次战斗使用。 */
  refillDialog?: boolean;
  title: string;
  ap: number;
  ember: boolean;
  activity: { stormPods: number; kind: string } | null;
}
