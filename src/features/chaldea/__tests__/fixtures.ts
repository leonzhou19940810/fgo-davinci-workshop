import type { ChaldeaAccountSnapshot, ChaldeaOwnedCard, ChaldeaWorkspace } from "../../../types/chaldeaAccount";

export const card: ChaldeaOwnedCard = {
  instanceId: "9007199254740993", svtId: 103000, kind: "servant", name: "阿尔托莉雅·潘德拉贡", collectionNo: 2,
  inStorage: false, level: 90, exp: null, ascension: 4, skillLevels: [10, 8, null], npLevel: 2,
  grails: 0, hp: null, atk: null, adjustHp: null, adjustAtk: null, status: null, locked: true,
};
export const snapshot: ChaldeaAccountSnapshot = {
  schemaVersion: 1, revision: 1, server: "CN", accountId: "synthetic-test-account-1234",
  master: { name: "模拟御主", level: 150, exp: null, qp: 123456, freeStone: 0, paidStone: null, stone: null, mana: 30, rarePrism: 0, friendCode: null },
  source: { captureId: "synthetic-capture", capturedAt: 1700000000000, syncedAt: 1700003600000 },
  sections: [
    { name: "userSvt", complete: true, presentInLastSync: true, rows: 3, capturedAt: 1700000000000 },
    { name: "userSvtGrand", complete: false, presentInLastSync: false, rows: 0, capturedAt: null },
    { name: "userItem", complete: true, presentInLastSync: false, rows: 2, capturedAt: 1699990000000 },
  ],
  cards: [card, { ...card, instanceId: "9007199254740994", inStorage: true, level: 1 },
    { ...card, instanceId: "ce-1", svtId: 9400010, kind: "craftEssence", name: "迦勒底午餐时光", npLevel: null, ascension: 4 }],
  collections: [{ svtId: 103000, status: null, maxLevel: 90, maxAscension: 4, bondPoints: null, bondLevel: 10, bondLimitExtensions: 0, copiesOwned: 2, copiesObtained: null }],
  appendUnlocks: [], appendLevels: [], coins: [], grandServants: [],
  items: [{ itemId: 6503, name: "英雄之证", quantity: 0 }, { itemId: 6508, name: "凶骨", quantity: null }],
  mysticCodes: [{ instanceId: "mc-1", equipId: 1, level: 10, exp: null }], quests: [], warnings: [],
};
export const idle: ChaldeaWorkspace = { active: false, phase: "idle", message: "", warnings: [], compatibility: null, snapshot: null };
