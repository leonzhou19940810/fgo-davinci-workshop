import {
  PointerSensor,
  useSensor,
  useSensors,
  type DragEndEvent
} from "@dnd-kit/core";
import {
  arrayMove
} from "@dnd-kit/sortable";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import grandBondIconSrc from "../../../src-tauri/resources/images/icon_grand_bond_ce.png";
import grandBondNpIconSrc from "../../../src-tauri/resources/images/icon_grand_bond_ce_np.png";
import mlbIconSrc from "../../../src-tauri/resources/images/icon_mlb_mark.png";
import { invoke } from "../../tauri";
import { ownedCatalogSummary } from "../chaldea/useChaldeaAccountSnapshot";
import { PendingProjectWrites, type OperationKeys } from "../projects/pendingProjectWrites";
import type { CraftEssence } from "../../types/craftEssence";
import type {
  OwnedGrandSlotChange,
  Project,
  SupportAppendSkillLevelMins,
  SupportGrandBondCeMode,
  SupportSkillLevelMins
} from "../../types/project";
import type { Servant } from "../../types/servant";
import { SortableSlot } from "./ContentGridSlot";
import { useCeCards, usePortraits } from "./contentGridAssets";
import type { ContentGridProps } from "./contentGridControllerTypes";
import type { DeleteSlotServant, SlotItem } from "./ContentGrid";
import {
  grandClassToServantClass,
  normalizeSupportAppendSkillLevels,
  normalizeSupportGrandCraftEssenceIdLists,
  normalizeSupportGrandCraftEssenceIds,
  normalizeSupportGrandCraftEssenceMlbRequired,
  normalizeSupportSkillLevels
} from "./supportSettingsModel";

type ManagedCeTarget = { type: "slot"; slotId: string } | { type: "grand"; index: number };
type OwnedGrandCeTarget = {
  type: "ownedGrand";
  slotId: string;
  servantId: number;
  position: "bondCraftEssence" | "grandCraftEssence";
};
type CeTarget = ManagedCeTarget | OwnedGrandCeTarget;
type CeSelection = number[] | ((current: number[]) => number[]);

function selectedIds(current: number[], selection: CeSelection, limit = 10) {
  const ids = typeof selection === "function" ? selection(current) : selection;
  return Array.from(new Set(ids)).slice(0, limit);
}

function ceListKeys(target: string, mlbRequiredOverride?: boolean) {
  const list = `ce:${target}:list`;
  return mlbRequiredOverride == null ? list : [list, `ce:${target}:mlb`];
}

// Preserve one row per saved ID, including selections absent from this server.
function displayCe(catalog: CraftEssence[], id: number): CraftEssence {
  return catalog.find(ce => ce.id === id) ?? { id, name: `未收录礼装 #${id}`, category: "other", rarity: 0 };
}

// The workspace applies edits to IPC responses. Standalone grids can still
// supply plain value callbacks, with a per-grid queue until props catch up.
function useGridEditor<T>(
  value: T | null,
  save: ((next: T) => void | Promise<void>) & { edit?: (keys: OperationKeys, change: (latest: T) => T) => void },
  writes: PendingProjectWrites,
  projectId: string,
) {
  const latest = useRef(value);
  useLayoutEffect(() => { latest.current = value; }, [value]);
  return (keys: OperationKeys, change: (current: T) => T) => {
    if (save.edit) return save.edit(keys, change);
    void writes.enqueue(projectId, keys, async () => {
      const base = latest.current;
      if (!base) return;
      const next = change(base);
      await save(next);
      if (latest.current === base) latest.current = next;
    }).catch(console.error);
  };
}

function grandCeFields(project: Project) {
  const ids = normalizeSupportGrandCraftEssenceIds(project.supportGrandCraftEssenceIds);
  return {
    supportGrandCraftEssenceIds: ids,
    supportGrandCraftEssenceIdLists: normalizeSupportGrandCraftEssenceIdLists(project.supportGrandCraftEssenceIdLists, ids),
    supportGrandCraftEssenceMlbRequired: normalizeSupportGrandCraftEssenceMlbRequired(project.supportGrandCraftEssenceMlbRequired),
    supportGrandBondCeMode: project.supportGrandBondCeMode ?? "any",
  };
}

