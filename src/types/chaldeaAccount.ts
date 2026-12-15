import type { Server } from "./server";

export interface ChaldeaPreflight {
  serial: string;
  packageName: string;
  androidApiLevel: number | null;
  reqableInstalled: boolean;
  reqableVersion: string | null;
  rootAlreadyAvailable: boolean;
  certificateInstalled: boolean | null;
  apiAuthorization: string;
  warnings: string[];
}

export interface ChaldeaMaster {
  costMax?: number | null;
  name: string | null;
  level: number | null;
  exp: number | null;
  qp: number | null;
  freeStone: number | null;
  paidStone: number | null;
  stone: number | null;
  mana: number | null;
  rarePrism: number | null;
  friendCode: string | null;
}

export interface ChaldeaOwnedCard {
  instanceId: string;
  svtId: number;
  kind: "servant" | "craftEssence" | "ember" | "statusUp" | "unknown";
  name: string | null;
  collectionNo: number | null;
  inStorage: boolean;
  level: number | null;
  exp: number | null;
  ascension: number | null;
  skillLevels: (number | null)[];
  npLevel: number | null;
  grails: number | null;
  hp: number | null;
  atk: number | null;
  adjustHp: number | null;
  adjustAtk: number | null;
  status: number | null;
  locked: boolean | null;
}

export interface ChaldeaCollection {
  svtId: number;
  status: number | null;
  maxLevel: number | null;
  maxAscension: number | null;
  bondPoints: number | null;
  bondLevel: number | null;
  bondLimitExtensions: number | null;
  copiesOwned: number | null;
  copiesObtained: number | null;
}

export interface ChaldeaGrandEquipment {
  instanceId: string | null;
  svtId: number | null;
  level: number | null;
  limitCount: number | null;
}

export interface ChaldeaGrandServant {
  graphId: number;
  instanceId: string | null;
  svtId: number | null;
  level: number | null;
  exp: number | null;
  ascension: number | null;
  skillLevels: (number | null)[];
  npLevel: number | null;
  hp: number | null;
  atk: number | null;
  equipment: (ChaldeaGrandEquipment | null)[];
  grandSvt: number | null;
}

export interface ChaldeaAccountSnapshot {
  schemaVersion: number;
  revision: number;
  server: Server;
  accountId: string;
  master: ChaldeaMaster;
  source: { captureId: string; capturedAt: number; capturedAtTrusted?: boolean; syncedAt: number };
  sections: { name: string; complete: boolean; presentInLastSync: boolean; rows: number; capturedAt: number | null; completeCapturedAt?: number | null; trustedTimestamp?: boolean }[];
  cards: ChaldeaOwnedCard[];
  collections: ChaldeaCollection[];
  appendUnlocks: { svtId: number; unlockedSlots: number[] | null }[];
  appendLevels: { instanceId: string; slots: number[] | null; levels: number[] | null }[];
  coins: { svtId: number; quantity: number | null }[];
  grandServants: ChaldeaGrandServant[];
  items: { itemId: number; name: string | null; quantity: number | null }[];
  mysticCodes: { instanceId: string; equipId: number; level: number | null; exp: number | null }[];
  quests: { questId: number; phase: number | null; clearCount: number | null; challengeCount: number | null; status: number | null }[];
  warnings: string[];
}

export interface ChaldeaWorkspace {
  active: boolean;
  phase: "idle" | "checking" | "setupRequired" | "configuring" | "waiting" | "synced" | "error" | "stopping";
  message: string;
  warnings: string[];
  compatibility: ChaldeaPreflight | null;
  snapshot: ChaldeaAccountSnapshot | null;
}
