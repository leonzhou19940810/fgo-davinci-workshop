import { createInitialProjectSlots } from "../features/team/projectSlots";
import type { ServantPickerSettings } from "../types/appUiSettings";
import type { AdvancedBattleScene, BattleScene } from "../types/command";
import type { CraftEssence } from "../types/craftEssence";
import type { TouchControlMode } from "../types/deviceControl";
import type { Profile } from "../types/profile";
import type { Project, ProjectCatalog } from "../types/project";
import type { Servant } from "../types/servant";
import type { Server } from "../types/server";
import { type AppColorTheme } from "../types/theme";

function createDevMockState() {
  const commandPreview = typeof window !== "undefined" && new URLSearchParams(window.location.search).get("preview") === "commands";
  const servants: Servant[] = [
    {
      id: 1,
      variantKey: "1:1",
      faceId: 1,
      name_cn: "玛修·基列莱特",
      name_jp: "マシュ・キリエライト",
      name_en: "Mash Kyrielight",
      class: "Shielder",
      rarity: 4,
      noblePhantasmName: "已然遥远的理想之城",
    },
    {
      id: 2,
      variantKey: "2:1",
      faceId: 1,
      name_cn: "阿尔托莉雅·潘德拉贡",
      name_jp: "アルトリア・ペンドラゴン",
      name_en: "Altria Pendragon",
      class: "Saber",
      rarity: 5,
      noblePhantasmName: "誓约胜利之剑",
    },
    {
      id: 3,
      variantKey: "3:1",
      faceId: 1,
      name_cn: "诸葛孔明〔埃尔梅罗二世〕",
      name_jp: "諸葛孔明〔エルメロイII世〕",
      name_en: "Zhuge Liang",
      class: "Caster",
      rarity: 5,
      noblePhantasmName: "石兵八阵",
    },
    {
      id: 4,
      variantKey: "4:1",
      faceId: 1,
      name_cn: "斯卡哈·斯卡蒂",
      name_jp: "スカサハ＝スカディ",
      name_en: "Scathach-Skadi",
      class: "Caster",
      rarity: 5,
      noblePhantasmName: "死亡满溢的魔境之门",
    },
    {
      id: 5,
      variantKey: "5:1",
      faceId: 1,
      name_cn: "阿拉什",
      name_jp: "アーラシュ",
      name_en: "Arash",
      class: "Archer",
      rarity: 1,
      noblePhantasmName: "流星一条",
    },
    {
      id: 6,
      variantKey: "6:1",
      faceId: 1,
      name_cn: "陈宫",
      name_jp: "陳宮",
      name_en: "Chen Gong",
      class: "Caster",
      rarity: 2,
      noblePhantasmName: "掎角一阵",
    },
  ];
  const altriaBondCe: CraftEssence = { id: 191, rarity: 4, category: "bond", name: "星之王冠" };
  const craftEssences: CraftEssence[] = [
    { id: 1001, rarity: 5, category: "normal", name: "万华镜" },
    { id: 1002, rarity: 5, category: "normal", name: "黑之圣杯" },
    { id: 1003, rarity: 5, category: "manaExchange", name: "迦勒底午餐时光" },
    { id: 1004, rarity: 4, category: "normal", name: "虚数魔术" },
    altriaBondCe,
  ];
  const defaultAdbSerial = "127.0.0.1:5555";
  const connectedAdbSerials = new Set([defaultAdbSerial]);
  const selectedAdbSerial: string | null = null;
  const deviceResolutionOverridden = true;
  const server: Server = "JP";
  const profiles: Profile[] = [{ id: "preview-profile", name: "默认配置", server }];
  const mysticCodeGender: "female" | "male" = "female";
  const homeMasterFigureId = 470;
  const supportCeThreshold = 0.7;
  const supportCeFullGateThreshold = 0.6;
  const supportMlbIconThreshold = 0.7;
  const supportBondIconThreshold = 0.7;
  const touchControlMode: TouchControlMode = "scrcpy";
  const noblePhantasmDetectionMode: "card" | "gauge" | "gaugeBeforeAttack" = "card";
  const stopOnBondLevelUp = false;
  const stopOnBondMaxLevel = false;
  const verifySkillActivation = false;
  const skipTeamVerification = false;
  const enableExtraClassFilter = true;
  const supportFullListOcrFallback = false;
  const apRecoveryConfirmWaitMs = 1000;
  const imageRecognitionDebugMode: "enabled" | "shadow" | "disabled" = "disabled";
  const sequenceRecognitionDebugMode: "enabled" | "shadow" | "disabled" = "disabled";
  const autoCaptureBattleBeforeAttack = false;
  const autoCaptureBattleResultLoot = false;
  const autoCaptureSkillUseProbe = false;
  const autoCaptureUnrecognizedCriticalChance = false;
  const simulateStuckAttackSelection = false;
  const nextProjectNumber = 2;
  const nextProjectGroupNumber = 1;
  const activeProjectId: string | null = "dev-project-1";
  const appTheme: "light" | "dark" | "system" | null = null;
  const appColorTheme: AppColorTheme = "violet";
  const servantPickerSettings: ServantPickerSettings = { layout: "list", gridSize: "medium" };
  const skillEditorLayout: "guided" | "simple" = "guided";
  const battleStartPanel: "operationLog" | "runStatus" | "none" = "operationLog";
  const projects: Project[] = [
    {
      id: "dev-project-1",
      name: "模拟队伍",
      advancedMode: false,
      supportServantId: 4,
      supportServantVariantKey: "4:1",
      supportGrandMode: false,
      supportGrandCraftEssenceIds: [null, null, null],
      supportGrandCraftEssenceIdLists: [[], [], []],
      supportGrandCraftEssenceMlbRequired: [true, true, true],
      supportGrandBondCeMode: "any",
      grandServants: [],
      repeatMission: true,
      slots: createInitialProjectSlots().map((slot, index) => {
        const servant = [servants[1], servants[2], null, servants[4], servants[5], null][index];
        return {
          ...slot,
          servantId: servant?.id ?? null,
          servantVariantKey: servant?.variantKey ?? null,
          craftEssenceId: index === 2 ? 1003 : index === 0 ? 1001 : null,
        };
      }),
    },
  ];
  const projectCatalog: ProjectCatalog = {
    schemaVersion: 1,
    groups: [],
    ungroupedProjectIds: projects.map((project) => project.id),
  };
  const battleScenesByProject = new Map<string, BattleScene[]>([
    [
      "dev-project-1",
      [
        {
          id: "dev-scene-1",
          turns: [
            {
              id: "dev-scene-1-turn-1",
              preparationActions: [],
              servantActions: [],
              equipmentActions: [],
              commandSpellActions: [],
              attackPriority: [],
            },
          ],
        },
      ],
    ],
  ]);
  const advancedBattleScenesByProject = new Map<string, AdvancedBattleScene[]>();
  return {
    commandPreview: commandPreview as boolean,
    servants: servants as Servant[],
    altriaBondCe: altriaBondCe as CraftEssence,
    craftEssences: craftEssences as CraftEssence[],
    defaultAdbSerial: defaultAdbSerial as "127.0.0.1:5555",
    connectedAdbSerials: connectedAdbSerials as Set<string>,
    selectedAdbSerial: selectedAdbSerial as string | null,
    deviceResolutionOverridden: deviceResolutionOverridden as boolean,
    server: server as Server,
    profiles: profiles as Profile[],
    mysticCodeGender: mysticCodeGender as "female" | "male",
    homeMasterFigureId: homeMasterFigureId as number,
    supportCeThreshold: supportCeThreshold as number,
    supportCeFullGateThreshold: supportCeFullGateThreshold as number,
    supportMlbIconThreshold: supportMlbIconThreshold as number,
    supportBondIconThreshold: supportBondIconThreshold as number,
    touchControlMode: touchControlMode as TouchControlMode,
    noblePhantasmDetectionMode: noblePhantasmDetectionMode as "card" | "gauge" | "gaugeBeforeAttack",
    stopOnBondLevelUp: stopOnBondLevelUp as boolean,
    stopOnBondMaxLevel: stopOnBondMaxLevel as boolean,
    verifySkillActivation: verifySkillActivation as boolean,
    skipTeamVerification: skipTeamVerification as boolean,
    enableExtraClassFilter: enableExtraClassFilter as boolean,
    supportFullListOcrFallback: supportFullListOcrFallback as boolean,
    apRecoveryConfirmWaitMs: apRecoveryConfirmWaitMs as number,
    imageRecognitionDebugMode: imageRecognitionDebugMode as "enabled" | "shadow" | "disabled",
    sequenceRecognitionDebugMode: sequenceRecognitionDebugMode as "enabled" | "shadow" | "disabled",
    autoCaptureBattleBeforeAttack: autoCaptureBattleBeforeAttack as boolean,
    autoCaptureBattleResultLoot: autoCaptureBattleResultLoot as boolean,
    autoCaptureSkillUseProbe: autoCaptureSkillUseProbe as boolean,
    autoCaptureUnrecognizedCriticalChance: autoCaptureUnrecognizedCriticalChance as boolean,
    simulateStuckAttackSelection: simulateStuckAttackSelection as boolean,
    nextProjectNumber: nextProjectNumber as number,
    nextProjectGroupNumber: nextProjectGroupNumber as number,
    activeProjectId: activeProjectId as string | null,
    appTheme: appTheme as "light" | "dark" | "system" | null,
    appColorTheme: appColorTheme as AppColorTheme,
    servantPickerSettings: servantPickerSettings as ServantPickerSettings,
    skillEditorLayout: skillEditorLayout as "guided" | "simple",
    battleStartPanel: battleStartPanel as "operationLog" | "runStatus" | "none",
    projects: projects as Project[],
    projectCatalog: projectCatalog as ProjectCatalog,
    battleScenesByProject: battleScenesByProject as Map<string, BattleScene[]>,
    advancedBattleScenesByProject: advancedBattleScenesByProject as Map<string, AdvancedBattleScene[]>
  };
}

export const devState = createDevMockState();
