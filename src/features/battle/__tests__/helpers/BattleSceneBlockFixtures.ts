import type { BattleTurn } from "../../../../types/command";
import type { Servant } from "../../../../types/servant";
import type { PartyMember } from "../../../team/partyServants";


export function makeServant(id: number, name_cn: string): Servant {
  return {
    id,
    variantKey: String(id),
    name_cn,
    name_jp: name_cn,
    name_en: name_cn,
    class: "saber",
    rarity: 5,
  };
}


export function makeScene(overrides: Partial<BattleTurn> = {}): BattleTurn {
  return {
    id: "scene_1",
    preparationActions: [],
    servantActions: [],
    equipmentActions: [],
    commandSpellActions: [],
    attackPriority: [],
    ...overrides,
  };
}


export const PARTY: (Servant | null)[] = [
  makeServant(1, "甲"),
  makeServant(2, "乙"),
  makeServant(3, "丙"),
  makeServant(4, "丁"),
  makeServant(5, "戊"),
  makeServant(6, "己"),
];

export const ARASH = makeServant(16, "阿拉什");

export const HABETROT = makeServant(315, "哈贝特洛特");

export const TYPHON = makeServant(441, "堤丰·厄斐墨洛斯");

export const MERLIN = makeServant(150, "梅林");

const PHANTASMOON = makeServant(431, "Phantasmoon");

export const WAVER = makeServant(37, "诸葛孔明〔埃尔梅罗Ⅱ世〕");


export const TYPHON_WAVER_MEMBERS: PartyMember[] = [
  { memberId: "slot-typhon", servant: TYPHON, isSupport: true },
  { memberId: "slot-merlin", servant: MERLIN, isSupport: false },
  { memberId: "slot-phantasmoon", servant: PHANTASMOON, isSupport: false },
  { memberId: "slot-waver", servant: WAVER, isSupport: false },
];
