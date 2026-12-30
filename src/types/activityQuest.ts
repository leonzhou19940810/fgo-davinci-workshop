export interface ActivityQuestTarget {
  questId: number;
  ap: number;
  stormPods: number;
  /** 选的是国服自由本时为 true；戴冠战 / 柱子战不写此字段。 */
  freeQuest?: boolean;
}

export interface ActivityQuest extends ActivityQuestTarget {
  title: string;
  war: string;
  kind: string;
  spot?: string;
  recommendLv?: string | null;
}

/** `search_cn_free_quests` 的结果：quests 最多 40 条，total 是全部命中数。 */
export interface FreeQuestSearchResult {
  total: number;
  /** 命中但每场还要消耗风暴罐、不能在这里选的关卡数。 */
  podQuests: number;
  quests: ActivityQuest[];
}

export interface ActivityQuestQuote {
  questId: number;
  title: string;
  war: string;
  ap: number;
  stormPods: number;
  confirmationRequired: boolean;
  message: string;
}

export interface ActivityQuestRollover {
  expiredTitle: string;
  successor: ActivityQuest;
  message: string;
}

export function activityGroup(q: ActivityQuest) {
  return q.kind === "raid" && q.spot ? [q.war, q.spot].join(" · ") : q.war;
}