export function useContentGrid({
  servants,
  craftEssences,
  slots: inputSlots,
  onSlotsChange,
  activeProject,
  grandClassDefinitions = [],
  onUpdateActiveProject,
  onUpdateOwnedGrandSlot,
  onClearSupportServant,
  onDeleteSlotServant,
  accountSnapshot = null
}: ContentGridProps & { onDeleteSlotServant?: DeleteSlotServant }) {
  const slots: SlotItem[] = useMemo(() => inputSlots.map((slot: SlotItem) => {
    if (slot.type !== "support") return slot;
    const saved = activeProject?.slots.find(item => item.id === slot.id);
    const ids = slot.craftEssenceIds ?? (saved?.craftEssenceIds?.length
      ? saved.craftEssenceIds : saved?.craftEssenceId != null ? [saved.craftEssenceId] : []);
    if (!ids.length || (slot.craftEssenceIds && ids.length === slot.craftEssences?.length)) return slot;
    const group = ids.map(id => displayCe(craftEssences, id));
    return {
      ...slot, craftEssenceIds: ids, craftEssence: group[0], craftEssences: group,
      craftEssenceMlbRequired: slot.craftEssenceMlbRequired ?? saved?.craftEssenceMlbRequired,
    };
  }), [inputSlots, activeProject, craftEssences]);
  const [gridWrites] = useState(() => new PendingProjectWrites());
  const editProject = useGridEditor(activeProject, onUpdateActiveProject, gridWrites, activeProject?.id ?? "");
  const editSlots = useGridEditor(slots, onSlotsChange, gridWrites, activeProject?.id ?? "");
  const accountCatalog = useMemo(() => ownedCatalogSummary(accountSnapshot), [accountSnapshot]);
  const [servantPicker, setServantPicker] = useState<{ slotId: string } | null>(null);
  const activeSlotId = servantPicker?.slotId;
  const [ceDialogOpen, setCeDialogOpen] = useState(false);
  const [activeCeTarget, setActiveCeTarget] = useState<CeTarget | null>(null);
  const [cePickerMode, setCePickerMode] = useState<"single" | "add" | "replace">(
    "single"
  );
  const [ceReplaceId, setCeReplaceId] = useState<number | null>(null);
  const [ceManageTarget, setCeManageTarget] = useState<ManagedCeTarget | null>(null);
  const [ceManageOpen, setCeManageOpen] = useState(false);
  const [supportSettingsOpen, setSupportSettingsOpen] = useState(false);

  const [deleteTargetSlotId, setDeleteTargetSlotId] = useState<string | null>(null);
  const [deleteConfirmOpen, setDeleteConfirmOpen] = useState(false);
  const [clearAllCeTarget, setClearAllCeTarget] = useState<ManagedCeTarget | null>(null);
  const [clearAllCeConfirmOpen, setClearAllCeConfirmOpen] = useState(false);
  const [portraitSlotId, setPortraitSlotId] = useState<string | null>(null);
  const [portraitRefreshKey, setPortraitRefreshKey] = useState(0);
  const [ownedGrandError, setOwnedGrandError] = useState<{ projectId: string; message: string } | null>(null);

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 5 } })
  );

  // The support slot is project-owned: ignore whatever happens to be in
  // `slots[?].servant` for the support row and resolve from the active
  // project's pinned id instead. Falls back to `null` (empty slot) when no
  // project is active or the pin doesn't resolve to a known servant.
  const supportPinned: Servant | null = (() => {
    const id = activeProject?.supportServantId;
    if (id == null) return null;
    return (
      servants.find((s) => s.variantKey === activeProject?.supportServantVariantKey) ??
      servants.find((s) => s.id === id) ??
      null
    );
  })();

  const displaySlots: SlotItem[] = slots.map((s) =>
    s.type === "support" ? { ...s, servant: supportPinned } : s
  );

  const portraitMap = usePortraits(
    displaySlots
      .map((s) => s.servant)
      .filter((servant): servant is Servant => servant != null),
    portraitRefreshKey,
  );

  const ceCardMap = useCeCards(
    [
      ...displaySlots.flatMap((s) =>
        s.craftEssences?.length
          ? s.craftEssences.map((ce) => ce.id)
          : s.craftEssence
            ? [s.craftEssence.id]
            : []
      ),
      ...(activeProject?.supportGrandCraftEssenceIds ?? []),
      ...(activeProject?.supportGrandCraftEssenceIdLists ?? []).flat(),
      ...(activeProject?.slots ?? []).flatMap((slot) => slot.ownedGrandMode
        ? [slot.ownedGrandBondCraftEssenceId, slot.ownedGrandCraftEssenceId]
        : []),
    ]
      .filter((id): id is number => id != null)
  );

  const handleDragEnd = (event: DragEndEvent) => {
    const { active, over } = event;
    if (!over || active.id === over.id) return;

    editSlots("formation", current => arrayMove(
      current,
      current.findIndex(s => s.id === active.id),
      current.findIndex(s => s.id === over.id),
    ));
  };

  const openCePicker = (
    target: CeTarget,
    mode: "single" | "add" | "replace",
    replaceId: number | null = null
  ) => {
    setActiveCeTarget(target);
    setCePickerMode(mode);
    setCeReplaceId(replaceId);
    setCeDialogOpen(true);
  };

  const supportGrandCeIds = normalizeSupportGrandCraftEssenceIds(
    activeProject?.supportGrandCraftEssenceIds,
  );
  const supportGrandCeIdLists = normalizeSupportGrandCraftEssenceIdLists(
    activeProject?.supportGrandCraftEssenceIdLists,
    supportGrandCeIds,
  );
  const supportGrandCraftEssenceGroups = supportGrandCeIdLists.map((ids) =>
    ids.map(id => displayCe(craftEssences, id))
  );
  const supportGrandCeCardSrcGroups = supportGrandCraftEssenceGroups.map((group) =>
    group.map((ce) => ceCardMap[ce.id])
  );
  const supportGrandCeMlbRequired = normalizeSupportGrandCraftEssenceMlbRequired(
    activeProject?.supportGrandCraftEssenceMlbRequired,
  );
  const supportGrandBondCeMode = activeProject?.supportGrandBondCeMode ?? "any";
  const defaultServantClassFilter =
    activeProject?.advancedMode === true
      ? grandClassToServantClass(activeProject.grandClass, grandClassDefinitions)
      : undefined;

  const handleGrandModeToggle = () => {
    if (!activeProject) return;
    editProject("support:grand-mode", latest => ({
      ...latest,
      ...grandCeFields(latest),
      supportGrandMode: !(latest.supportGrandMode ?? false),
    }));
  };

  const saveOwnedGrand = (slotId: string, servantId: number, change: OwnedGrandSlotChange) => {
    if (!activeProject) return;
    const projectId = activeProject.id;
    setOwnedGrandError(null);
    void onUpdateOwnedGrandSlot(projectId, slotId, servantId, change).catch((error: unknown) => {
      setOwnedGrandError({ projectId, message: String(error) });
    });
  };

  const ownedGrandCeId = (target: OwnedGrandCeTarget) => {
    const slot = activeProject?.slots.find((item) => item.id === target.slotId);
    return target.position === "bondCraftEssence"
      ? slot?.ownedGrandBondCraftEssenceId
      : slot?.ownedGrandCraftEssenceId;
  };

  const slotCraftEssences = (slot: SlotItem | undefined) => {
    return slot?.craftEssences?.length
      ? slot.craftEssences
      : slot?.craftEssence
        ? [slot.craftEssence]
        : [];
  };

  const updateSlotCraftEssences = (
    slotId: string,
    selection: CeSelection,
    mlbRequiredOverride?: boolean
  ) => {
    editSlots(ceListKeys(`slot:${slotId}`, mlbRequiredOverride), current => current.map(slot => {
      if (slot.id !== slotId) return slot;
      const currentIds = slot.craftEssenceIds ?? slotCraftEssences(slot).map(ce => ce.id);
      const ids = selectedIds(currentIds, selection);
      const group = ids.map(id => displayCe(craftEssences, id));
      return {
        ...slot,
        craftEssenceIds: ids,
        craftEssence: group[0] ?? null,
        craftEssences: group,
        craftEssenceMultiSelect: slot.type === "support" && ids.length > 1,
        craftEssenceMlbRequired: mlbRequiredOverride ?? slot.craftEssenceMlbRequired ?? true,
      };
    }));
  };

  const updateGrandCraftEssences = (
    index: number,
    selection: CeSelection,
    mlbRequiredOverride?: boolean
  ) => {
    if (!activeProject) return;
    const limit = index === 1 ? 1 : 10;
    editProject(ceListKeys(`grand:${index}`, mlbRequiredOverride), latest => {
      const fields = grandCeFields(latest);
      const ids = selectedIds(fields.supportGrandCraftEssenceIdLists[index], selection, limit);
      fields.supportGrandCraftEssenceIdLists[index] = ids;
      fields.supportGrandCraftEssenceIds[index] = ids[0] ?? null;
      if (mlbRequiredOverride != null) fields.supportGrandCraftEssenceMlbRequired[index] = mlbRequiredOverride;
      if (index === 1 && ids.length === 0) fields.supportGrandBondCeMode = "any";
      return { ...latest, ...fields };
    });
  };

  const selectedForTarget = (
    target: ManagedCeTarget | null
  ): CraftEssence[] => {
    if (!target) return [];
    return target.type === "slot"
      ? slotCraftEssences(slots.find(slot => slot.id === target.slotId))
      : supportGrandCraftEssenceGroups[target.index];
  };

  const updateTargetCraftEssences = (
    target: ManagedCeTarget,
    selected: CeSelection,
    mlbRequiredOverride?: boolean
  ) => {
    if (target.type === "slot") updateSlotCraftEssences(target.slotId, selected, mlbRequiredOverride);
    else updateGrandCraftEssences(target.index, selected, mlbRequiredOverride);
  };

  const handleCeSelect = (ce: CraftEssence) => {
    if (!activeCeTarget) return;
    if (activeCeTarget.type === "ownedGrand") {
      saveOwnedGrand(activeCeTarget.slotId, activeCeTarget.servantId, {
        type: activeCeTarget.position,
        craftEssenceId: ce.id,
      });
      return;
    }
    const next: CeSelection =
      cePickerMode === "add"
        ? current => [...current, ce.id]
        : cePickerMode === "replace" && ceReplaceId != null
          ? current => current.map(id => id === ceReplaceId ? ce.id : id)
          : [ce.id];
    updateTargetCraftEssences(activeCeTarget, next);
  };

  const openCeManager = (target: NonNullable<typeof ceManageTarget>) => {
    setCeManageTarget(target);
    setCeManageOpen(true);
  };

  const handleCeClear = (target: NonNullable<typeof clearAllCeTarget>) => {
    const selected = selectedForTarget(target);
    if (selected.length > 1) {
      setClearAllCeTarget(target);
      setClearAllCeConfirmOpen(true);
    } else {
      updateTargetCraftEssences(target, []);
    }
  };

  const handleCeMlbRequiredChange = (required: boolean) => {
    if (!activeCeTarget || activeCeTarget.type === "ownedGrand") return;
    if (activeCeTarget.type === "slot") {
      editSlots(`ce:slot:${activeCeTarget.slotId}:mlb`, current =>
        current.map((s) =>
          s.id === activeCeTarget.slotId
            ? { ...s, craftEssenceMlbRequired: required }
            : s
        )
      );
      return;
    }
    if (!activeProject) return;
    editProject(`ce:grand:${activeCeTarget.index}:mlb`, latest => {
      const mlb = normalizeSupportGrandCraftEssenceMlbRequired(latest.supportGrandCraftEssenceMlbRequired);
      mlb[activeCeTarget.index] = required;
      return { ...latest, supportGrandCraftEssenceMlbRequired: mlb };
    });
  };

  const handleGrandBondCeModeChange = (mode: SupportGrandBondCeMode) => {
    if (!activeProject) return;
    editProject("support:bond-mode", latest => ({
      ...latest,
      supportGrandBondCeMode: mode,
    }));
  };

  const handleSelect = (servant: Servant) => {
    const target = slots.find((s) => s.id === activeSlotId);
    if (!target) return;
    if (target.type === "support") {
      // Persist the pin on the project so the runner can read it via
      // `RunConfig::support_servant_id`. Leave `slots` untouched for the
      // support row — the support visual derives from the project.
      if (activeProject) {
        editProject("support:servant", latest => ({
          ...latest,
          supportServantId: servant.id,
          supportServantVariantKey: servant.variantKey,
        }));
      }
      return;
    }
    editSlots(`slot:${target.id}:servant`, current =>
      current.map((s) => (s.id === activeSlotId ? { ...s, servant } : s))
    );
  };

  // Disallow picking the same servant into two non-support slots. The
  // support slot is intentionally exempt — the player can stack their own
  // copy of a friend's servant — so we only build the block-list for
  // party slots and exclude the slot currently being edited (so the user
  // can re-open the dialog on a filled slot without that slot's own
  // servant disappearing from the list).
  const activeSlot = slots.find((s) => s.id === activeSlotId);
  const activeCeSlot =
    activeCeTarget?.type === "slot"
      ? slots.find((s) => s.id === activeCeTarget.slotId)
      : null;
  const activeCeTargetMlbRequired =
    activeCeTarget?.type === "grand"
      ? supportGrandCeMlbRequired[activeCeTarget.index]
      : activeCeSlot?.craftEssenceMlbRequired ?? true;
  const showCeMlbOption =
    activeCeTarget?.type === "grand" || activeCeSlot?.type === "support";
  const showSupportGrandBondOption =
    activeCeTarget?.type === "grand" && activeCeTarget.index === 1;
  const showOwnedGrandBondOption =
    activeCeTarget?.type === "ownedGrand" && activeCeTarget.position === "bondCraftEssence";
  const ceServantId = activeCeTarget?.type === "ownedGrand"
    ? activeCeTarget.servantId
    : activeProject?.supportServantId ?? null;
  const disabledIds: number[] | undefined =
    activeSlot && activeSlot.type !== "support"
      ? slots
        .filter(
          (s) =>
            s.type !== "support" &&
            s.id !== activeSlotId &&
            s.servant != null
        )
        .map((s) => s.servant!.id)
      : undefined;
  const isSupportCeTarget =
    activeCeTarget?.type === "grand" || activeCeSlot?.type === "support";
  const isSupportServantTarget = activeSlot?.type === "support";
  const pickerOwnedServantIds = isSupportServantTarget ? undefined : accountCatalog?.ownedServantIds;
  const pickerBondByServantId = isSupportServantTarget ? undefined : accountCatalog?.bondByServantId;
  const pickerOwnedCeIds = isSupportCeTarget ? undefined : accountCatalog?.ownedCeIds;
  const selectedCeIds = activeCeTarget?.type === "ownedGrand"
    ? [ownedGrandCeId(activeCeTarget)]
    : selectedForTarget(activeCeTarget).map((ce) => ce.id);
  const cePickerDisabledIds = selectedCeIds.filter((id): id is number => id != null && id !== ceReplaceId);
  const multiSelectTarget = cePickerMode !== "replace" && (
    (activeCeTarget?.type === "slot" && activeCeSlot?.type === "support") ||
    (activeCeTarget?.type === "grand" && activeCeTarget.index !== 1)
  ) ? activeCeTarget : null;
  const handleCeSelectMultiple = (selected: CraftEssence[], mlbRequiredOverride?: boolean) => {
    if (!multiSelectTarget) return;
    const ids = selected.map(ce => ce.id);
    const next: CeSelection = cePickerMode === "add" ? current => [...current, ...ids] : ids;
    updateTargetCraftEssences(multiSelectTarget, next, mlbRequiredOverride);
  };
  const managedCraftEssences = selectedForTarget(ceManageTarget);

  const leftSlots = displaySlots.slice(0, 3);
  const rightSlots = displaySlots.slice(3, 6);
  const slotIds = displaySlots.map((s) => s.id);
  const supportSkillLevels = normalizeSupportSkillLevels(
    activeProject?.supportSkillLevelMins,
  );
  const supportAppendSkillLevels = normalizeSupportAppendSkillLevels(
    activeProject?.supportAppendSkillLevelMins,
  );

  const handleSupportSettingsConfirm = (next: {
    grandMode: boolean;
    supportClassFilter: string | null;
    servantLevel: number | null;
    starMapScore: number | null;
    grandStarMapScore: number | null;
    npLevel: number | null;
    skillLevels: SupportSkillLevelMins;
    appendSkillLevels: SupportAppendSkillLevelMins;
  }) => {
    if (!activeProject) return;
    editProject("support:settings", latest => ({
      ...latest,
      supportGrandMode: next.grandMode,
      supportClassFilter: next.supportClassFilter,
      supportServantLevelMin: next.servantLevel,
      supportStarMapScoreMin: next.starMapScore,
      supportGrandStarMapScoreMin: next.grandStarMapScore,
      supportNoblePhantasmLevelMin: next.npLevel,
      supportSkillLevelMins: next.skillLevels,
      supportAppendSkillLevelMins: next.appendSkillLevels,
    }));
  };

  const handleDeleteRequest = (slot: SlotItem) => {
    if (!slot.servant && slot.type !== "support") return;
    if (slot.type === "support" && !activeProject?.supportServantId) return;
    setDeleteTargetSlotId(slot.id);
    setDeleteConfirmOpen(true);
  };

  const handleSelectAnySupport = async () => {
    if (!activeProject || !onClearSupportServant) return;
    await onClearSupportServant(activeProject.id);
  };

  const handleDeleteConfirm = (slotId: string) => {
    if (!activeProject) return Promise.resolve();
    if (onDeleteSlotServant) return onDeleteSlotServant(activeProject.id, slotId);
    return invoke<{ project: Project }>("delete_slot_servant", {
      projectId: activeProject.id,
      slotId,
    })
      .then(({ project }) => {
        void onUpdateActiveProject(project);
      })
      .catch(() => { });
  };

  const handlePortraitSettingsOpen = (slot: SlotItem) => {
    if (!slot.servant) return;
    setPortraitSlotId(slot.id);
  };

  const portraitSlot = portraitSlotId
    ? displaySlots.find((s) => s.id === portraitSlotId) ?? null
    : null;

  const bondEquipment: { key: string; id: number; borrowed: boolean; name: string; mlb?: boolean | null; alternative: boolean }[] = [];
  for (const slot of displaySlots) {
    const borrowed = slot.type === "support";
    const saved = activeProject?.slots.find((item) => item.id === slot.id);
    const add = (ce: CraftEssence, position: number, mlb?: boolean | null, alternative = false) => {
      bondEquipment.push({ key: `${slot.id}-${position}-${ce.id}`, id: ce.id, borrowed, name: ce.name, mlb, alternative });
    };
    if (borrowed && activeProject?.supportGrandMode) {
      supportGrandCraftEssenceGroups.forEach((group, index) =>
        group.forEach(ce => add(ce, index, supportGrandCeMlbRequired[index] || undefined, group.length > 1)));
      continue;
    }
    const ces = slot.craftEssences?.length ? slot.craftEssences : slot.craftEssence ? [slot.craftEssence] : [];
    for (const ce of ces) add(ce, 0, borrowed ? saved?.craftEssenceMlbRequired || undefined : saved?.ownedCraftEssenceMlb, borrowed && ces.length > 1);
    if (!borrowed && saved?.ownedGrandMode) {
      [saved.ownedGrandBondCraftEssenceId, saved.ownedGrandCraftEssenceId].forEach((id, index) => {
        const extra = craftEssences.find(ce => ce.id === id);
        if (extra) add(extra, index + 1, index === 1 ? saved.ownedGrandCraftEssenceMlb : undefined);
      });
    }
  }

  const renderSlot = (slot: SlotItem) => {
    const ownedServant = slot.type === "servant" ? slot.servant : null;
    const savedSlot = ownedServant ? activeProject?.slots.find((item) => item.id === slot.id) : null;
    const ownedGrandMode = savedSlot?.ownedGrandMode === true;
    const ownedExtraCeIds = [
      savedSlot?.ownedGrandBondCraftEssenceId,
      savedSlot?.ownedGrandCraftEssenceId,
    ];
    const ownedCeGroups = [
      slot.craftEssence,
      ...ownedExtraCeIds.map((id) => craftEssences.find((ce) => ce.id === id)),
    ].map((ce) => ce ? [ce] : []);
    const ceTarget = { type: "slot", slotId: slot.id } as const;
    const targetForOwnedCe = (index: number, servantId: number): OwnedGrandCeTarget => ({
      type: "ownedGrand",
      slotId: slot.id,
      servantId,
      position: index === 1 ? "bondCraftEssence" : "grandCraftEssence",
    });
    const toggleOwnedGrand = ownedServant && activeProject
      ? () => saveOwnedGrand(slot.id, ownedServant.id, { type: "mode", enabled: !ownedGrandMode })
      : undefined;
    return <SortableSlot
      key={slot.id}
      slot={slot}
      slotIndex={displaySlots.findIndex(item => item.id === slot.id)}
      portraitSrc={slot.servant ? portraitMap[slot.servant.variantKey] : null}
      ceCardSrc={slot.craftEssence ? ceCardMap[slot.craftEssence.id] : null}
      craftEssences={
        slot.craftEssences?.length
          ? slot.craftEssences
          : slot.craftEssence
            ? [slot.craftEssence]
            : []
      }
      ceCardSrcs={(slot.craftEssences?.length
        ? slot.craftEssences
        : slot.craftEssence
          ? [slot.craftEssence]
          : []
      ).map((ce) => ceCardMap[ce.id])}
      supportGrandMode={activeProject?.supportGrandMode ?? false}
      supportGrandCraftEssenceGroups={supportGrandCraftEssenceGroups}
      supportGrandCeCardSrcGroups={supportGrandCeCardSrcGroups}
      supportGrandCeMlbRequired={supportGrandCeMlbRequired}
      supportGrandBondCeMode={supportGrandBondCeMode}
      ownedGrand={ownedGrandMode && ownedServant ? {
        craftEssenceGroups: ownedCeGroups,
        cardSrcGroups: ownedCeGroups.map((group) => group.map((ce) => ceCardMap[ce.id])),
        savedCraftEssenceIds: [null, ...ownedExtraCeIds],
        onSelect: (index) => openCePicker(
          index === 0 ? ceTarget : targetForOwnedCe(index, ownedServant.id), "single",
        ),
        onClear: (index) => {
          if (index === 0) handleCeClear(ceTarget);
          else saveOwnedGrand(slot.id, ownedServant.id, {
            type: targetForOwnedCe(index, ownedServant.id).position,
            craftEssenceId: null,
          });
        },
      } : undefined}
      mlbIconSrc={mlbIconSrc}
      bondIconSrc={grandBondIconSrc}
      bondNpIconSrc={grandBondNpIconSrc}
      supportServantLevel={activeProject?.supportServantLevelMin ?? null}
      supportNpLevel={activeProject?.supportNoblePhantasmLevelMin ?? null}
      supportStarMapScore={activeProject?.supportStarMapScoreMin ?? null}
      supportGrandStarMapScore={activeProject?.supportGrandStarMapScoreMin ?? null}
      supportSkillLevels={supportSkillLevels}
      supportAppendSkillLevels={supportAppendSkillLevels}
      onSelect={() => setServantPicker({ slotId: slot.id })}
      onCeSelect={() => openCePicker({ type: "slot", slotId: slot.id }, "single")}
      onCeAdd={() => openCePicker({ type: "slot", slotId: slot.id }, "add")}
      onCeManage={() => openCeManager({ type: "slot", slotId: slot.id })}
      onCeClear={() => handleCeClear({ type: "slot", slotId: slot.id })}
      onGrandModeToggle={slot.type === "support" ? handleGrandModeToggle : toggleOwnedGrand}
      onGrandCeSelect={(index) =>
        openCePicker({ type: "grand", index }, "single")
      }
      onGrandCeAdd={(index) =>
        openCePicker({ type: "grand", index }, "add")
      }
      onGrandCeManage={(index) => openCeManager({ type: "grand", index })}
      onGrandCeClear={(index) => handleCeClear({ type: "grand", index })}
      onSupportSettingsOpen={() => setSupportSettingsOpen(true)}
      onDeleteRequest={() => handleDeleteRequest(slot)}
      onPortraitSettingsOpen={
        slot.servant ? () => handlePortraitSettingsOpen(slot) : undefined
      }
    />;
  };

  return {
    activeCeTargetMlbRequired,
    activeProject,
    activeSlotId,
    bondEquipment,
    ceCardMap,
    ceDialogOpen,
    ceManageOpen,
    ceManageTarget,
    ceMultiSelect: multiSelectTarget ? {
      grand: multiSelectTarget.type === "grand",
      existingCount: cePickerMode === "add" ? cePickerDisabledIds.length : 0,
      onSelectMultiple: handleCeSelectMultiple,
    } : undefined,
    cePickerDisabledIds,
    ceServantId,
    clearAllCeConfirmOpen,
    clearAllCeTarget,
    craftEssences,
    defaultServantClassFilter,
    deleteConfirmOpen,
    deleteTargetSlotId,
    disabledIds,
    displaySlots,
    handleCeMlbRequiredChange,
    handleCeSelect,
    handleDeleteConfirm,
    handleDragEnd,
    handleGrandBondCeModeChange,
    handleSelect,
    handleSelectAnySupport,
    handleSupportSettingsConfirm,
    leftSlots,
    managedCraftEssences,
    onClearSupportServant,
    openCeManager,
    openCePicker,
    ownedGrandError,
    pickerBondByServantId,
    pickerOwnedCeIds,
    pickerOwnedServantIds,
    portraitMap,
    portraitRefreshKey,
    portraitSlot,
    portraitSlotId,
    renderSlot,
    rightSlots,
    sensors,
    servantPicker,
    servants,
    setActiveCeTarget,
    setCeDialogOpen,
    setCeManageOpen,
    setCeManageTarget,
    setCePickerMode,
    setCeReplaceId,
    setClearAllCeConfirmOpen,
    setClearAllCeTarget,
    setDeleteConfirmOpen,
    setDeleteTargetSlotId,
    setPortraitRefreshKey,
    setPortraitSlotId,
    setServantPicker,
    setSupportSettingsOpen,
    showCeMlbOption,
    showOwnedGrandBondOption,
    showSupportGrandBondOption,
    slotIds,
    slots,
    supportGrandBondCeMode,
    supportGrandCeCardSrcGroups,
    supportGrandCraftEssenceGroups,
    supportPinned,
    supportSettingsOpen,
    updateTargetCraftEssences
  };
}
