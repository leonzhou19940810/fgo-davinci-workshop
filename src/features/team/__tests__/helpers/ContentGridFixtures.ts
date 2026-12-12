import type { CraftEssence } from "../../../../types/craftEssence";
import type { GrandClassDefinition,Project } from "../../../../types/project";
import type { Servant } from "../../../../types/servant";
import { type SlotItem } from "../../ContentGrid";
import { createInitialProjectSlots } from "../../projectSlots";



export const GRAND_CLASS_DEFINITIONS: GrandClassDefinition[] = [
  { id: "saber", label: "剑阶冠位", servantClass: "Saber", roles: [], cardPriorityEnabled: true, autoOrderChangeRoles: [], validationMessage: "" },
  { id: "lancer", label: "枪阶冠位", servantClass: "Lancer", roles: [], cardPriorityEnabled: false, autoOrderChangeRoles: [], validationMessage: "" },
  { id: "berserker", label: "狂阶冠位", servantClass: "Berserker", roles: [], cardPriorityEnabled: true, autoOrderChangeRoles: [], validationMessage: "" },
];



export function buildSlots(): SlotItem[] {
  return createInitialProjectSlots().map((s) => ({
    id: s.id,
    type: s.type,
    servant: null,
    craftEssence: null,
  }));
}



export const MASH: Servant = {
  id: 1,
  variantKey: "1",
  name_cn: "玛修",
  name_jp: "マシュ・キリエライト",
  name_en: "Mash Kyrielight",
  class: "Shielder",
  rarity: 4,
};



export const MASH_VARIANT: Servant = {
  ...MASH,
  variantKey: "1:1",
  faceId: 800170,
  noblePhantasmName: "已然遥远的理想之城",
};



export const ALTRIA_CASTER: Servant = {
  id: 284,
  variantKey: "284",
  name_cn: "阿尔托莉雅·卡斯特",
  name_jp: "アルトリア・キャスター",
  name_en: "Altria Caster",
  class: "Caster",
  rarity: 5,
};



export const ALTRIA_SABER: Servant = {
  id: 2,
  variantKey: "2",
  name_cn: "阿尔托莉雅",
  name_jp: "アルトリア",
  name_en: "Altria",
  class: "Saber",
  rarity: 5,
};



const HERACLES: Servant = {
  id: 3,
  variantKey: "3",
  name_cn: "赫拉克勒斯",
  name_jp: "ヘラクレス",
  name_en: "Heracles",
  class: "Berserker",
  rarity: 4,
};



export const SERVANTS: Servant[] = [MASH, ALTRIA_CASTER];


export const GRAND_SERVANTS: Servant[] = [ALTRIA_CASTER, ALTRIA_SABER, HERACLES];



export const CES: CraftEssence[] = [
  { id: 1, rarity: 5, category: "normal", name: "Kaleidoscope" },
  { id: 2, rarity: 5, category: "normal", name: "Black Grail" },
];



export const PROJECT: Project = {
  id: "p1",
  name: "Test Project",
  supportServantId: null,
  slots: createInitialProjectSlots(),
  repeatMission: false,
};
