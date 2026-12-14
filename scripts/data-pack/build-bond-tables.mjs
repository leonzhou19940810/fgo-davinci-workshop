#!/usr/bin/env node
// node scripts/data-pack/build-bond-tables.mjs <Atlas export directory> [output.json.gz]
// Archive the three input exports together for repeatable, network-free builds.
// Expected paths: CN/nice_servant.json, JP/nice_servant.json, CN/nice_war.json.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";

const [, , root, output = new URL("../../src-tauri/resources/data-pack/bond-tables.json.gz", import.meta.url)] = process.argv;
if (!root) throw new Error("请指定 Atlas Academy 导出目录（含 CN 和 JP 子目录）");
const read = (region, name) => JSON.parse(readFileSync(join(root, region, name + ".json"), "utf8"));
const rows = new Map();
for (const region of ["CN", "JP"]) {
  for (const s of read(region, "nice_servant")) {
    if (rows.has(s.id) || !s.bondGrowth?.length) continue;
    const curve = s.bondGrowth.slice(0, 15);
    if (curve.length === 10) {
      for (const points of [1090000, 1230000, 1360000, 1500000, 1640000]) curve.push(curve.at(-1) + points);
    }
    if (curve.length !== 15 || curve.some((v, i) => !Number.isSafeInteger(v) || v <= (curve[i - 1] ?? 0))) {
      throw new Error("无效羁绊曲线 " + s.id);
    }
    rows.set(s.id, { curve, no: s.collectionNo, rarity: s.rarity });
  }
}
const curves = [], servants = {}, indexes = new Map();
for (const [id, { curve, no, rarity }] of [...rows].sort(([a], [b]) => a - b)) {
  const key = curve.join(",");
  if (!indexes.has(key)) indexes.set(key, curves.push(curve) - 1);
  servants[id] = [indexes.get(key), no, rarity];
}
// nice_war does not always carry phase rewards. These are the reviewed
// exceptions for the CN export. Do not infer high-level tiers from "90" alone.
const special = new Map([
  [94061636, 115], [94061640, 715],
  ...[93040150, 93040151, 93040152, 94095350, 94093250, 94086650, 94090750, 94089650].map(id => [id, 2196]),
  ...[93040101, 93040102, 93040103, 94095301, 93040104, 93040105, 94093201, 94086601,
    94086602, 94090702, 94100502, 94089602, 94095302, 94089601, 94137201].map(id => [id, 2636]),
  ...[94086401, 94093202, 94094401, 94146201, 94141901, 94090701].map(id => [id, 3164]),
  ...[94141903, 94100501, 94137202].map(id => [id, 3797]),
  [94141904, 4557],
]);
const grand = new Map(Object.entries({ "Ⅰ": 3164, "Ⅱ": 3385, "Ⅲ": 3622, "Ⅳ": 3876, "Ⅴ": 4147, "Ⅵ": 4438, "Ⅶ": 4748 }));
function questPoints(q, war) {
  if (special.has(q.id)) return special.get(q.id);
  if (war.name.startsWith("冠位戴冠战")) {
    if (q.name.startsWith("冠位认定战")) return 4147;
    if (q.name.startsWith("冠位解放战")) return 3164;
    if (q.name.startsWith("冠位钻研战")) return grand.get(q.name.trim().at(-1));
  }
  if (q.type !== "free") return;
  if (Number.isSafeInteger(q.bond) && q.bond > 0) return q.bond;
  if (war.id === 401 || [93000009, 93000715].includes(q.id)) return;
  const level = Number(q.recommendLv);
  if (Number.isInteger(level) && level > 0 && level < 90) return level * 10 + 15;
}
const questBond = {};
for (const war of read("CN", "nice_war")) {
  for (const spot of war.spots) {
    for (const q of spot.quests) {
      if (q.releaseConditions?.some(c => c.type === "forceFalse")) continue;
      const bond = questPoints(q, war);
      if (bond) questBond[q.id] = bond;
    }
  }
}
const presets = [
  ["grand-7", "冠位钻研战 Ⅶ（40 AP）", 4748],
  ["grand-6", "冠位钻研战 Ⅵ（40 AP）", 4438],
  ["oc-90ss", "白纸化地球 90★★（40 AP + 1 罐）", 3797],
  ["oc-90s", "白纸化地球 90★（40 AP + 1 罐）", 3164],
  ["oc-90", "白纸化地球常规本（40 AP + 1 罐）", 2636],
  ["event-90pp", "活动 90++（40 AP）", 1318],
  ["event-90p", "活动 90+（40 AP）", 1098],
  ["free-part2", "第二部/奏章常规自由本（21~22 AP）", 855, 21],
].map(([id, label, baseBond, ap = 40]) => ({ id, label, baseBond, ap }));
if (!rows.size || !Object.keys(questBond).length) throw new Error("未读到从者或关卡羁绊，请检查导出字段");
const data = { version: 1, source: "Atlas Academy CN/JP nice_servant + CN nice_war", curves, servants, questBond, presets };
writeFileSync(output, gzipSync(JSON.stringify(data), { level: 9 }));
console.log(`${rows.size} 从者 / ${curves.length} 曲线 / ${Object.keys(questBond).length} 关卡 / ${presets.length} 预设`);
