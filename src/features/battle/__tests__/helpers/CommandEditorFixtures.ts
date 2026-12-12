import { invoke } from "@tauri-apps/api/core";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { vi } from "vitest";
import { commandEditorDevBridge } from "../../../../commandEditorDevMock";
import type { BattleScene } from "../../../../types/command";
import type { GrandClassDefinition } from "../../../../types/project";
import type { Servant } from "../../../../types/servant";



export function mockInvoke(handler: Parameters<typeof commandEditorDevBridge>[0]) {
  const adapted = commandEditorDevBridge((command,args) => invoke(command,args));
  vi.mocked(invoke).mockImplementation(((command: string,args: Record<string, unknown>) => command === "load_command_editor" || command === "mutate_command_editor" ? adapted(command,args) : handler(command,args)) as typeof invoke);
}



export const GRAND_CLASS_DEFINITIONS: GrandClassDefinition[] = [
  { id: "saber", label: "剑阶冠位", servantClass: "Saber", roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }], cardPriorityEnabled: true, autoOrderChangeRoles: ["main"], validationMessage: "" },
  { id: "lancer", label: "枪阶冠位", servantClass: "Lancer", roles: [{ role: "single", label: "单体", required: true }, { role: "aoe", label: "光炮", required: true }], cardPriorityEnabled: false, autoOrderChangeRoles: ["single", "aoe"], validationMessage: "" },
  { id: "berserker", label: "狂阶冠位", servantClass: "Berserker", roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }], cardPriorityEnabled: true, autoOrderChangeRoles: ["main"], validationMessage: "" },
];



export async function selectPreparation() {
  await userEvent.setup().click(await screen.findByRole("button", { name: /^\d+ 准备阶段/ }));
}



export function makeServant(
  id: number,
  name_cn: string,
  noblePhantasmCard?: Servant["noblePhantasmCard"],
  cls = "saber",
): Servant {
  return {
    id,
    variantKey: String(id),
    name_cn,
    name_jp: name_cn,
    name_en: name_cn,
    class: cls,
    rarity: 5,
    noblePhantasmCard,
  };
}



export function makeScene(id: string, skill: string): BattleScene {
  return {
    id,
    turns: [
      {
        id: `${id}_turn_1`,
        preparationActions: [
          {
            type: "equipment",
            id: `${id}_eq`,
            skill,
            target: null,
          },
        ],
        servantActions: [],
        equipmentActions: [],
        commandSpellActions: [],
        attackPriority: [],
      },
    ],
  };
}
