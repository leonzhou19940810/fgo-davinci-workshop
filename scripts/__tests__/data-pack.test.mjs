import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";
import {
  buildCnDataPack,
  checkPackDiffGuard,
  extractQuestBattleIntel,
  selectIntelTargetQuests,
  verifyPackIntegrity,
} from "../data-pack/build-cn-pack.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

const SAMPLE_WARS = [
  {
    id: 8354,
    name: "圣诞节2018",
    longName: "圣诞节2018",
    maps: [{ id: 1, mapImage: null, mapImageW: 0, mapImageH: 0 }],
    spots: [
      {
        id: 835401,
        mapId: 1,
        name: "再复刻圣诞节2018_迦勒底之门显示用",
        x: 0,
        y: 0,
        spotAdds: [],
        quests: [
          {
            id: 94046901,
            name: "第1节 雪降冥界",
            type: "event",
            consumeType: "ap",
            consume: 5,
            recommendLv: "70",
            phases: [1],
            phasesNoBattle: [1],
            phasesWithEnemies: [],
            flags: ["noBattle"],
            afterClear: "close",
            gifts: [{ type: "item", objectId: 2, num: 1 }],
            releaseConditions: [],
            consumeItem: [],
            openedAt: 1,
            closedAt: 2145888000,
          },
          {
            id: 94046908,
            name: "第8节 花映深渊",
            type: "event",
            consumeType: "ap",
            consume: 5,
            recommendLv: "85",
            phases: [1, 2, 3],
            phasesNoBattle: [1],
            phasesWithEnemies: [2, 3],
            flags: ["noContinue"],
            afterClear: "close",
            gifts: [],
            releaseConditions: [{ type: "questClear", targetId: 94046901 }],
            consumeItem: [],
            openedAt: 1,
            closedAt: 2145888000,
          },
        ],
      },
    ],
  },
];

const SAMPLE_ITEMS = [{ id: 6503, name: "英雄之证" }];
const SAMPLE_DOMUS = {
  updatedAt: 1796600000,
  newData: {
    itemIds: [6503],
    questIds: [94046901],
    runs: [120],
    sparseMatrix: { 0: { 0: 0.45 } },
  },
};

test("buildCnDataPack emits verified v4 gzip pack with noBattle, recommendLv, and aliases", () => {
  const { gzipBytes, manifest } = buildCnDataPack({
    wars: SAMPLE_WARS,
    items: SAMPLE_ITEMS,
    domus: SAMPLE_DOMUS,
    chapterAliases: { 8354: ["冥界圣诞", "冥界圣诞", "圣诞2018"] },
    builtAt: 1796700000,
  });

  assert.equal(manifest.schemaVersion, 1);
  assert.equal(manifest.region, "CN");
  assert.equal(manifest.questCount, 2);
  assert.equal(manifest.mapCount, 1);
  assert.equal(verifyPackIntegrity(manifest, gzipBytes).ok, true);

  const decoded = JSON.parse(zlib.gunzipSync(gzipBytes).toString("utf8"));
  assert.equal(decoded.version, 6);
  assert.deepEqual(decoded.chapterAliases["8354"], ["冥界圣诞", "圣诞2018"]);

  const q1 = decoded.quests.find((q) => q.id === 94046901);
  assert.equal(q1.noBattle, true);
  assert.equal(q1.recommendLv, 70);
  assert.equal(q1.battlePhases, 0);
  assert.equal(q1.rewardCount, 1);

  const q8 = decoded.quests.find((q) => q.id === 94046908);
  assert.equal(q8.noBattle, false);
  assert.equal(q8.noContinue, true);
  assert.equal(q8.battlePhases, 2);
  assert.deepEqual(q8.clearDependencies, [94046901]);

  // Tampered gzip bytes must fail integrity check.
  const tampered = Buffer.from(gzipBytes);
  tampered[tampered.length - 1] ^= 0xff;
  assert.equal(verifyPackIntegrity(manifest, tampered).ok, false);
});

