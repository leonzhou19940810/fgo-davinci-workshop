import { useCallback, useEffect, useMemo } from "react";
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
} from "../../types/project";
import type { Servant } from "../../types/servant";
import { relocateGrandCardStrategySlots, relocateGrandServants } from "../advanced/grandRuleSlots";
import { PendingProjectWrites } from "../projects/pendingProjectWrites";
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
  setProjects,
  setSkillEditorLayout,
  startupReady
}: {
  activeProjectId: string | null;
  activeProjectIdRef: React.MutableRefObject<string | null>;
  craftEssences: CraftEssence[];
  projectRefreshIdRef: React.MutableRefObject<number>;
  projectWrites: React.MutableRefObject<PendingProjectWrites>;
  projects: Project[];
  servants: Servant[];
  setActiveProjectId: React.Dispatch<React.SetStateAction<string | null>>;
  setBattleStartPanel: React.Dispatch<React.SetStateAction<BattleStartPanel>>;
  setGrandClassDefinitions: React.Dispatch<React.SetStateAction<GrandClassDefinition[]>>;
  setProjectCatalog: React.Dispatch<React.SetStateAction<ProjectCatalog>>;
  setProjects: React.Dispatch<React.SetStateAction<Project[]>>;
  setSkillEditorLayout: React.Dispatch<React.SetStateAction<SkillEditorLayout>>;
  startupReady: boolean;
}) {
  const persistActiveProjectId = useCallback((id: string | null) => {
    void invoke("set_active_project_id", { activeProjectId: id }).catch(console.error);
  }, []);

  const handleProjectSelect = useCallback(
    (id: string | null) => {
      activeProjectIdRef.current = id;
      setActiveProjectId(id);
      persistActiveProjectId(id);
    },
    [activeProjectIdRef, persistActiveProjectId, setActiveProjectId]
  );

  const refreshProjects = useCallback(async () => {
    const refreshId = ++projectRefreshIdRef.current;
    const [list, catalog, savedActiveProjectId, definitions] = await Promise.all([
      invoke<Project[]>("list_projects"),
      invoke<ProjectCatalog>("get_project_catalog"),
      invoke<string | null>("get_active_project_id"),
      invoke<GrandClassDefinition[]>("get_grand_class_definitions"),
    ]);
    if (refreshId !== projectRefreshIdRef.current) return;
    setProjects(list);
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
  }, [activeProjectIdRef, persistActiveProjectId, projectRefreshIdRef, setActiveProjectId, setGrandClassDefinitions, setProjectCatalog, setProjects]);

  // Load the project list at startup so the team-builder can read/write
  // `supportServantId` directly off the active project. The active project id
  // is also backend-owned, so app restarts reopen the last chosen lineup.
  useEffect(() => {
    if (!startupReady) return;
    void invoke("ensure_default_project").then(refreshProjects).catch(console.error);
  }, [refreshProjects, startupReady]);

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

  // Persist a project mutation through the backend and refresh local state.
  // The team-builder support slot and party slots both flow through this.
  const handleUpdateProject = useCallback((next: Project) =>
    projectWrites.current.track(next.id, "project", async () => {
      const saved = await invoke<Project>("update_project", { project: next });
      setProjects((prev) => prev.map((p) => (p.id === saved.id ? saved : p)));
    }), [projectWrites, setProjects]);

  const handleClearSupportServant = useCallback((projectId: string) =>
    projectWrites.current.track(projectId, "project", async () => {
      const saved = await invoke<Project>("clear_support_servant", { projectId });
      setProjects((prev) => prev.map((p) => p.id === saved.id ? saved : p));
    }), [projectWrites, setProjects]);

  const handleSaveProjectThreshold = useCallback((projectId: string, key: ThresholdKey, value: number | null) =>
    projectWrites.current.track(projectId, `threshold:${key}`, async () => {
      const saved = await invoke<Project>("set_project_recognition_threshold", { projectId, key, value });
      setProjects((prev) => prev.map((project) => project.id === saved.id ? saved : project));
    }), [projectWrites, setProjects]);

  const handleUpdateOwnedGrandSlot = useCallback((
    projectId: string, slotId: string, servantId: number, change: OwnedGrandSlotChange,
  ) => projectWrites.current.track(projectId, `owned-grand:${slotId}:${change.type}`, async () => {
    const saved = await invoke<Project>("update_owned_grand_slot", {
      projectId, slotId, servantId, change,
    });
    setProjects((prev) => prev.map((project) => project.id === saved.id ? saved : project));
  }), [projectWrites, setProjects]);

  // Derive the SlotItem array shown by ContentGrid from the active project.
  // The backend owns slot order + servant ids; here we just rehydrate the
  // referenced Servant objects so the UI can render names/classes/rarity.
  // When no project is active we fall back to the empty default layout so
  // the grid still renders (selections are no-ops in that case).
  const slots = useMemo<SlotItem[]>(() => {
    const raw = activeProject?.slots ?? createInitialProjectSlots();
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
        craftEssenceMultiSelect: s.craftEssenceMultiSelect ?? false,
        craftEssenceMlbRequired: s.craftEssenceMlbRequired ?? true,
      };
    });
  }, [activeProject, servants, craftEssences]);

  // Persist any slot mutation (drag-reorder or selection from the dialog)
  // back onto the project. ContentGrid still receives a synchronous-looking
  // setter so its DnD/select code stays unchanged.
  const handleSlotsChange = useCallback(
    (next: SlotItem[]) => {
      if (!activeProject) return;
      const projectSlots = next.map((s) => {
        const craftEssenceIds = Array.from(
          new Set(
            (s.craftEssences?.length
              ? s.craftEssences.map((ce) => ce.id)
              : s.craftEssence
                ? [s.craftEssence.id]
                : []
            ).slice(0, 10)
          )
        );
        return {
          id: s.id,
          type: s.type,
          servantId: s.servant?.id ?? null,
          servantVariantKey: s.servant?.variantKey ?? null,
          craftEssenceId: craftEssenceIds[0] ?? null,
          craftEssenceIds,
          craftEssenceMultiSelect:
            s.type === "support" && (s.craftEssenceMultiSelect ?? false),
          craftEssenceMlbRequired: s.craftEssenceMlbRequired ?? true,
        };
      });
      const grandCardStrategy = activeProject.grandCardStrategy
        ? relocateGrandCardStrategySlots(
          activeProject.grandCardStrategy,
          next,
          activeProject.supportServantId
        )
        : activeProject.grandCardStrategy;
      const grandServants = relocateGrandServants(
        activeProject.grandServants,
        next,
        activeProject.supportServantId
      );
      const previousPartyMembers = derivePartyMembers(slots, activeProject, servants);
      const nextPartyMembers = derivePartyMembers(
        next, { ...activeProject, slots: projectSlots }, servants
      );
      void projectWrites.current.track(activeProject.id, "formation", async () => {
        const results = await Promise.allSettled([
          handleUpdateProject({ ...activeProject, slots: projectSlots, grandCardStrategy, grandServants }),
          invoke<AdvancedBattleScene[]>("load_advanced_battle_scenes", { projectId: activeProject.id })
            .then((scenes) => {
              if (scenes.length === 0) return;
              return invoke("save_advanced_battle_scenes", {
                projectId: activeProject.id,
                scenes: scenes.map((scene) => {
                  const relocated = relocateAdvancedBattleSceneMembers(scene, previousPartyMembers, nextPartyMembers);
                  return {
                    ...relocated,
                    turns: relocated.turns?.map(turn => ({
                      ...turn,
                      grandCardStrategy: relocateGrandCardStrategySlots(
                        turn.grandCardStrategy, next, activeProject.supportServantId
                      ),
                    })),
                  };
                }),
              });
            }),
          invoke<BattleScene[]>("load_battle_scenes", { projectId: activeProject.id })
            .then((scenes) => {
              if (scenes.length === 0) return;
              return invoke("save_battle_scenes", {
                projectId: activeProject.id,
                scenes: scenes.map((scene) => relocateBattleSceneMembers(scene, previousPartyMembers, nextPartyMembers)),
              });
            }),
        ]);
        const failed = results.find((result) => result.status === "rejected");
        if (failed?.status === "rejected") throw failed.reason;
      }).catch(console.error);
    },
    [activeProject, handleUpdateProject, projectWrites, servants, slots]
  );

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
    invoke<Project>("create_project", { name, advancedMode, grandClass, groupId })
      .then((p) => {
        setProjects((prev) => [...prev, p]);
        handleProjectSelect(p.id);
        void refreshProjectCatalog();
      })
      .catch(console.error);
  }, [handleProjectSelect, refreshProjectCatalog, setProjects]);

  const handleRenameProject = useCallback(
    (id: string, name: string) => {
      const project = projects.find((p) => p.id === id);
      if (!project) return;
      void handleUpdateProject({ ...project, name });
    },
    [handleUpdateProject, projects]
  );

  const handleDuplicateProject = useCallback((id: string, name: string) => {
    invoke<Project>("duplicate_project", { sourceId: id, name })
      .then((p) => {
        setProjects((prev) => [...prev, p]);
        handleProjectSelect(p.id);
        void refreshProjectCatalog();
      })
      .catch(console.error);
  }, [handleProjectSelect, refreshProjectCatalog, setProjects]);

  const handleDeleteProject = useCallback(
    (id: string) => {
      invoke("delete_project", { id })
        .then(() => {
          setProjects((prev) => {
            const next = prev.filter((p) => p.id !== id);
            if (activeProjectId === id) {
              const nextActiveProjectId = next.length > 0 ? next[0].id : null;
              handleProjectSelect(nextActiveProjectId);
            }
            return next;
          });
          void refreshProjectCatalog();
        })
        .catch(console.error);
    },
    [activeProjectId, handleProjectSelect, refreshProjectCatalog, setProjects]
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
    partyLineup,
    partyMembers,
    partyServantIds,
    refreshProjectCatalog,
    refreshProjects,
    slots
  };
}
