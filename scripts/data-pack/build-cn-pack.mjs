#!/usr/bin/env node
/**
 * Offline builder for the CN unified data pack
 * (Atlas Academy CN + JP phase battle intel + Chaldea domusAurea + curated factual aliases).
 *
 * Outputs:
 *   - cn-v1.json.gz  (gzipped Guide v5 JSON)
 *   - manifest.json  (schemaVersion, dataVersion, sha256, source attributions, counts)
 *
 * Designed for CI / offline packaging so end-user desktops never hammer raw upstream APIs
 * or scrape wiki pages at runtime.
 */
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

export const ATLAS_CN_WAR_URL = "https://api.atlasacademy.io/export/CN/nice_war.json";
export const ATLAS_CN_ITEM_URL = "https://api.atlasacademy.io/export/CN/nice_item.json";
export const ATLAS_CN_SVT_URL = "https://api.atlasacademy.io/export/CN/basic_svt.json";
export const ATLAS_NICE_QUEST_BASE = "https://api.atlasacademy.io/nice";
export const CHALDEA_DOMUS_URL =
  "https://raw.githubusercontent.com/chaldea-center/chaldea-data/main/wiki/domusAurea.json";

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_ALIASES_PATH = path.join(SCRIPT_DIR, "cn-aliases.json");

const MAIN_INTERLUDE_INTEL_SPECS = new Map([
  [8354, { includeEvent: true }],
  [9088, { includeEvent: true }],
  [9135, { includeEvent: false }],
  [9136, { includeEvent: false }],
  [9145, { includeEvent: false }],
  [9189, { includeEvent: true }],
]);

const SPECIAL_TITLE_RE = /攻略战|决战|强敌|高难|终战|魔神柱|空想树|异星|ORT/i;
const KANA_RE = /[\u3040-\u30ff]/;

export const CLASS_CN = {
  saber: "剑",
  archer: "弓",
  lancer: "枪",
  rider: "骑",
  caster: "术",
  assassin: "暗",
  berserker: "狂",
  shielder: "盾",
  ruler: "裁",
  avenger: "仇",
  moonCancer: "月",
  alterEgo: "丑",
  foreigner: "降",
  pretender: "伪",
  beast: "兽",
  beastI: "兽Ⅰ",
  beastII: "兽Ⅱ",
  beastIIIR: "兽Ⅲ/R",
  beastIIIL: "兽Ⅲ/L",
  beastIV: "兽Ⅳ",
  beastEresh: "兽",
  unBeast: "兽",
  grandGraph: "冠",
  unknown: "特殊",
};

const FIELD_TRAIT_CN = {
  fieldSunlight: "阳光照射",
  fieldShore: "水边",
  fieldCity: "都市",
  fieldForest: "森林",
  fieldBurning: "燃烧",
  fieldDarkness: "暗黑",
  fieldAir: "空中",
  fieldNight: "夜间",
  fieldUnderground: "地下",
  fieldImaginarySpace: "虚数空间",
  fieldVoidSpace: "虚数空间",
  fieldSnow: "雪原",
  fieldDesert: "沙漠",
  fieldShadow: "影之国",
};

// Ordered by tactical value for FGO special-attack team selection.
const ENEMY_TRAIT_PRIORITY = [
  ["divine", "神性"],
  ["dragon", "龙"],
  ["demonic", "魔性"],
  ["demonicBeast", "魔兽"],
  ["wildbeast", "猛兽"],
  ["superGiant", "超巨大"],
  ["giant", "巨大"],
  ["threatToHumanity", "人类威胁"],
  ["king", "王"],
  ["undead", "死灵"],
  ["mechanical", "机械"],
  ["fairy", "妖精"],
  ["roman", "罗马"],
  ["arthur", "亚瑟"],
  ["genderMale", "男性"],
  ["genderFemale", "女性"],
  ["attributeSky", "天"],
  ["attributeEarth", "地"],
  ["attributeHuman", "人"],
  ["attributeStar", "星"],
  ["attributeBeast", "兽"],
  ["alignmentChaotic", "混沌"],
  ["alignmentEvil", "恶"],
  ["alignmentGood", "善"],
  ["alignmentLawful", "秩序"],
  ["servant", "从者"],
];

export function activityKind(warName, quest) {
  if (
    typeof warName === "string" &&
    warName.startsWith("冠位戴冠战") &&
    typeof quest.name === "string" &&
    quest.name.startsWith("冠位钻研战")
  ) {
    return "grand";
  }
  const flags = Array.isArray(quest.flags) ? quest.flags : [];
  if (flags.includes("raid") && quest.afterClear === "repeatLast") {
    return "raid";
  }
  return quest.type || "";
}