test("checkPackDiffGuard blocks sudden upstream shrinkage and empty builds", () => {
  assert.equal(
    checkPackDiffGuard(null, { questCount: 500, mapCount: 100 }).ok,
    false,
  );
  assert.equal(
    checkPackDiffGuard(
      { questCount: 15000, mapCount: 200 },
      { questCount: 12000, mapCount: 200 },
    ).ok,
    false,
  );
  assert.equal(
    checkPackDiffGuard(
      { questCount: 15000, mapCount: 200 },
      { questCount: 15200, mapCount: 202 },
    ).ok,
    true,
  );
});

test("curated aliases file contains factual shorthands without URLs or prose", () => {
  const aliasesPath = path.join(REPO_ROOT, "scripts/data-pack/cn-aliases.json");
  const doc = JSON.parse(fs.readFileSync(aliasesPath, "utf8"));
  assert.equal(doc.schemaVersion, 1);
  assert.ok(doc.chapterAliases["8354"].includes("冥界圣诞"));
  assert.ok(doc.chapterAliases["9136"].includes("大奥"));
  assert.ok(doc.chapterAliases["9145"].includes("虚数大海战"));
  for (const list of Object.values(doc.chapterAliases)) {
    for (const alias of list) {
      assert.ok(alias.length <= 24, `alias too long (possible prose): ${alias}`);
      assert.ok(!alias.includes("http"), `alias must not embed URLs: ${alias}`);
    }
  }
});

test("runtime-manifest.json has no cdn.example.com placeholder or all-zero sha256", () => {
  const manifestPath = path.join(REPO_ROOT, "src-tauri/resources/runtime-manifest.json");
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  for (const [platform, entry] of Object.entries(manifest.platforms)) {
    assert.ok(
      !entry.runtimeUrl.includes("cdn.example.com"),
      `${platform} must not use cdn.example.com placeholder`,
    );
    assert.match(entry.runtimeSha256, /^[0-9a-f]{64}$/i);
    assert.notEqual(entry.runtimeSha256, "0".repeat(64));
  }
});

