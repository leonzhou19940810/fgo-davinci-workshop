import { preview } from "./bondCalculator";
import type { ThresholdKey } from "../features/settings/recognitionSettingsModel";
import { createInitialProjectSlots } from "../features/team/projectSlots";
import type { AdvancedBattleScene, BattleScene } from "../types/command";
import type { ExportableConfigs } from "../types/dataManagement";
import type { FormationChange, OwnedGrandSlotChange, Project, ProjectSlot } from "../types/project";
import { recognitionSettings } from "./settings";
import type { InvokeArgs } from "./shared";
import { clone } from "./shared";
import { devState } from "./state";

function createProject(name: string, advancedMode = false, grandClass = "saber"): Project {
  const id = `dev-project-${devState.nextProjectNumber++}`;
  return {
    id,
    name,
    advancedMode,
    grandClass,
    supportServantId: null,
    supportServantVariantKey: null,
    supportGrandMode: advancedMode,
    supportGrandCraftEssenceIds: [null, null, null],
    supportGrandCraftEssenceIdLists: [[], [], []],
    supportGrandCraftEssenceMlbRequired: [true, true, true],
    supportGrandBondCeMode: "any",
    grandServants: [],
    repeatMission: false,
    repeatMode: "single",
    repeatCount: null,
    apRecoveryItems: [],
    slots: createInitialProjectSlots(),
  };
}

/** Browser stand-in for `change_formation`, without the command files. */
export function changeSlots(slots: ProjectSlot[], change: FormationChange): ProjectSlot[] {
  const next = clone(slots);
  const index = next.findIndex(slot => slot.id === change.slotId);
  const slot = next[index];
  if (!slot) throw new Error("编队位置已变化，请重新选择");
  switch (change.type) {
    case "move":
      next.splice(index, 1);
      next.splice(slots.findIndex(item => item.id === change.overSlotId), 0, slot);
      break;
    case "servant":
      if (slot.servantId !== change.servantId) {
        slot.ownedGrandMode = undefined;
        slot.ownedGrandBondCraftEssenceId = undefined;
        slot.ownedGrandCraftEssenceId = undefined;
      }
      slot.servantId = change.servantId;
      slot.servantVariantKey = change.servantVariantKey;
      break;
    case "craftEssences":
      slot.craftEssenceId = change.craftEssenceIds[0] ?? null;
      slot.craftEssenceIds = change.craftEssenceIds;
      slot.craftEssenceMultiSelect = slot.type === "support" && change.craftEssenceIds.length > 1;
      slot.craftEssenceMlbRequired = change.mlbRequired ?? slot.craftEssenceMlbRequired;
      break;
    case "mlbRequired":
      slot.craftEssenceMlbRequired = change.required;
  }
  return next;
}

function removeProjectFromCatalog(projectId: string) {
  devState.projectCatalog.ungroupedProjectIds = devState.projectCatalog.ungroupedProjectIds.filter(
    (existingId) => existingId !== projectId,
  );
  devState.projectCatalog.groups = devState.projectCatalog.groups.map((group) => ({
    ...group,
    projectIds: group.projectIds.filter((existingId) => existingId !== projectId),
  }));
}

function insertProjectIntoCatalog(projectId: string, groupId: string | null) {
  removeProjectFromCatalog(projectId);
  if (groupId == null) {
    devState.projectCatalog.ungroupedProjectIds.push(projectId);
    return;
  }
  const group = devState.projectCatalog.groups.find((item) => item.id === groupId);
  if (!group) throw new Error(`project group not found: ${groupId}`);
  group.projectIds.push(projectId);
}

function reorderCatalogIds(currentIds: string[], orderedIds: string[], label: string) {
  const current = new Set(currentIds);
  const ordered = new Set(orderedIds);
  if (
    currentIds.length !== orderedIds.length ||
    ordered.size !== orderedIds.length ||
    current.size !== ordered.size ||
    [...current].some((id) => !ordered.has(id))
  ) {
    throw new Error(`${label}排序内容与当前目录不一致`);
  }
  return [...orderedIds];
}