function parseRecommendLv(raw) {
  if (typeof raw === "number" && Number.isFinite(raw) && raw > 0) {
    return Math.round(raw);
  }
  if (typeof raw === "string") {
    const match = raw.match(/\d+/);
    if (match) {
      const value = Number.parseInt(match[0], 10);
      if (Number.isFinite(value) && value > 0) return value;
    }
  }
  return null;
}

function pushUnique(list, value) {
  if (value && !list.includes(value)) {
    list.push(value);
  }
}

function cleanHintMessage(raw) {
  if (typeof raw !== "string") return "";
  const compact = raw
    .replace(/\r/g, "")
    .replace(/\u3000/g, " ")
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .join(" ");
  if (compact.length <= 260) return compact;
  return `${compact.slice(0, 259)}…`;
}

function resolveEnemyName(enemy, svtNames) {
  const rawName = typeof enemy?.name === "string" ? enemy.name.trim() : "";
  const svtId = enemy?.svt?.id;
  const cnSvt = typeof svtId === "number" && svtNames ? svtNames.get(svtId) : null;
  if (cnSvt) {
    if (!rawName || KANA_RE.test(rawName)) {
      return cnSvt;
    }
    if (rawName !== cnSvt && !rawName.includes(cnSvt)) {
      return `${rawName}（${cnSvt}）`;
    }
    return rawName;
  }
  if (rawName) return rawName;
  const svtName = typeof enemy?.svt?.name === "string" ? enemy.svt.name.trim() : "";
  return svtName || "未知敌人";
}

function extractEnemyTraits(enemy) {
  const rawSet = new Set();
  for (const t of enemy?.traits || []) {
    if (typeof t?.name === "string") rawSet.add(t.name);
  }
  for (const t of enemy?.svt?.traits || []) {
    if (typeof t?.name === "string") rawSet.add(t.name);
  }
  const picked = [];
  for (const [key, label] of ENEMY_TRAIT_PRIORITY) {
    if (rawSet.has(key)) {
      pushUnique(picked, label);
      if (picked.length >= 6) break;
    }
  }
  return picked;
}

/**
 * Pure extractor: merges CN phase payloads (authoritative CN restrictions/flags/hints/fieldAis)
 * with same-ID JP phase payloads (complete enemy waves, classes, Break HP bars, traits, call deck).
 */
