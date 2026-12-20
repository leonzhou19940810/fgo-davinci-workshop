export interface ActivityQuestTarget {
  questId: number;
  ap: number;
  stormPods: number;
}

export interface ActivityQuest extends ActivityQuestTarget {
  title: string;
  war: string;
  kind: string;
  spot?: string;
  recommendLv?: string | null;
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
