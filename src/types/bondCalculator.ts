export interface BondOptions {
  presets: { id: string; label: string; baseBond: number; ap: number }[];
  quests: { questId: number; label: string; baseBond: number }[];
  servants: { atlasId: number; collectionNo: number; name: string; rarity: number }[];
}

export interface BondBonuses {
  ceBonusBps: number | null;
  extraBonusBps: number;
  guidanceCount: number | null;
  teapot: boolean;
  startingSupport: boolean | null;
}

export interface BondRequest {
  projectId: string | null;
  baseBond: number;
  bonuses: BondBonuses;
  manual: { atlasId?: number; collectionNo?: number; level: number; points: number | null; bondLimitExtensions: number; frontline: boolean } | null;
}

export interface BondTarget {
  level: number;
  remaining: number;
  runs: number;
  sq: number;
}

export interface BondRow {
  collectionNo: number;
  atlasId: number;
  name: string;
  slot: number | null;
  level: number;
  points: number;
  cap: number;
  capped: boolean;
  estimated: boolean;
  ceBonusBps: number;
  guidanceBps: number;
  positionPct: number;
  perRunBond: number;
  next: BondTarget | null;
  nine: BondTarget;
  ten: BondTarget;
  currentCap: BondTarget;
  fifteen: BondTarget;
  nextSq: BondTarget | null;
  sqToCap: number;
  sqToFifteen: number;
  nearDreamfire: boolean;
  target: BondTarget | null;
}

export interface BondCalculationResult {
  rows: BondRow[];
  hasSnapshot: boolean;
  startingSupport: boolean;
  warnings: string[];
}

export type BondStrategy = "fastestSq" | "closest" | "efficiency";