export function extractQuestBattleIntel({
  questName = "",
  recommendLv = null,
  cnPhases = [],
  jpPhases = [],
  svtNames = null,
}) {
  const enemyClasses = [];
  const restrictions = [];
  const fieldTraits = [];
  const hints = [];
  const phaseSummaries = [];
  const bossCandidates = [];

  let maxBreakBars = 0;
  let maxEnemyHp = 0;
  let maxSingleBarHp = 0;
  let supportOnly = false;
  let disableContinue = false;
  let disableCommandSpells = false;
  let disableMasterSkills = false;
  let hasFieldGimmick = false;
  let hasCallDeck = false;
  let sawAnyData = false;

  const inspectFlagsAndMeta = (phaseDoc, isCn) => {
    if (!phaseDoc || typeof phaseDoc !== "object") return;
    sawAnyData = true;
    const flags = Array.isArray(phaseDoc.flags) ? phaseDoc.flags : [];
    if (
      flags.includes("supportOnlyForceBattle") ||
      flags.includes("onlyUseQuestSupport") ||
      phaseDoc.isNpcOnly === true
    ) {
      supportOnly = true;
    }
    if (flags.includes("noContinue")) {
      disableContinue = true;
    }
    if (flags.includes("disableCommandSpeel") || flags.includes("disableCommandSpell")) {
      disableCommandSpells = true;
    }
    if (flags.includes("disableMasterSkill") || flags.includes("hideMaster")) {
      disableMasterSkills = true;
    }
    if (isCn) {
      for (const item of phaseDoc.restrictions || []) {
        const msg =
          (typeof item?.noticeMessage === "string" && item.noticeMessage.trim()) ||
          (typeof item?.restriction?.name === "string" && item.restriction.name.trim()) ||
          "";
        if (msg && msg !== "0") {
          pushUnique(restrictions, msg);
        }
      }
      for (const h of phaseDoc.hints || []) {
        const msg = cleanHintMessage(h?.message);
        if (msg && hints.length < 2) {
          pushUnique(hints, msg);
        }
      }
    }
    for (const ind of phaseDoc.individuality || []) {
      const label = FIELD_TRAIT_CN[ind?.name];
      if (label) pushUnique(fieldTraits, label);
    }
    for (const st of phaseDoc.stages || []) {
      if (Array.isArray(st?.fieldAis) && st.fieldAis.length > 0) {
        hasFieldGimmick = true;
      }
      if (Array.isArray(st?.call) && st.call.length > 0) {
        hasCallDeck = true;
      }
    }
  };

  for (const cn of cnPhases) inspectFlagsAndMeta(cn, true);
  for (const jp of jpPhases) inspectFlagsAndMeta(jp, false);

  // Fallback restrictions from JP only when CN had no restriction payload at all.
  if (restrictions.length === 0) {
    for (const jp of jpPhases) {
      for (const item of jp?.restrictions || []) {
        const msg =
          (typeof item?.noticeMessage === "string" && item.noticeMessage.trim()) ||
          (typeof item?.restriction?.name === "string" && item.restriction.name.trim()) ||
          "";
        if (msg && msg !== "0") pushUnique(restrictions, msg);
      }
    }
  }

  // Prefer JP stages for enemy composition (CN Atlas exports omit enemy decks); fall back to CN if JP missing.
  const stageSources = jpPhases.length > 0 ? jpPhases : cnPhases;
  const multiPhase = stageSources.filter((p) => Array.isArray(p?.stages) && p.stages.length > 0).length > 1;

  for (const phaseDoc of stageSources) {
    const stages = Array.isArray(phaseDoc?.stages) ? phaseDoc.stages : [];
    if (stages.length === 0) continue;

    const phaseClasses = [];
    let phaseMaxBars = 0;
    let phaseEnemyWaves = 0;

    for (const stage of stages) {
      const enemies = Array.isArray(stage?.enemies) ? stage.enemies : [];
      if (enemies.length > 0) phaseEnemyWaves += 1;

      /** @type {Map<number, any[]>} */
      const shiftQueues = new Map();
      for (const e of enemies) {
        if (e?.deck === "shift" && typeof e.npcId === "number") {
          let q = shiftQueues.get(e.npcId);
          if (!q) {
            q = [];
            shiftQueues.set(e.npcId, q);
          }
          q.push(e);
        }
      }

      for (const e of enemies) {
        if (e?.deck !== "enemy" && e?.deck !== "call") continue;
        const fromCallDeck = e.deck === "call";
        if (fromCallDeck) hasCallDeck = true;

        const baseHp = typeof e.hp === "number" && e.hp > 0 ? Math.round(e.hp) : 0;
        const hpBars = baseHp > 0 ? [baseHp] : [];
        const shiftIds = Array.isArray(e?.enemyScript?.shift) ? e.enemyScript.shift : [];
        for (const shiftId of shiftIds) {
          const queue = shiftQueues.get(shiftId);
          const shifted = queue && queue.length > 0 ? queue.shift() : null;
          if (shifted && typeof shifted.hp === "number" && shifted.hp > 0) {
            hpBars.push(Math.round(shifted.hp));
          }
        }
        const barsCount = hpBars.length;
        const totalHp = hpBars.reduce((acc, v) => acc + v, 0);
        const topBar = hpBars.reduce((acc, v) => Math.max(acc, v), 0);

        if (barsCount > maxBreakBars) maxBreakBars = barsCount;
        if (barsCount > phaseMaxBars) phaseMaxBars = barsCount;
        if (totalHp > maxEnemyHp) maxEnemyHp = totalHp;
        if (topBar > maxSingleBarHp) maxSingleBarHp = topBar;

        const rawClass = e?.svt?.className || e?.className || "";
        const cnClass = CLASS_CN[rawClass] || "";
        if (cnClass) {
          pushUnique(enemyClasses, cnClass);
          pushUnique(phaseClasses, cnClass);
        }

        const isNotable =
          barsCount >= 2 ||
          e?.roleType === "danger" ||
          (e?.roleType === "servant" && totalHp >= 60_000) ||
          totalHp >= 120_000 ||
          (fromCallDeck && (barsCount >= 2 || totalHp >= 100_000));
        if (isNotable && hpBars.length > 0) {
          bossCandidates.push({
            name: resolveEnemyName(e, svtNames),
            className: cnClass || "特殊",
            hpBars,
            traits: extractEnemyTraits(e),
            fromCallDeck,
            totalHp,
          });
        }
      }
    }

    if (phaseEnemyWaves > 0 && phaseSummaries.length < 4) {
      const parts = [];
      if (multiPhase && typeof phaseDoc.phase === "number") {
        parts.push(`阶段${phaseDoc.phase}`);
      }
      parts.push(`${phaseEnemyWaves}波`);
      if (phaseClasses.length > 0) {
        parts.push(phaseClasses.slice(0, 4).join("/"));
      }
      if (phaseMaxBars >= 2) {
        parts.push(`Break ${phaseMaxBars}管`);
      }
      pushUnique(phaseSummaries, parts.join(" · "));
    }
  }

  if (!sawAnyData) return null;

  bossCandidates.sort((a, b) => {
    if (b.hpBars.length !== a.hpBars.length) return b.hpBars.length - a.hpBars.length;
    if (b.totalHp !== a.totalHp) return b.totalHp - a.totalHp;
    return a.name.localeCompare(b.name);
  });
  const bosses = [];
  const bossKeys = new Set();
  for (const item of bossCandidates) {
    const key = `${item.name}|${item.className}|${item.hpBars.join("/")}|${item.fromCallDeck}`;
    if (bossKeys.has(key)) continue;
    bossKeys.add(key);
    bosses.push({
      name: item.name,
      className: item.className,
      hpBars: item.hpBars,
      traits: item.traits,
      fromCallDeck: item.fromCallDeck,
    });
    if (bosses.length >= 4) break;
  }

  const specialReasons = [];
  const recLv = typeof recommendLv === "number" ? recommendLv : 0;
  if (/高难/.test(questName)) pushUnique(specialReasons, "高难度关卡");
  if (disableContinue) pushUnique(specialReasons, "不可续关");
  if (maxBreakBars >= 3) {
    pushUnique(specialReasons, `Break ${maxBreakBars}管`);
  } else if (maxBreakBars === 2 && maxEnemyHp >= 300_000) {
    pushUnique(specialReasons, "Break 2管强敌");
  }
  if (maxEnemyHp >= 450_000 || maxSingleBarHp >= 250_000) {
    pushUnique(specialReasons, "超高血量 Boss");
  }
  if (supportOnly && (maxBreakBars >= 2 || disableCommandSpells || maxEnemyHp >= 200_000)) {
    pushUnique(specialReasons, "固定助战强敌");
  }
  if ((disableCommandSpells || disableMasterSkills) && (maxBreakBars >= 2 || maxEnemyHp >= 150_000)) {
    pushUnique(specialReasons, "禁用令咒/御主技能");
  }
  if (restrictions.length > 0 && (maxBreakBars >= 2 || maxEnemyHp >= 150_000 || recLv >= 85)) {
    pushUnique(specialReasons, "编队限制");
  }
  if (specialReasons.length === 0 && (recLv >= 90 || /攻略战|决战|强敌|终战|魔神柱/.test(questName))) {
    pushUnique(specialReasons, "高难/关键战");
  }

  const hasContent =
    specialReasons.length > 0 ||
    enemyClasses.length > 0 ||
    bosses.length > 0 ||
    restrictions.length > 0 ||
    fieldTraits.length > 0 ||
    hints.length > 0 ||
    phaseSummaries.length > 0;
  if (!hasContent) return null;

  return {
    specialReasons,
    enemyClasses,
    maxBreakBars,
    maxEnemyHp,
    bosses,
    restrictions,
    supportOnly,
    disableContinue,
    disableCommandSpells,
    disableMasterSkills,
    hasFieldGimmick,
    hasCallDeck,
    fieldTraits,
    hints,
    phaseSummaries,
  };
}