test("extractQuestBattleIntel merges CN restrictions/flags/hints with JP break bars, traits, and CN servant names", () => {
  const svtNames = new Map([
    [9941370, "苏鲁特·芬里厄"],
    [304700, "珀西瓦尔"],
  ]);

  const voevoda = extractQuestBattleIntel({
    questName: "R-36M2-Voevoda 攻略战",
    recommendLv: 90,
    cnPhases: [
      {
        phase: 1,
        flags: ["noDisplayRemain"],
        restrictions: [{ noticeMessage: "哈贝特洛特不可出击", restriction: { name: "哈贝特洛特不可出击" } }],
        hints: [],
        stages: [{ fieldAis: [{ id: 1 }, { id: 2 }, { id: 3 }] }],
      },
    ],
    jpPhases: [
      {
        phase: 1,
        individuality: [{ name: "fieldSunlight" }, { name: "fieldAir" }],
        stages: [
          {
            wave: 1,
            fieldAis: [{ id: 1 }],
            call: [],
            enemies: [
              {
                deck: "enemy",
                npcId: 94071113,
                roleType: "danger",
                name: "R-36M2-Voevoda",
                hp: 203281,
                enemyScript: { shift: [94071114, 94071115] },
                svt: {
                  id: 9941370,
                  className: "saber",
                  traits: [{ name: "genderMale" }, { name: "dragon" }, { name: "superGiant" }, { name: "attributeEarth" }],
                },
              },
              { deck: "shift", npcId: 94071114, hp: 257490, svt: { id: 9941370, className: "saber" } },
              { deck: "shift", npcId: 94071115, hp: 352354, svt: { id: 9941370, className: "saber" } },
            ],
          },
        ],
      },
    ],
    svtNames,
  });

  assert.equal(voevoda.maxBreakBars, 3);
  assert.equal(voevoda.maxEnemyHp, 203281 + 257490 + 352354);
  assert.deepEqual(voevoda.enemyClasses, ["剑"]);
  assert.deepEqual(voevoda.restrictions, ["哈贝特洛特不可出击"]);
  assert.deepEqual(voevoda.fieldTraits, ["阳光照射", "空中"]);
  assert.equal(voevoda.hasFieldGimmick, true);
  assert.equal(voevoda.bosses[0].name, "R-36M2-Voevoda（苏鲁特·芬里厄）");
  assert.deepEqual(voevoda.bosses[0].hpBars, [203281, 257490, 352354]);
  assert.ok(voevoda.bosses[0].traits.includes("龙"));
  assert.ok(voevoda.bosses[0].traits.includes("超巨大"));
  assert.ok(voevoda.specialReasons.includes("Break 3管"));
  assert.ok(voevoda.specialReasons.includes("编队限制"));
  assert.ok(voevoda.specialReasons.includes("超高血量 Boss"));

  // Forced NPC support quest (like Dubai 94141303, Lv.50) must be flagged even without Lv>=90 or boss title.
  const dubaiBoss = extractQuestBattleIntel({
    questName: "迪拜的白色墙壁与冷漠的黑色比基尼",
    cnPhases: [
      {
        phase: 1,
        flags: ["disableCommandSpeel", "disableMasterSkill", "supportOnlyForceBattle"],
        restrictions: [],
        hints: [{ message: "\n·利用固定助战技能破除敌方强化。\n" }],
        stages: [],
      },
    ],
    jpPhases: [
      {
        phase: 1,
        stages: [
          {
            wave: 2,
            enemies: [
              {
                deck: "enemy",
                npcId: 94141313,
                roleType: "servant",
                name: "聖槍の守護騎士",
                hp: 77896,
                enemyScript: { shift: [94141314] },
                svt: { id: 304700, className: "lancer", traits: [{ name: "genderMale" }] },
              },
              { deck: "shift", npcId: 94141314, hp: 110353, svt: { id: 304700, className: "lancer" } },
            ],
          },
        ],
      },
    ],
    svtNames,
  });

  assert.equal(dubaiBoss.supportOnly, true);
  assert.equal(dubaiBoss.disableCommandSpells, true);
  assert.equal(dubaiBoss.disableMasterSkills, true);
  assert.equal(dubaiBoss.maxBreakBars, 2);
  assert.equal(dubaiBoss.bosses[0].name, "珀西瓦尔");
  assert.deepEqual(dubaiBoss.bosses[0].hpBars, [77896, 110353]);
  assert.ok(dubaiBoss.specialReasons.includes("固定助战强敌"));
  assert.ok(dubaiBoss.specialReasons.includes("禁用令咒/御主技能"));
  assert.deepEqual(dubaiBoss.hints, ["·利用固定助战技能破除敌方强化。"]);

  // Ordinary low-HP story beat with only a background fieldAi must NOT spam specialReasons.
  const trashMob = extractQuestBattleIntel({
    questName: "第2节「Happy Breakfast」",
    recommendLv: 20,
    cnPhases: [{ phase: 1, flags: ["noDisplayRemain"], stages: [{ fieldAis: [{ id: 1 }] }] }],
    jpPhases: [
      {
        phase: 1,
        stages: [
          {
            wave: 1,
            fieldAis: [{ id: 1 }],
            enemies: [{ deck: "enemy", npcId: 1, name: "杂兵", hp: 15360, svt: { id: 1, className: "saber" } }],
          },
        ],
      },
    ],
    svtNames,
  });
  assert.deepEqual(trashMob.enemyClasses, ["剑"]);
  assert.deepEqual(trashMob.specialReasons, []);

  const targets = selectIntelTargetQuests(SAMPLE_WARS, 100);
  assert.deepEqual(targets.map((t) => t.id), [94046908]);
  assert.deepEqual(targets[0].phases, [2, 3]);
});

