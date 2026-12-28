import type { YearReview } from "../../../types/yearReview";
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
export const yearReview: YearReview = {
  year: 2026, years: 10, name: "模拟御主", level: 170, joined: { year: 2016, month: 10, day: 1 }, loginDays: 3001,
  pulls: 2400, fiveStars: 30, luck: { rate: 0.77, grade: "酋长" }, lifePulls: 20100, lifeFiveStars: 201, lifeLuck: { rate: 0.92, grade: "非酋" },
  banners: [{ name: "Ｕ－奥尔加玛丽", pulls: 479, got: 6, portrait: null }, { name: "太公望", pulls: 330, got: 0, portrait: "data:image/png;base64,AAAA" }],
  questsLifetime: false, grandTotal: 1779, grand: [{ label: "剑士", count: 295, portrait: null }, { label: "弓兵", count: 1484, portrait: null }],
  pillarTotal: 701,
  pillars: [["大蛇·冻土", 215], ["Ｍ·光谱", 182], ["类星体·创世记", 130], ["麦哲伦·星路", 116], ["马亚尔·永恒", 57], ["旋涡·剃刀", 1]].map(([name, count]) => ({ name: String(name), count: Number(count) })),
  roster: { owned: 366, fiveStars: 116, level120: 12, level100: 18, bond10: 90, bond15: 9 },
  capturedAt: Date.UTC(2026, 11, 27, 16, 30),
};