export function isForceFalseQuest(quest) {
  return Array.isArray(quest?.releaseConditions) && quest.releaseConditions.some((c) => c?.type === "forceFalse");
}

/**
 * Selects high-value battle quests to pre-bundle offline battle intel for:
 *   1. All 6 permanent Main Interludes (all battle story/event quests)
 *   2. Currently open High-Difficulty / noContinue / Grand Duel quests
 *   3. Main story (<1000) high-level / Boss quests (Lv >= 80, noContinue, or boss keywords)
 */
export function selectIntelTargetQuests(wars, nowSec = Math.floor(Date.now() / 1000)) {
  /** @type {Map<number, { id: number, name: string, phases: number[] }>} */
  const targets = new Map();

  for (const war of wars || []) {
    const warId = war.id ?? 0;
    const miSpec = MAIN_INTERLUDE_INTEL_SPECS.get(warId);
    for (const spot of war.spots || []) {
      for (const q of spot.quests || []) {
        if (isForceFalseQuest(q)) continue;
        const phases = Array.isArray(q.phases) ? q.phases : [];
        const phasesNoBattle = new Set(Array.isArray(q.phasesNoBattle) ? q.phasesNoBattle : []);
        const phasesWithEnemies = Array.isArray(q.phasesWithEnemies) ? q.phasesWithEnemies : null;
        const flags = Array.isArray(q.flags) ? q.flags : [];
        const noBattle =
          flags.includes("noBattle") ||
          (phases.length > 0 &&
            phasesWithEnemies !== null &&
            phasesWithEnemies.length === 0 &&
            phasesNoBattle.size >= phases.length);
        if (noBattle) continue;

        const clearDeps = (q.releaseConditions || [])
          .filter((c) => c.type === "questClear")
          .map((c) => c.targetId);
        if (clearDeps.includes(q.id)) continue;

        const kind = activityKind(war.name ?? "", q);
        const name = q.name ?? "";
        const recLv = parseRecommendLv(q.recommendLv) ?? 0;
        const isOpen = (q.closedAt ?? 0) <= 0 || q.closedAt > nowSec;
        const noContinue = flags.includes("noContinue");

        const inMainInterlude =
          miSpec != null &&
          (q.consumeType !== "ap" || (q.consume ?? 0) < 999) &&
          (kind === "main" || (miSpec.includeEvent && kind === "event"));
        const inOpenChallengeOrGrand =
          isOpen && (/高难/.test(name) || noContinue || kind === "grand");
        const inMainStoryBoss =
          warId > 0 &&
          warId < 1000 &&
          kind === "main" &&
          (recLv >= 80 || noContinue || SPECIAL_TITLE_RE.test(name));

        if (!inMainInterlude && !inOpenChallengeOrGrand && !inMainStoryBoss) continue;

        const battlePhases =
          phasesWithEnemies && phasesWithEnemies.length > 0
            ? phasesWithEnemies
            : phases.filter((p) => !phasesNoBattle.has(p));
        const finalPhases = battlePhases.length > 0 ? battlePhases : phases.length > 0 ? [phases[0]] : [1];

        if (!targets.has(q.id)) {
          targets.set(q.id, { id: q.id, name, recommendLv: recLv || null, phases: finalPhases });
        }
      }
    }
  }

  return [...targets.values()];
}

