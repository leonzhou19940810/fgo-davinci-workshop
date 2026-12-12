import type { BattleScene,BattleTurn } from "../../../../types/command";
import type { Project } from "../../../../types/project";
import type { Servant } from "../../../../types/servant";
import type { SlotItem } from "../../ContentGrid";
import { createInitialProjectSlots } from "../../projectSlots";


export const MASH: Servant = {
  id: 1,
  variantKey: "1",
  name_cn: "玛修",
  name_jp: "マシュ・キリエライト",
  name_en: "Mash Kyrielight",
  class: "Shielder",
  rarity: 4,
};


export const ALTRIA: Servant = {
  id: 100,
  variantKey: "100",
  name_cn: "阿尔托莉雅",
  name_jp: "アルトリア",
  name_en: "Altria",
  class: "Saber",
  rarity: 5,
};


export const MERLIN: Servant = {
  id: 150,
  variantKey: "150",
  name_cn: "梅林",
  name_jp: "マーリン",
  name_en: "Merlin",
  class: "Caster",
  rarity: 5,
};


export const WAVER: Servant = {
  id: 200,
  variantKey: "200",
  name_cn: "韦伯",
  name_jp: "ウェイバー",
  name_en: "Waver",
  class: "Caster",
  rarity: 5,
};


export const ARASH: Servant = {
  id: 16,
  variantKey: "16",
  name_cn: "阿拉什",
  name_jp: "アーラシュ",
  name_en: "Arash",
  class: "Archer",
  rarity: 1,
};


export const MATSUNAGA: Servant = {
  id: 486,
  variantKey: "486",
  name_cn: "松永久秀",
  name_jp: "松永久秀",
  name_en: "Matsunaga Hisahide",
  class: "Berserker",
  rarity: 4,
};


export const CHEN_GONG: Servant = {
  id: 258,
  variantKey: "258",
  name_cn: "陈宫",
  name_jp: "陳宮",
  name_en: "Chen Gong",
  class: "Caster",
  rarity: 2,
};


export const HABETROT: Servant = {
  id: 315,
  variantKey: "315",
  name_cn: "哈贝特洛特",
  name_jp: "ハベトロット",
  name_en: "Habetrot",
  class: "Rider",
  rarity: 4,
};


export const CHLOE: Servant = {
  id: 388,
  variantKey: "388",
  name_cn: "克洛伊",
  name_jp: "クロエ",
  name_en: "Chloe",
  class: "Archer",
  rarity: 4,
};


export const MISS_CRANE: Servant = {
  ...MERLIN,
  id: 307,
  variantKey: "307",
  name_cn: "克莱恩小姐",
};


export const ULTIMATE_ELISABETH: Servant = {
  id: 458,
  variantKey: "458",
  name_cn: "终结之伊丽莎白",
  name_jp: "終わりのエリザベート",
  name_en: "Ultimate Elisabeth",
  class: "Avenger",
  rarity: 4,
};


export const SERVANTS: Servant[] = [
  MASH,
  ALTRIA,
  MERLIN,
  WAVER,
  ARASH,
  CHEN_GONG,
  HABETROT,
  CHLOE,
  ULTIMATE_ELISABETH,
];


export function makeSlots(
  layout: ReadonlyArray<{ type: "servant" | "support"; servant: Servant | null }>
): SlotItem[] {
  return createInitialProjectSlots()
    .slice(0, layout.length)
    .map((s, i) => ({
      id: s.id,
      type: layout[i].type,
      servant: layout[i].servant,
      craftEssence: null,
    }));
}


export function makeProject(supportServantId: number | null): Project {
  return {
    id: "p1",
    name: "Test",
    supportServantId,
    slots: createInitialProjectSlots(),
    repeatMission: false,
  };
}


export function makeScene(overrides: Partial<BattleTurn> & { id?: string } = {}): BattleScene {
  const { id = "scene_1", ...turnOverrides } = overrides;
  return {
    id,
    turns: [
      {
        id: `${id}_turn_1`,
        preparationActions: [],
        servantActions: [],
        equipmentActions: [],
        commandSpellActions: [],
        attackPriority: [
          { id: "atk_0", card: null },
          { id: "atk_1", card: null },
          { id: "atk_2", card: null },
        ],
        ...turnOverrides,
      },
    ],
  };
}
