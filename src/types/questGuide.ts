export interface QuestBossSummary {
  name: string;
  className: string;
  hpBars: number[];
  traits: string[];
  fromCallDeck: boolean;
}

export interface QuestBattleIntel {
  specialReasons: string[];
  enemyClasses: string[];
  maxBreakBars: number;
  maxEnemyHp: number;
  bosses: QuestBossSummary[];
  restrictions: string[];
  supportOnly: boolean;
  disableContinue: boolean;
  disableCommandSpells: boolean;
  disableMasterSkills: boolean;
  hasFieldGimmick: boolean;
  hasCallDeck: boolean;
  fieldTraits: string[];
  hints: string[];
  phaseSummaries: string[];
}

export interface QuestRow {
  id: number;
  name: string;
  war: string;
  spot: string;
  kind: string;
  ap: number | null;
  openedAt: number;
  closedAt: number;
  runs: number;
  chapterId?: number;
  phaseCount?: number | null;
  rewardCount?: number | null;
  clearDependencies?: number[];
  battleIntel?: QuestBattleIntel | null;
  estimate?: { runs: number; ap: number | null };
  /** Average drops per 100 runs for each item ID. */
  rates: Record<number, number>;
}

export interface QuestGuidePage {
  total: number;
  quests: QuestRow[];
  items: Record<number, string>;
  updated: number;
}

export interface MapSpot {
  id: number;
  name: string;
  aliases?: string[];
  x: number;
  y: number;
  quests: { id: number; name: string; kind: string }[];
}

export interface QuestLocationResult {
  questId: number | null;
  message: string;
  displayedAp: number | null;
}

export interface ChapterMap {
  war: string;
  image: string | null;
  width: number;
  height: number;
  spots: MapSpot[];
}