export function buildCnGuide({
  wars,
  items,
  domus,
  chapterAliases = {},
  battleIntelByQuest = {},
}) {
  if (!Array.isArray(wars) || !Array.isArray(items) || !domus?.newData) {
    throw new Error("Invalid upstream payload: wars, items, and domus.newData are required");
  }
  const data = domus.newData;
  const questIds = Array.isArray(data.questIds) ? data.questIds : [];
  const runsList = Array.isArray(data.runs) ? data.runs : [];
  const itemIds = Array.isArray(data.itemIds) ? data.itemIds : [];
  if (questIds.length !== runsList.length) {
    throw new Error("掉落样本数与关卡表不一致");
  }

  /** @type {Map<number, Record<number, number>>} */
  const samples = new Map();
  const sparse = data.sparseMatrix || {};
  for (const [iKey, values] of Object.entries(sparse)) {
    const itemId = itemIds[Number(iKey)];
    if (itemId == null) throw new Error(`掉落表的素材索引无效: ${iKey}`);
    for (const [qKey, rate] of Object.entries(values || {})) {
      const questId = questIds[Number(qKey)];
      if (questId == null) throw new Error(`掉落表的关卡索引无效: ${qKey}`);
      if (typeof rate === "number" && rate > 0) {
        let bucket = samples.get(questId);
        if (!bucket) {
          bucket = {};
          samples.set(questId, bucket);
        }
        bucket[itemId] = rate;
      }
    }
  }

  const runCounts = new Map();
  for (let i = 0; i < questIds.length; i += 1) {
    runCounts.set(questIds[i], runsList[i]);
  }

  const intelLookup =
    battleIntelByQuest instanceof Map
      ? battleIntelByQuest
      : new Map(
          Object.entries(battleIntelByQuest || {}).map(([k, v]) => [Number(k), v]),
        );

  const quests = [];
  const maps = [];

  for (const war of wars) {
    const byMap = new Map();
    for (const spot of war.spots || []) {
      const spotQuests = (spot.quests || []).filter((q) => !isForceFalseQuest(q));
      if (spotQuests.length > 0) {
        const mapId = spot.mapId ?? 0;
        let list = byMap.get(mapId);
        if (!list) {
          list = [];
          byMap.set(mapId, list);
        }
        list.push({
          id: spot.id ?? 0,
          name: spot.name ?? "",
          aliases: (spot.spotAdds || [])
            .filter((a) => a.overrideType === "name" && a.targetText)
            .map((a) => a.targetText),
          x: spot.x ?? 0,
          y: spot.y ?? 0,
          quests: spotQuests.map((q) => ({
            id: q.id,
            name: q.name ?? "",
            kind: activityKind(war.name ?? "", q),
          })),
        });
      }

      for (const q of spotQuests) {
        const kind = activityKind(war.name ?? "", q);
        const phases = Array.isArray(q.phases) ? q.phases : [];
        const phasesNoBattle = Array.isArray(q.phasesNoBattle) ? q.phasesNoBattle : [];
        const phasesWithEnemies = Array.isArray(q.phasesWithEnemies) ? q.phasesWithEnemies : null;
        const flags = Array.isArray(q.flags) ? q.flags : [];
        const rewardSum = (q.gifts || [])
          .filter((g) => g.type === "item" && g.objectId === 2)
          .reduce((acc, g) => acc + (Number(g.num) || 0), 0);
        const stormPods = (q.consumeItem || [])
          .filter((c) => c.item?.id === 49)
          .reduce((acc, c) => acc + (Number(c.amount) || 0), 0);
        const noBattle =
          flags.includes("noBattle") ||
          (phases.length > 0 &&
            phasesWithEnemies !== null &&
            phasesWithEnemies.length === 0 &&
            phasesNoBattle.length >= phases.length);
        const rates = samples.get(q.id) || {};
        samples.delete(q.id);
        const battleIntel = intelLookup.get(q.id) ?? null;

        const row = {
          clearDependencies: (q.releaseConditions || [])
            .filter((c) => c.type === "questClear")
            .map((c) => c.targetId),
          chapterId: war.id ?? 0,
          phaseCount: phases.length > 0 ? phases.length : null,
          rewardCount: rewardSum > 0 ? rewardSum : null,
          id: q.id,
          name: q.name ?? "",
          war: war.name ?? "",
          spot: spot.name ?? "",
          kind,
          ap: q.consumeType === "ap" || q.consumeType === "apAndItem" ? q.consume : null,
          stormPods,
          openedAt: q.openedAt ?? 0,
          closedAt: q.closedAt ?? 0,
          runs: runCounts.get(q.id) ?? 0,
          rates,
          recommendLv: parseRecommendLv(q.recommendLv),
          noBattle,
          noContinue: flags.includes("noContinue") || Boolean(battleIntel?.disableContinue),
          battlePhases: phasesWithEnemies !== null ? phasesWithEnemies.length : null,
        };
        if (battleIntel) {
          row.battleIntel = battleIntel;
        }
        quests.push(row);
      }
    }

    for (const m of war.maps || []) {
      const mapSpots = byMap.get(m.id);
      if (mapSpots) {
        byMap.delete(m.id);
        maps.push({
          war: war.name ?? "",
          long_name: war.longName ?? "",
          image:
            typeof m.mapImage === "string" &&
            m.mapImage.startsWith("https://static.atlasacademy.io/CN/")
              ? m.mapImage
              : null,
          width: m.mapImageW ?? 0,
          height: m.mapImageH ?? 0,
          spots: mapSpots,
        });
      }
    }
  }

  const itemIdSet = new Set(itemIds);
  const filteredItems = {};
  for (const item of items) {
    if (itemIdSet.has(item.id)) {
      filteredItems[item.id] = item.name;
    }
  }

  const normalizedAliases = {};
  for (const [key, list] of Object.entries(chapterAliases || {})) {
    const id = Number(key);
    if (Number.isInteger(id) && id > 0 && Array.isArray(list) && list.length > 0) {
      normalizedAliases[id] = [...new Set(list.map((s) => String(s).trim()).filter(Boolean))];
    }
  }

  return {
    version: 6,
    maps,
    quests,
    items: filteredItems,
    chapterAliases: normalizedAliases,
    updated: domus.updatedAt ?? 0,
  };
}

