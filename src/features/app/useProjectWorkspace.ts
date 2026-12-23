import { useCallback, useEffect, useLayoutEffect, useMemo, useRef } from "react";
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
import { PendingProjectWrites, type OperationKeys } from "../projects/pendingProjectWrites";
import type { ThresholdKey } from "../settings/recognitionSettingsModel";
import type { DeleteSlotServant, SlotItem } from "../team/ContentGrid";
import {
  derivePartyLineup,
  derivePartyMembers,
  derivePartyServants,
  relocateAdvancedBattleSceneMembers,
  relocateBattleSceneMembers
} from "../team/partyServants";
import { createInitialProjectSlots } from "../team/projectSlots";

// Preserve the value callbacks used outside the grid; the grid can submit
// an edit without first materializing a potentially stale snapshot.
function useGridWriter<T, R>(
  replace: (next: T) => R,
  edit: (keys: OperationKeys, change: (latest: T) => T) => void,
  onDeleteSlotServant?: DeleteSlotServant,
) {
  return useMemo(() => Object.assign((next: T) => replace(next), { edit, onDeleteSlotServant }),
    [replace, edit, onDeleteSlotServant]);
}

export function useProjectWorkspace({
  activeProjectId,
  activeProjectIdRef,
  craftEssences,
  projectRefreshIdRef,
  projectWrites: projectWritesRef,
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

  // A queued edit can run before React renders the preceding IPC response.
  // Keep the acknowledged baseline in sync with project loads and saves.
  const latestProjects = useRef(projects);
  useLayoutEffect(() => { latestProjects.current = projects; }, [projects]);

  const publishProject = useCallback((saved: Project) => {
    const replace = (list: Project[]) => list.map(p => p.id === saved.id ? saved : p);
    latestProjects.current = replace(latestProjects.current);
    setProjects(replace);
  }, [setProjects]);

  const enqueueProject = useCallback((
    id: string, keys: OperationKeys, action: (latest: Project) => Promise<void>,
  ) => projectWritesRef.current.enqueue(id, keys, async () => {
    const latest = latestProjects.current.find(project => project.id === id);
    if (latest) await action(latest);
  }), [projectWritesRef]);

  const saveProject = useCallback(async (project: Project) => {
    publishProject(await invoke<Project>("update_project", { project }));
  }, [publishProject]);

  const projectWriter = useMemo(() => {
    // Existing callers send a complete snapshot. Reapply just their changed
    // fields when another save has already advanced the project.
    const replace = (next: Project) => {
      const base = projects.find(project => project.id === next.id);
      return enqueueProject(next.id, "project", latest => {
        if (!base || latest === base) return saveProject(next);
        const changed = Object.entries(next).filter(([key, value]) => value !== base[key as keyof Project]);
        return saveProject({ ...latest, ...Object.fromEntries(changed) });
      });
    };
    const edit = (keys: OperationKeys, change: (latest: Project) => Project) => {
      if (activeProjectId == null) return;
      return enqueueProject(activeProjectId, keys, latest => saveProject(change(latest)));
    };
    return { replace, edit };
  }, [activeProjectId, enqueueProject, projects, saveProject]);

  const handleUpdateProject = useGridWriter(projectWriter.replace, projectWriter.edit);

  const handleClearSupportServant = useCallback((projectId: string) =>
    enqueueProject(projectId, "support:servant", async () => {
      publishProject(await invoke<Project>("clear_support_servant", { projectId }));
    }), [enqueueProject, publishProject]);

  const handleDeleteSlotServant = useCallback((projectId: string, slotId: string) =>
    enqueueProject(projectId, `slot:${slotId}:delete`, async () => {
      const { project } = await invoke<{ project: Project }>("delete_slot_servant", { projectId, slotId });
      publishProject(project);
    }), [enqueueProject, publishProject]);

  const handleSaveProjectThreshold = useCallback((projectId: string, key: ThresholdKey, value: number | null) =>
    enqueueProject(projectId, `threshold:${key}`, async () => {
      publishProject(await invoke<Project>("set_project_recognition_threshold", { projectId, key, value }));
    }), [enqueueProject, publishProject]);

  const handleUpdateOwnedGrandSlot = useCallback((
    projectId: string, slotId: string, servantId: number, change: OwnedGrandSlotChange,
  ) => enqueueProject(projectId, `owned-grand:${slotId}:${change.type}`, async () => {
    publishProject(await invoke<Project>("update_owned_grand_slot", {
      projectId, slotId, servantId, change,
    }));
  }), [enqueueProject, publishProject]);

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
  const slotWriter = useMemo(() => {
    const edit = (keys: OperationKeys, change: (current: SlotItem[]) => SlotItem[]) => {
      if (activeProjectId == null) return;
      return enqueueProject(activeProjectId, keys, async latest => {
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
        const results = await Promise.allSettled([
          saveProject({ ...latest, slots: projectSlots, grandCardStrategy, grandServants }),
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
      }).catch(console.error);
    };
    const replace = (next: SlotItem[]) => edit("formation", () => next);
    return { replace, edit };
  }, [activeProjectId, enqueueProject, saveProject, servants, slotsForProject]);

  const handleSlotsChange = useGridWriter(slotWriter.replace, slotWriter.edit, handleDeleteSlotServant);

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
    partyLineup,
    partyMembers,
    partyServantIds,
    refreshProjectCatalog,
    refreshProjects,
    slots
  };
}