test("buildCnDataPack and selectIntelTargetQuests exclude forceFalse placeholder quests", () => {
  const grandWar = [
    {
      id: 8407,
      name: "冠位戴冠战\n魔术师",
      longName: "冠位戴冠战\n魔术师",
      maps: [{ id: 840701, mapImage: null, mapImageW: 0, mapImageH: 0 }],
      spots: [
        {
          id: 840701,
          mapId: 840701,
          name: "",
          x: 0,
          y: 0,
          spotAdds: [],
          quests: [
            {
              id: 94151217,
              name: "冠位钻研战〔魔术师〕 Ⅶ",
              type: "event",
              consumeType: "ap",
              consume: 40,
              recommendLv: "100",
              phases: [1],
              phasesNoBattle: [],
              phasesWithEnemies: [1],
              flags: [],
              afterClear: "repeatLast",
              gifts: [],
              releaseConditions: [
                { type: "questClear", targetId: 94151200 },
                { type: "forceFalse", targetId: 0 },
              ],
              consumeItem: [],
              openedAt: 100,
              closedAt: 500,
            },
            {
              id: 94151247,
              name: "冠位钻研战〔魔术师〕 Ⅶ",
              type: "event",
              consumeType: "apAndItem",
              consume: 40,
              recommendLv: "100",
              phases: [1],
              phasesNoBattle: [],
              phasesWithEnemies: [1],
              flags: [],
              afterClear: "repeatLast",
              gifts: [],
              releaseConditions: [{ type: "questClear", targetId: 94151200 }],
              consumeItem: [{ item: { id: 49, name: "风暴罐" }, amount: 1 }],
              openedAt: 100,
              closedAt: 2145888000,
            },
          ],
        },
      ],
    },
  ];
  const targets = selectIntelTargetQuests(grandWar, 200);
  assert.deepEqual(targets.map((t) => t.id), [94151247]);

  const { gzipBytes } = buildCnDataPack({
    wars: grandWar,
    items: SAMPLE_ITEMS,
    domus: SAMPLE_DOMUS,
    builtAt: 1796800000,
  });
  const decoded = JSON.parse(zlib.gunzipSync(gzipBytes).toString("utf8"));
  assert.deepEqual(decoded.quests.map((q) => q.id), [94151247]);
  assert.deepEqual(decoded.maps[0].spots[0].quests.map((q) => q.id), [94151247]);
});

test("War 407 keeps spot overrides, six raid tiers per tree and decisive battles separate", () => {
  const { chapterAliases } = JSON.parse(fs.readFileSync(
    path.join(REPO_ROOT, "scripts/data-pack/cn-aliases.json"), "utf8",
  ));
  const spots = Array.from({ length: 8 }, (_, i) => {
    const id = 40712 + i;
    assert.ok(Array.isArray(chapterAliases[id]));
    chapterAliases[id] = [" 实测" + id, "实测" + id];
    const prefix = i === 7 ? "Ｍ·光谱" : "树" + i;
    const common = {
      type: "main", consumeType: "ap", consume: 40, afterClear: "repeatLast",
      flags: ["raid", "userEventDeck"], openedAt: 1798012800, closedAt: 2145888000,
    };
    return {
      id, mapId: 40707, name: i === 7 ? "Lostbelt-NO_No." : "Lostbelt-No." + (i + 1),
      spotAdds: [{ overrideType: "name", targetText: "Atlas" + id }],
      quests: [
        ...[..."ζεδγβα"].map((tier, j) => ({
          ...common, id: 4000801 + i * 6 + j, name: prefix + " 追忆战" + tier,
          recommendLv: ["100", "100★", "100★★", "100★★★", "110★★★", "120★★★"][j],
        })),
        { ...common, id: 4000901 + i, name: prefix + " 决断战", consume: 26, afterClear: "close" },
      ],
    };
  });
  const pack = buildCnDataPack({
    wars: [{ id: 407, name: "终章", eventId: 80593, maps: [{ id: 40707 }], spots }],
    items: SAMPLE_ITEMS, domus: SAMPLE_DOMUS, chapterAliases, builtAt: 1798012800,
  });
  assert.ok(verifyPackIntegrity(pack.manifest, pack.gzipBytes).ok);
  const guide = JSON.parse(zlib.gunzipSync(pack.gzipBytes));
  assert.equal(guide.maps[0].spots.length, 8);
  for (const spot of guide.maps[0].spots) {
    assert.deepEqual(guide.chapterAliases[spot.id], ["实测" + spot.id]);
    assert.deepEqual(spot.aliases, ["Atlas" + spot.id]);
    assert.equal(spot.quests.filter(q => q.kind === "raid").length, 6);
  }
  const raids = guide.quests.filter(q => q.kind === "raid");
  assert.equal(raids.length, 48);
  assert.ok(raids.every(q => q.ap === 40 && q.stormPods === 0 && q.chapterId === 407));
  assert.equal(raids.find(q => q.id === 4000848).name, "Ｍ·光谱 追忆战α");
  assert.equal(guide.quests.filter(q => q.ap === 26 && q.kind !== "raid").length, 8);
});