export function sha256Hex(buffer) {
  return crypto.createHash("sha256").update(buffer).digest("hex");
}

export function buildCnDataPack({
  wars,
  items,
  domus,
  chapterAliases = {},
  battleIntelByQuest = {},
  builtAt = Math.floor(Date.now() / 1000),
}) {
  const guide = buildCnGuide({ wars, items, domus, chapterAliases, battleIntelByQuest });
  const rawJson = Buffer.from(JSON.stringify(guide), "utf8");
  const gzipBytes = zlib.gzipSync(rawJson, { level: 9 });
  const packSha256 = sha256Hex(gzipBytes);
  const isoDate = new Date(builtAt * 1000).toISOString().slice(0, 10).replace(/-/g, ".");
  const intelCount = guide.quests.filter((q) => q.battleIntel != null).length;
  const manifest = {
    schemaVersion: 1,
    dataVersion: isoDate,
    region: "CN",
    builtAt,
    updatedAt: guide.updated,
    questCount: guide.quests.length,
    mapCount: guide.maps.length,
    intelQuestCount: intelCount,
    packFile: "cn-v1.json.gz",
    packSha256,
    packBytes: gzipBytes.length,
    sources: [
      {
        name: "Atlas Academy CN & JP Exports (nice_war, nice_item, basic_svt, nice quest phases)",
        url: ATLAS_CN_WAR_URL,
        license: "Game metadata export (Atlas Academy)",
      },
      {
        name: "Chaldea domusAurea Drop Statistics",
        url: CHALDEA_DOMUS_URL,
        license: "Community drop statistics (chaldea-center/chaldea-data)",
      },
      {
        name: "Curated CN Chapter Aliases",
        url: "scripts/data-pack/cn-aliases.json",
        license: "Factual shorthand identifiers only; no wiki prose or images",
      },
    ],
  };
  return { guide, gzipBytes, manifest };
}

