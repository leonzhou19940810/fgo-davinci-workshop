export interface ActivityQuestTarget {
  questId: number;
  ap: number;
  stormPods: number;
}

export interface ActivityQuest extends ActivityQuestTarget {
  title: string;
  war: string;
  kind: string;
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
