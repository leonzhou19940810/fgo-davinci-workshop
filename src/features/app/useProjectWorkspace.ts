import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke, listen } from "../../tauri";
import {
  normalizeBattleStartPanel,
  type BattleStartPanel,
  type SkillEditorLayout
} from "../../types/appUiSettings";
import type { AdvancedBattleScene, BattleScene } from "../../types/command";
import type { CraftEssence } from "../../types/craftEssence";
import type {
  GrandClass,
  GrandClassDefinition,
  OwnedGrandSlotChange,
  Project,
  ProjectCatalog,
  ProjectSlot,
} from "../../types/project";
import type { Servant } from "../../types/servant";
import { relocateGrandCardStrategySlots, relocateGrandServants } from "../advanced/grandRuleSlots";
import type { ProjectSaveQueue, OperationKeys } from "../projects/projectSaveQueue";
import type { ThresholdKey } from "../settings/recognitionSettingsModel";
import type { SlotItem } from "../team/ContentGrid";
import {
  derivePartyLineup,
  derivePartyMembers,
  derivePartyServants,
  relocateAdvancedBattleSceneMembers,
  relocateBattleSceneMembers
} from "../team/partyServants";
import { createInitialProjectSlots } from "../team/projectSlots";

export function useProjectWorkspace({
  activeProjectId,
  activeProjectIdRef,
  craftEssences,
  projectRefreshIdRef,
  projectWrites,
  projects,
  servants,
  setActiveProjectId,
  setBattleStartPanel,
  setGrandClassDefinitions,
  setProjectCatalog,
  setSkillEditorLayout,
  startupReady
}: {
  activeProjectId: string | null;
  activeProjectIdRef: React.MutableRefObject<string | null>;
  craftEssences: CraftEssence[];
  projectRefreshIdRef: React.MutableRefObject<number>;
  projectWrites: ProjectSaveQueue;
  projects: Project[];
  servants: Servant[];
  setActiveProjectId: React.Dispatch<React.SetStateAction<string | null>>;
  setBattleStartPanel: React.Dispatch<React.SetStateAction<BattleStartPanel>>;
  setGrandClassDefinitions: React.Dispatch<React.SetStateAction<GrandClassDefinition[]>>;
  setProjectCatalog: React.Dispatch<React.SetStateAction<ProjectCatalog>>;
  setSkillEditorLayout: React.Dispatch<React.SetStateAction<SkillEditorLayout>>;
  startupReady: boolean;
}) {
  const [projectsLoaded, setProjectsLoaded] = useState(false);
  const [projectError, setProjectError] = useState<string | null>(null);
  const persistActiveProjectId = useCallback((id: string | null) => {
    void invoke("set_active_project_id", { activeProjectId: id }).catch(console.error);
  }, []);

  const handleProjectSelect = useCallback(
    (id: string | null) => {
      activeProjectIdRef.current = id;
      setProjectError(null);
      setActiveProjectId(id);
      persistActiveProjectId(id);
    },
    [activeProjectIdRef, persistActiveProjectId, setActiveProjectId]
  );

  const refreshProjects = useCallback(async () => {
    const refreshId = ++projectRefreshIdRef.current;
    const since = projectWrites.checkpoint();
    const [loaded, catalog, savedActiveProjectId, definitions] = await Promise.all([
      invoke<Project[]>("list_projects"),
      invoke<ProjectCatalog>("get_project_catalog"),
      invoke<string | null>("get_active_project_id"),
      invoke<GrandClassDefinition[]>("get_grand_class_definitions"),
    ]);
    if (refreshId !== projectRefreshIdRef.current) return;
    setProjectError(null);
    setProjectsLoaded(true);
    projectWrites.refresh(loaded, since);
    const list = projectWrites.snapshot();
    setProjectCatalog(
      catalog ?? {
        schemaVersion: 1,
        groups: [],
        ungroupedProjectIds: list.map((project) => project.id),
      },
    );
    setGrandClassDefinitions(definitions ?? []);
    const currentId = activeProjectIdRef.current;
    if (currentId != null && list.some((project) => project.id === currentId)) return;
    const savedProject = list.find((project) => project.id === savedActiveProjectId);
    const nextId = savedProject?.id ?? list[0]?.id ?? null;
    activeProjectIdRef.current = nextId;
    setActiveProjectId(nextId);
    if (nextId !== savedActiveProjectId) {
      persistActiveProjectId(nextId);
    }
  }, [activeProjectIdRef, persistActiveProjectId, projectRefreshIdRef, setActiveProjectId, setGrandClassDefinitions, setProjectCatalog, projectWrites]);

  // Load the project list at startup so the team-builder can read/write
  // `supportServantId` directly off the active project. The active project id
  // is also backend-owned, so app restarts reopen the last chosen lineup.
  const reportFailure = useCallback((action: string) => (error: unknown) => {
    console.error(error);
    setProjectError(`${action}失败：${String(error)}`);
  }, []);
  const loadProjects = useCallback(() => {
    invoke("ensure_default_project").then(refreshProjects)
      .catch(reportFailure("读取队伍"));
  }, [refreshProjects, reportFailure]);
  useEffect(() => {
    if (startupReady) loadProjects();
  }, [loadProjects, startupReady]);

  useEffect(() => {
    if (!startupReady) return;
    const unlisten = listen("external-projects-updated", () => {
      void refreshProjects().catch(console.error);
    });
    return () => { void unlisten.then((fn) => fn()); };
  }, [refreshProjects, startupReady]);

  useEffect(() => {
    void invoke<SkillEditorLayout>("get_skill_editor_layout")
      .then(value => { if (value === "guided" || value === "simple") setSkillEditorLayout(value); })
      .catch(console.error);
    void invoke<BattleStartPanel>("get_battle_start_panel")
      .then((value) => setBattleStartPanel(normalizeBattleStartPanel(value)))
      .catch(console.error);
  }, [setBattleStartPanel, setSkillEditorLayout]);

  const activeProject = useMemo(
    () => projects.find((p) => p.id === activeProjectId) ?? null,
    [projects, activeProjectId]
  );

  const handleUpdateProject = projectWrites.patch;

  const handleClearSupportServant = useCallback(async (projectId: string) => {
    await projectWrites.command(projectId, "support:servant", () =>
      invoke<Project>("clear_support_servant", { projectId }));
  }, [projectWrites]);

  const handleDeleteSlotServant = useCallback(async (projectId: string, slotId: string) => {
    await projectWrites.command(projectId, `slot:${slotId}:delete`, async () => {
      const { project } = await invoke<{ project: Project }>("delete_slot_servant", { projectId, slotId });
      return project;
    });
  }, [projectWrites]);

  const handleSaveProjectThreshold = useCallback(async (projectId: string, key: ThresholdKey, value: number | null) => {
    await projectWrites.command(projectId, `threshold:${key}`, () =>
      invoke<Project>("set_project_recognition_threshold", { projectId, key, value }));
  }, [projectWrites]);

  const handleUpdateOwnedGrandSlot = useCallback(async (
    projectId: string, slotId: string, servantId: number, change: OwnedGrandSlotChange,
  ) => {
    await projectWrites.command(projectId, `owned-grand:${slotId}:${change.type}`, () =>
      invoke<Project>("update_owned_grand_slot", { projectId, slotId, servantId, change }));
  }, [projectWrites]);

  // Derive the SlotItem array shown by ContentGrid from the active project.
  // The backend owns slot order + servant ids; here we just rehydrate the
  // referenced Servant objects so the UI can render names/classes/rarity.
  // When no project is active we fall back to the empty default layout so
  // the grid still renders (selections are no-ops in that case).
  const slotsForProject = useCallback((project: Project | null): SlotItem[] => {
    const raw = project?.slots ?? createInitialProjectSlots();
    return raw.map((s) => {
      const craftEssenceIds = Array.from(
        new Set(
          (s.craftEssenceIds?.length
            ? s.craftEssenceIds
            : s.craftEssenceId != null
              ? [s.craftEssenceId]
              : []
          ).slice(0, 10)
        )
      );
      const slotCraftEssences = craftEssenceIds
        .map((id) => craftEssences.find((ce) => ce.id === id) ?? null)
        .filter((ce): ce is CraftEssence => ce != null);
      return {
        id: s.id,
        type: s.type,
        servant:
          s.servantId != null
            ? (servants.find((sv) => sv.variantKey === s.servantVariantKey) ??
              servants.find((sv) => sv.id === s.servantId) ??
              null)
            : null,
        craftEssence: slotCraftEssences[0] ?? null,
        craftEssences: slotCraftEssences,
        craftEssenceIds,
        craftEssenceMultiSelect: s.craftEssenceMultiSelect ?? false,
        craftEssenceMlbRequired: s.craftEssenceMlbRequired ?? true,
      };
    });
  }, [servants, craftEssences]);
  const slots = useMemo(() => slotsForProject(activeProject), [activeProject, slotsForProject]);

  // Read the formation only when its turn comes. The project save and scene
  // relocation belong to the same queued operation, with no nested enqueue.
  const handleSlotsChange = useCallback((keys: OperationKeys, change: (current: SlotItem[]) => SlotItem[]) => {
    if (activeProjectId == null) return;
    void projectWrites.formation(activeProjectId, keys, latest => {
      const current = slotsForProject(latest);
      const next = change(current);
      const projectSlots = next.map((s) => {
        const original = latest.slots.find(slot => slot.id === s.id);
        const previous = current.find(slot => slot.id === s.id);
        if (original && previous === s) return original;
        const updated: ProjectSlot = original ? { ...original } : { id: s.id, type: s.type, servantId: null };
        if (s.servant !== previous?.servant) {
          updated.servantId = s.servant?.id ?? null;
          updated.servantVariantKey = s.servant?.variantKey ?? null;
        }
        // Only a list edit supplies a new ID array. Neither the filtered
        // catalog nor an MLB-only edit should rewrite even legacy ID fields.
        if (s.craftEssenceIds && s.craftEssenceIds !== previous?.craftEssenceIds) {
          updated.craftEssenceId = s.craftEssenceIds[0] ?? null;
          updated.craftEssenceIds = s.craftEssenceIds;
          updated.craftEssenceMultiSelect = s.type === "support" && s.craftEssenceIds.length > 1;
        }
        if (s.craftEssenceMlbRequired !== previous?.craftEssenceMlbRequired) {
          updated.craftEssenceMlbRequired = s.craftEssenceMlbRequired;
        }
        return updated;
      });
      const grandCardStrategy = latest.grandCardStrategy
        ? relocateGrandCardStrategySlots(
          latest.grandCardStrategy,
          next,
          latest.supportServantId
        )
        : latest.grandCardStrategy;
      const grandServants = relocateGrandServants(
        latest.grandServants,
        next,
        latest.supportServantId
      );
      const previousPartyMembers = derivePartyMembers(current, latest, servants);
      const nextPartyMembers = derivePartyMembers(
        next, { ...latest, slots: projectSlots }, servants
      );
      return {
        fields: { slots: projectSlots, grandCardStrategy, grandServants },
        relocate: async () => {
          const results = await Promise.allSettled([
            invoke<AdvancedBattleScene[]>("load_advanced_battle_scenes", { projectId: latest.id })
              .then((scenes) => {
                if (scenes.length === 0) return;
                return invoke("save_advanced_battle_scenes", {
                  projectId: latest.id,
                  scenes: scenes.map((scene) => {
                    const relocated = relocateAdvancedBattleSceneMembers(scene, previousPartyMembers, nextPartyMembers);
                    return {
                      ...relocated,
                      turns: relocated.turns?.map(turn => ({
                        ...turn,
                        grandCardStrategy: relocateGrandCardStrategySlots(
                          turn.grandCardStrategy, next, latest.supportServantId
                        ),
                      })),
                    };
                  }),
                });
              }),
            invoke<BattleScene[]>("load_battle_scenes", { projectId: latest.id })
              .then((scenes) => {
                if (scenes.length === 0) return;
                return invoke("save_battle_scenes", {
                  projectId: latest.id,
                  scenes: scenes.map((scene) => relocateBattleSceneMembers(scene, previousPartyMembers, nextPartyMembers)),
                });
              }),
          ]);
          const failed = results.find((result) => result.status === "rejected");
          if (failed?.status === "rejected") throw failed.reason;
        },
      };
    }).catch(console.error);
  }, [activeProjectId, projectWrites, servants, slotsForProject]);

  const partyServants = useMemo(
    () => derivePartyServants(slots, activeProject, servants),
    [slots, activeProject, servants]
  );
  const partyLineup = useMemo(
    () => derivePartyLineup(slots, activeProject, servants),
    [slots, activeProject, servants]
  );
  const partyMembers = useMemo(
    () => derivePartyMembers(slots, activeProject, servants),
    [slots, activeProject, servants]
  );

  // Stable list of front-line servant ids (deduped, drops nulls). Fed to
  // the Debug page so its "候选从者 id" input pre-fills with the same
  // candidate set the runner would use during `handle_attack`, instead of
  // making the user manually paste ids before the face-matcher will do
  // anything.
  const partyServantIds = useMemo(() => {
    const seen = new Set<number>();
    const ids: number[] = [];
    for (const s of partyServants) {
      if (s && !seen.has(s.id)) {
        seen.add(s.id);
        ids.push(s.id);
      }
    }
    return ids;
  }, [partyServants]);

  // Project create/delete used to live inside `Sidebar`; with the
  // sidebar now reduced to action buttons, the picker moves to the
  // `<ProjectBar/>` ribbon above the team grid and the mutations live
  // here so both `App` and `ProjectBar` mutate the same lifted state.
  const refreshProjectCatalog = useCallback(async () => {
    const catalog = await invoke<ProjectCatalog>("get_project_catalog");
    setProjectCatalog(catalog);
  }, [setProjectCatalog]);

  const handleCreateProject = useCallback((
    name: string,
    advancedMode = false,
    grandClass: GrandClass = "saber",
    groupId: string | null = null,
  ) => {
    setProjectError(null);
    invoke<Project>("create_project", { name, advancedMode, grandClass, groupId })
      .then((p) => {
        projectWrites.add(p);
        handleProjectSelect(p.id);
        void refreshProjectCatalog();
      })
      .catch(reportFailure("新建队伍"));
  }, [handleProjectSelect, refreshProjectCatalog, projectWrites, reportFailure]);

  const handleRenameProject = useCallback(
    (id: string, name: string) => {
      const project = projects.find((p) => p.id === id);
      if (!project) return;
      void handleUpdateProject(id, "name", () => ({ name })).catch(console.error);
    },
    [handleUpdateProject, projects]
  );

  const handleDuplicateProject = useCallback((id: string, name: string) => {
    setProjectError(null);
    projectWrites.wait(id).then(() => invoke<Project>("duplicate_project", { sourceId: id, name }))
      .then((p) => {
        projectWrites.add(p);
        handleProjectSelect(p.id);
        void refreshProjectCatalog();
      })
      .catch(reportFailure("复制队伍"));
  }, [handleProjectSelect, refreshProjectCatalog, projectWrites, reportFailure]);

  const handleDeleteProject = useCallback(
    (id: string) => {
      setProjectError(null);
      projectWrites.drain(id).then(() => invoke("delete_project", { id }))
        .then(() => {
          projectWrites.remove(id);
          if (activeProjectIdRef.current === id) handleProjectSelect(projectWrites.snapshot()[0]?.id ?? null);
          void refreshProjectCatalog();
        })
        .catch(reportFailure("删除队伍"));
    },
    [activeProjectIdRef, handleProjectSelect, refreshProjectCatalog, projectWrites, reportFailure]
  );

  const handleCreateProjectGroup = useCallback(async (name: string) => {
    const catalog = await invoke<ProjectCatalog>("create_project_group", { name });
    setProjectCatalog(catalog);
  }, [setProjectCatalog]);

  const handleRenameProjectGroup = useCallback(async (groupId: string, name: string) => {
    const catalog = await invoke<ProjectCatalog>("rename_project_group", { groupId, name });
    setProjectCatalog(catalog);
  }, [setProjectCatalog]);

  const handleDeleteProjectGroup = useCallback(async (groupId: string) => {
    const catalog = await invoke<ProjectCatalog>("delete_project_group", { groupId });
    setProjectCatalog(catalog);
  }, [setProjectCatalog]);

  const handleMoveProjectToGroup = useCallback(
    async (projectId: string, groupId: string | null) => {
      const catalog = await invoke<ProjectCatalog>("move_project_to_group", {
        projectId,
        groupId,
      });
      setProjectCatalog(catalog);
    },
    [setProjectCatalog],
  );

  const handleReorderProjectGroups = useCallback(async (groupIds: string[]) => {
    const catalog = await invoke<ProjectCatalog>("reorder_project_groups", { groupIds });
    setProjectCatalog(catalog);
  }, [setProjectCatalog]);

  const handleReorderProjectsInGroup = useCallback(
    async (groupId: string | null, projectIds: string[]) => {
      const catalog = await invoke<ProjectCatalog>("reorder_projects_in_group", {
        groupId,
        projectIds,
      });
      setProjectCatalog(catalog);
    },
    [setProjectCatalog],
  );
  return {
    activeProject,
    handleClearSupportServant,
    handleCreateProject,
    handleCreateProjectGroup,
    handleDeleteProject,
    handleDeleteProjectGroup,
    handleDeleteSlotServant,
    handleDuplicateProject,
    handleMoveProjectToGroup,
    handleProjectSelect,
    handleRenameProject,
    handleRenameProjectGroup,
    handleReorderProjectGroups,
    handleReorderProjectsInGroup,
    handleSaveProjectThreshold,
    handleSlotsChange,
    handleUpdateOwnedGrandSlot,
    handleUpdateProject,
    loadProjects,
    partyLineup,
    partyMembers,
    partyServantIds,
    projectError,
    projectsLoaded,
    refreshProjectCatalog,
    refreshProjects,
    slots
  };
}