export function checkPackDiffGuard(previousManifest, nextManifest, options = {}) {
  const minQuests = options.minQuests ?? 1000;
  const minMaps = options.minMaps ?? 10;
  const maxDropRatio = options.maxDropRatio ?? 0.1;

  if (!nextManifest || typeof nextManifest.questCount !== "number" || nextManifest.questCount < minQuests) {
    return {
      ok: false,
      reason: `Quest count below floor (${nextManifest?.questCount ?? 0} < ${minQuests})`,
    };
  }
  if (typeof nextManifest.mapCount !== "number" || nextManifest.mapCount < minMaps) {
    return {
      ok: false,
      reason: `Map count below floor (${nextManifest?.mapCount ?? 0} < ${minMaps})`,
    };
  }
  if (previousManifest && typeof previousManifest.questCount === "number" && previousManifest.questCount > 0) {
    const questDrop = (previousManifest.questCount - nextManifest.questCount) / previousManifest.questCount;
    if (questDrop > maxDropRatio) {
      return {
        ok: false,
        reason: `Quest count dropped by ${(questDrop * 100).toFixed(1)}% (${previousManifest.questCount} -> ${nextManifest.questCount})`,
      };
    }
  }
  if (previousManifest && typeof previousManifest.mapCount === "number" && previousManifest.mapCount > 0) {
    const mapDrop = (previousManifest.mapCount - nextManifest.mapCount) / previousManifest.mapCount;
    if (mapDrop > maxDropRatio) {
      return {
        ok: false,
        reason: `Map count dropped by ${(mapDrop * 100).toFixed(1)}% (${previousManifest.mapCount} -> ${nextManifest.mapCount})`,
      };
    }
  }
  return { ok: true, reason: "ok" };
}

export function verifyPackIntegrity(manifest, gzipBytes) {
  if (!manifest || manifest.schemaVersion !== 1 || manifest.region !== "CN") {
    return { ok: false, reason: "Unsupported manifest schema or region" };
  }
  if (!manifest.packSha256 || !/^[0-9a-f]{64}$/i.test(manifest.packSha256)) {
    return { ok: false, reason: "Invalid packSha256" };
  }
  const actual = sha256Hex(gzipBytes);
  if (actual.toLowerCase() !== manifest.packSha256.toLowerCase()) {
    return { ok: false, reason: `SHA-256 mismatch: expected ${manifest.packSha256}, got ${actual}` };
  }
  return { ok: true, reason: "ok" };
}

async function fetchJson(url, { allow404 = false, retries = 2 } = {}) {
  let lastErr;
  for (let attempt = 0; attempt <= retries; attempt += 1) {
    try {
      const response = await fetch(url, {
        headers: { "User-Agent": "fgo-data-pack-builder/1.1" },
        signal: AbortSignal.timeout(45_000),
      });
      if (allow404 && response.status === 404) return null;
      if (response.status === 429 || response.status >= 500) {
        lastErr = new Error(`HTTP ${response.status} fetching ${url}`);
        await new Promise((r) => setTimeout(r, 350 * (attempt + 1)));
        continue;
      }
      if (!response.ok) {
        throw new Error(`HTTP ${response.status} fetching ${url}`);
      }
      return await response.json();
    } catch (err) {
      lastErr = err;
      if (attempt < retries) {
        await new Promise((r) => setTimeout(r, 350 * (attempt + 1)));
      }
    }
  }
  if (allow404) return null;
  throw lastErr;
}