export async function invokeProjectsMock<T>(cmd: string, args: InvokeArgs): Promise<T> {
  switch (cmd) {
    case "get_team_verification":
      return null as T;
    case "ensure_default_project":
      if (devState.projects.length === 0) {
        const project = createProject("默认队伍");
        devState.projects.push(project);
        insertProjectIntoCatalog(project.id, null);
        devState.activeProjectId = project.id;
      }
      return null as T;
    case "list_projects":
      return clone(devState.projects) as T;
    case "get_project_catalog":
      return clone(devState.projectCatalog) as T;
    case "create_project_group": {
      const name = String(args.name ?? "").trim();
      if (!name) throw new Error("分组名称不能为空");
      if (devState.projectCatalog.groups.some((group) => group.name === name)) {
        throw new Error(`分组「${name}」已存在`);
      }
      devState.projectCatalog.groups.push({
        id: `dev-group-${devState.nextProjectGroupNumber++}`,
        name,
        projectIds: [],
      });
      return clone(devState.projectCatalog) as T;
    }
    case "rename_project_group": {
      const groupId = String(args.groupId ?? "");
      const name = String(args.name ?? "").trim();
      if (!name) throw new Error("分组名称不能为空");
      const group = devState.projectCatalog.groups.find((item) => item.id === groupId);
      if (!group) throw new Error(`project group not found: ${groupId}`);
      if (devState.projectCatalog.groups.some((item) => item.id !== groupId && item.name === name)) {
        throw new Error(`分组「${name}」已存在`);
      }
      group.name = name;
      return clone(devState.projectCatalog) as T;
    }
    case "delete_project_group": {
      const groupId = String(args.groupId ?? "");
      const index = devState.projectCatalog.groups.findIndex((group) => group.id === groupId);
      if (index < 0) throw new Error(`project group not found: ${groupId}`);
      const [group] = devState.projectCatalog.groups.splice(index, 1);
      devState.projectCatalog.ungroupedProjectIds.push(...group.projectIds);
      return clone(devState.projectCatalog) as T;
    }
    case "move_project_to_group": {
      const projectId = String(args.projectId ?? "");
      const groupId = typeof args.groupId === "string" ? args.groupId : null;
      if (!devState.projects.some((project) => project.id === projectId)) {
        throw new Error(`project not found: ${projectId}`);
      }
      insertProjectIntoCatalog(projectId, groupId);
      return clone(devState.projectCatalog) as T;
    }
    case "reorder_project_groups": {
      const groupIds = args.groupIds as string[];
      const ordered = reorderCatalogIds(
        devState.projectCatalog.groups.map((group) => group.id),
        groupIds,
        "分组",
      );
      const positions = new Map(ordered.map((id, index) => [id, index]));
      devState.projectCatalog.groups.sort(
        (left, right) => (positions.get(left.id) ?? 0) - (positions.get(right.id) ?? 0),
      );
      return clone(devState.projectCatalog) as T;
    }
    case "reorder_projects_in_group": {
      const groupId = typeof args.groupId === "string" ? args.groupId : null;
      const projectIds = args.projectIds as string[];
      if (groupId == null) {
        devState.projectCatalog.ungroupedProjectIds = reorderCatalogIds(
          devState.projectCatalog.ungroupedProjectIds,
          projectIds,
          "队伍",
        );
      } else {
        const group = devState.projectCatalog.groups.find((item) => item.id === groupId);
        if (!group) throw new Error(`project group not found: ${groupId}`);
        group.projectIds = reorderCatalogIds(group.projectIds, projectIds, "队伍");
      }
      return clone(devState.projectCatalog) as T;
    }
    case "get_grand_class_definitions":
      return [
        { id: "saber", label: "剑阶冠位", servantClass: "Saber", roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }], cardPriorityEnabled: true, autoOrderChangeRoles: ["main"], validationMessage: "戴冠战需要选择 1 到 2 名冠位从者" },
        {
          id: "archer",
          label: "弓阶冠位",
          servantClass: "Archer",
          roles: [
            { role: "main", label: "主", required: true },
            { role: "deputy", label: "副", required: false },
          ],
          cardPriorityEnabled: false,
          autoOrderChangeRoles: ["main"],
          validationMessage: "弓阶戴冠战需要选择主冠位，副冠位可选",
        },
        { id: "lancer", label: "枪阶冠位", servantClass: "Lancer", roles: [{ role: "single", label: "单体", required: true }, { role: "aoe", label: "光炮", required: true }], cardPriorityEnabled: false, autoOrderChangeRoles: ["single", "aoe"], validationMessage: "枪阶戴冠战需要分别选择单体和光炮从者" },
        { id: "rider", label: "骑阶冠位", servantClass: "Rider", roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }], cardPriorityEnabled: false, autoOrderChangeRoles: ["main"], validationMessage: "骑阶戴冠战需要选择 1 到 2 名冠位从者" },
        {
          id: "caster",
          label: "术阶冠位",
          servantClass: "Caster",
          roles: [
            { role: "main", label: "主", required: true },
            { role: "deputy", label: "副", required: false },
          ],
          cardPriorityEnabled: false,
          autoOrderChangeRoles: ["main"],
          validationMessage: "术阶戴冠战需要选择主冠位，副冠位可选",
        },
        { id: "berserker", label: "狂阶冠位", servantClass: "Berserker", roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }], cardPriorityEnabled: true, autoOrderChangeRoles: ["main"], validationMessage: "戴冠战需要选择 1 到 2 名冠位从者" },
        { id: "extra1Fire", label: "Extra1 · 火", servantClass: "Extra1", selectionGroup: "extra1", selectionGroupLabel: "额外职阶 Ⅰ 冠位", selectionOptionLabel: "火", roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }], cardPriorityEnabled: false, autoOrderChangeRoles: ["main"], validationMessage: "Extra1 · 火戴冠战需要选择主冠位，副冠位可选" },
        { id: "extra1Earth", label: "Extra1 · 地", servantClass: "Extra1", selectionGroup: "extra1", selectionGroupLabel: "额外职阶 Ⅰ 冠位", selectionOptionLabel: "地", roles: [{ role: "aoe", label: "光炮", required: true }, { role: "single", label: "单体", required: false }], cardPriorityEnabled: false, autoOrderChangeRoles: ["aoe", "single"], validationMessage: "Extra1 · 地戴冠战需要选择光炮从者，单体从者可选" },
        { id: "extra2Wind", label: "Extra2 · 风", servantClass: "Extra2", selectionGroup: "extra2", selectionGroupLabel: "额外职阶 Ⅱ 冠位", selectionOptionLabel: "风", roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }], cardPriorityEnabled: false, autoOrderChangeRoles: ["main"], validationMessage: "Extra2 · 风戴冠战需要选择主冠位，副冠位可选" },
        { id: "extra2Water", label: "Extra2 · 水", servantClass: "Extra2", selectionGroup: "extra2", selectionGroupLabel: "额外职阶 Ⅱ 冠位", selectionOptionLabel: "水", roles: [{ role: "aoe", label: "光炮", required: true }, { role: "single", label: "单体", required: false }], cardPriorityEnabled: false, autoOrderChangeRoles: ["aoe", "single"], validationMessage: "Extra2 · 水戴冠战需要选择光炮从者，单体从者可选" },
      ] as T;
    case "get_active_project_id":
      return devState.activeProjectId as T;
    case "set_active_project_id":
      devState.activeProjectId =
        typeof args.activeProjectId === "string" ? args.activeProjectId : null;
      return null as T;
    case "create_project": {
      const groupId = typeof args.groupId === "string" ? args.groupId : null;
      if (groupId != null && !devState.projectCatalog.groups.some((group) => group.id === groupId)) {
        throw new Error(`project group not found: ${groupId}`);
      }
      const project = createProject(
        String(args.name ?? `模拟队伍 ${devState.nextProjectNumber}`),
        args.advancedMode === true,
        typeof args.grandClass === "string" ? args.grandClass : undefined,
      );
      devState.projects = [...devState.projects, project];
      insertProjectIntoCatalog(project.id, groupId);
      devState.activeProjectId = project.id;
      return clone(project) as T;
    }
    case "duplicate_project": {
      const source = devState.projects.find((project) => project.id === args.sourceId);
      if (!source) {
        return null as T;
      }
      const project: Project = {
        ...clone(source),
        id: `dev-project-${devState.nextProjectNumber++}`,
        name: String(args.name ?? `${source.name} 副本`),
      };
      devState.projects = [...devState.projects, project];
      const sourceGroupId =
        devState.projectCatalog.groups.find((group) => group.projectIds.includes(source.id))?.id ?? null;
      insertProjectIntoCatalog(project.id, sourceGroupId);
      devState.activeProjectId = project.id;
      devState.battleScenesByProject.set(
        project.id,
        clone(devState.battleScenesByProject.get(source.id) ?? [])
      );
      devState.advancedBattleScenesByProject.set(
        project.id,
        clone(devState.advancedBattleScenesByProject.get(source.id) ?? [])
      );
      return clone(project) as T;
    }
    case "update_project": {
      const project = clone(args.project as Project);
      const previous = devState.projects.find((item) => item.id === project.id);
      project.slots = clone(previous?.slots ?? project.slots);
      devState.projects = devState.projects.map((item) => (item.id === project.id ? clone(project) : item));
      return clone(project) as T;
    }
    case "change_formation": {
      const project = devState.projects.find((item) => item.id === args.projectId);
      if (!project) throw new Error("队伍不存在，请重新选择");
      project.slots = changeSlots(project.slots, args.change as FormationChange);
      return clone(project) as T;
    }
    case "update_owned_grand_slot": {
      const project = devState.projects.find((item) => item.id === args.projectId);
      const slot = project?.slots.find((item) =>
        item.id === args.slotId && item.type === "servant" && item.servantId === args.servantId,
      );
      if (!project || !slot) throw new Error("从者已更换，请重新打开编队设置");
      const change = args.change as OwnedGrandSlotChange;
      if (change.type === "mode") slot.ownedGrandMode = change.enabled;
      else if (change.type === "bondCraftEssence") slot.ownedGrandBondCraftEssenceId = change.craftEssenceId;
      else slot.ownedGrandCraftEssenceId = change.craftEssenceId;
      return clone(project) as T;
    }
    case "list_team_autofill_sources":
      return preview.history.records.map(r => ({ ...r, server: preview.snapshot?.server })) as T;
    case "get_project_recognition_settings": {
      const project = devState.projects.find((item) => item.id === args.projectId);
      if (!project) throw new Error(`project not found: ${args.projectId}`);
      return { ...recognitionSettings(), ...project.recognitionSettings } as T;
    }
    case "set_project_recognition_threshold": {
      const project = devState.projects.find((item) => item.id === args.projectId);
      if (!project) throw new Error(`project not found: ${args.projectId}`);
      const key = args.key as ThresholdKey;
      const settings = { ...project.recognitionSettings };
      if (args.value == null) delete settings[key];
      else settings[key] = Number(args.value);
      project.recognitionSettings = Object.keys(settings).length ? settings : null;
      return clone(project) as T;
    }
    case "delete_project":
      devState.projects = devState.projects.filter((project) => project.id !== args.id);
      removeProjectFromCatalog(String(args.id));
      if (devState.activeProjectId === args.id) {
        devState.activeProjectId = devState.projects[0]?.id ?? null;
      }
      devState.battleScenesByProject.delete(String(args.id));
      devState.advancedBattleScenesByProject.delete(String(args.id));
      return null as T;
    case "load_battle_scenes":
      return clone(devState.battleScenesByProject.get(String(args.projectId)) ?? []) as T;
    case "save_battle_scenes":
      devState.battleScenesByProject.set(String(args.projectId), clone(args.scenes as BattleScene[]));
      return null as T;
    case "load_advanced_battle_scenes":
      return clone(devState.advancedBattleScenesByProject.get(String(args.projectId)) ?? []) as T;
    case "save_advanced_battle_scenes":
      devState.advancedBattleScenesByProject.set(
        String(args.projectId),
        clone(args.scenes as AdvancedBattleScene[])
      );
      return null as T;
    case "list_exportable_configs": {
      const configsById = new Map(
        devState.projects.map((project) => [
          project.id,
          {
            id: project.id,
            name: project.name,
            advancedMode: project.advancedMode === true,
            battleSceneCount: devState.battleScenesByProject.get(project.id)?.length ?? 0,
            advancedBattleSceneCount:
              devState.advancedBattleScenesByProject.get(project.id)?.length ?? 0,
          },
        ]),
      );
      const sections: ExportableConfigs["sections"] = [
        {
          groupId: null,
          name: "未分组",
          configs: devState.projectCatalog.ungroupedProjectIds.flatMap((id) => {
            const config = configsById.get(id);
            if (!config) return [];
            configsById.delete(id);
            return [config];
          }),
        },
        ...devState.projectCatalog.groups.map((group) => ({
          groupId: group.id,
          name: group.name,
          configs: group.projectIds.flatMap((id) => {
            const config = configsById.get(id);
            if (!config) return [];
            configsById.delete(id);
            return [config];
          }),
        })),
      ];
      sections[0].configs.push(...configsById.values());
      return { sections, catalogWarning: null } as T;
    }
    case "export_configs":
      return {
        filePath: "/tmp/mash-config-dev.mashconfig.zip",
        exportedCount: Array.isArray(args.projectIds) ? args.projectIds.length : 0,
      } as T;
    case "pick_config_import_file":
      return "/tmp/mash-config-dev.mashconfig.json" as T;
    case "preview_config_import":
      return {
        fileName: "mash-config-dev.mashconfig.json",
        validConfigs: [
          {
            importKey: "0",
            sourceName: "示例配置",
            targetName: "示例配置（导入）",
            advancedMode: false,
            battleSceneCount: 1,
            advancedBattleSceneCount: 0,
          },
        ],
        invalidItems: [],
      } as T;
    case "import_configurations":
      return { importedProjects: [] } as T;
    default: throw new Error(`开发模式暂未模拟 Tauri 命令：${cmd}`);
  }
}