async function fetchBattleIntelForTargets(targets, svtNames, { concurrency = 16, cachePath = null } = {}) {
  /** @type {Record<number, any>} */
  const cached = cachePath && fs.existsSync(cachePath)
    ? JSON.parse(fs.readFileSync(cachePath, "utf8"))
    : {};
  const result = new Map();
  const pending = [];
  for (const t of targets) {
    if (cached[t.id] !== undefined) {
      if (cached[t.id]) result.set(t.id, cached[t.id]);
    } else {
      pending.push(t);
    }
  }
  if (pending.length === 0) {
    console.log(`Loaded ${result.size} quest battle intel entries from cache.`);
    return result;
  }

  let cursor = 0;
  let done = 0;
  let failed = 0;
  const total = pending.length;
  console.log(`Fetching CN+JP phase battle intel for ${total} quests (concurrency=${concurrency})...`);

  const worker = async () => {
    while (true) {
      const idx = cursor;
      cursor += 1;
      if (idx >= total) return;
      const target = pending[idx];
      try {
        const cnPhases = [];
        const jpPhases = [];
        for (const phase of target.phases) {
          const [cn, jp] = await Promise.all([
            fetchJson(`${ATLAS_NICE_QUEST_BASE}/CN/quest/${target.id}/${phase}`, { allow404: true, retries: 2 }),
            fetchJson(`${ATLAS_NICE_QUEST_BASE}/JP/quest/${target.id}/${phase}`, { allow404: true, retries: 2 }),
          ]);
          if (cn) cnPhases.push(cn);
          if (jp) jpPhases.push(jp);
        }
        const intel = extractQuestBattleIntel({
          questName: target.name,
          recommendLv: target.recommendLv ?? null,
          cnPhases,
          jpPhases,
          svtNames,
        });
        cached[target.id] = intel;
        if (intel) result.set(target.id, intel);
      } catch {
        failed += 1;
      } finally {
        done += 1;
        if (done % 100 === 0 || done === total) {
          console.log(`  intel progress: ${done}/${total} (extracted=${result.size}, failed=${failed})`);
        }
      }
    }
  };

  await Promise.all(Array.from({ length: Math.min(concurrency, total) }, () => worker()));
  if (cachePath) {
    fs.mkdirSync(path.dirname(cachePath), { recursive: true });
    fs.writeFileSync(cachePath, JSON.stringify(cached), "utf8");
  }
  return result;
}

async function main() {
  const args = process.argv.slice(2);
  let outDir = path.resolve(SCRIPT_DIR, "../../src-tauri/resources/data-pack");
  let aliasesPath = DEFAULT_ALIASES_PATH;
  let allowDrop = false;
  let skipIntel = false;
  let concurrency = 16;
  let intelCache = null;

  for (let i = 0; i < args.length; i += 1) {
    if (args[i] === "--out" && args[i + 1]) {
      outDir = path.resolve(args[++i]);
    } else if (args[i] === "--aliases" && args[i + 1]) {
      aliasesPath = path.resolve(args[++i]);
    } else if (args[i] === "--allow-drop") {
      allowDrop = true;
    } else if (args[i] === "--skip-intel") {
      skipIntel = true;
    } else if (args[i] === "--concurrency" && args[i + 1]) {
      concurrency = Math.max(1, Number.parseInt(args[++i], 10) || 16);
    } else if (args[i] === "--intel-cache" && args[i + 1]) {
      intelCache = path.resolve(args[++i]);
    }
  }

  const aliasesDoc = JSON.parse(fs.readFileSync(aliasesPath, "utf8"));
  const previousManifestPath = path.join(outDir, "manifest.json");
  const previousManifest = fs.existsSync(previousManifestPath)
    ? JSON.parse(fs.readFileSync(previousManifestPath, "utf8"))
    : null;

  console.log("Fetching Atlas Academy CN exports and Chaldea domusAurea...");
  const [wars, items, domus, svts] = await Promise.all([
    fetchJson(ATLAS_CN_WAR_URL),
    fetchJson(ATLAS_CN_ITEM_URL),
    fetchJson(CHALDEA_DOMUS_URL),
    skipIntel ? Promise.resolve([]) : fetchJson(ATLAS_CN_SVT_URL),
  ]);

  const svtNames = new Map();
  for (const s of svts || []) {
    if (typeof s?.id === "number" && typeof s?.name === "string" && s.name.trim()) {
      svtNames.set(s.id, s.name.trim());
    }
  }

  let battleIntelByQuest = new Map();
  if (!skipIntel) {
    const targets = selectIntelTargetQuests(wars);
    battleIntelByQuest = await fetchBattleIntelForTargets(targets, svtNames, {
      concurrency,
      cachePath: intelCache,
    });
  }

  const { gzipBytes, manifest } = buildCnDataPack({
    wars,
    items,
    domus,
    chapterAliases: aliasesDoc.chapterAliases || {},
    battleIntelByQuest,
  });

  if (!allowDrop) {
    const guard = checkPackDiffGuard(previousManifest, manifest);
    if (!guard.ok) {
      throw new Error(`Data pack diff guard blocked publish: ${guard.reason}`);
    }
  }

  const check = verifyPackIntegrity(manifest, gzipBytes);
  if (!check.ok) {
    throw new Error(`Integrity self-check failed: ${check.reason}`);
  }

  fs.mkdirSync(outDir, { recursive: true });
  fs.writeFileSync(path.join(outDir, manifest.packFile), gzipBytes);
  fs.writeFileSync(path.join(outDir, "manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
  console.log(
    `Built CN data pack v${manifest.dataVersion}: ${manifest.questCount} quests (${manifest.intelQuestCount} with battle intel), ${manifest.mapCount} maps, ${(manifest.packBytes / 1024).toFixed(1)} KiB, sha256=${manifest.packSha256}`,
  );
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((err) => {
    console.error(err);
    process.exit(1);
  });
}
