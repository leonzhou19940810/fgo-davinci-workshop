import { useLayoutEffect, useRef, useState, type ComponentProps } from "react";
import { vi } from "vitest";
import { invoke } from "../../../../tauri";
import type { CraftEssence } from "../../../../types/craftEssence";
import type { FormationChange, Project } from "../../../../types/project";
import { ProjectSaveQueue } from "../../../projects/projectSaveQueue";
import { ContentGrid as ActualContentGrid, type SlotItem } from "../../ContentGrid";
import { GRAND_CLASS_DEFINITIONS } from "./ContentGridFixtures";

type GridProps = ComponentProps<typeof ActualContentGrid>;
type OptionalHandlers = "onUpdateOwnedGrandSlot" | "onDeleteSlotServant";
type Props = Omit<GridProps, OptionalHandlers | "onFormationChange" | "onUpdateActiveProject"> &
  Partial<Pick<GridProps, OptionalHandlers>> & {
    onSlotsChange: (slots: SlotItem[]) => void | Promise<void>;
    onUpdateActiveProject: (next: Project) => void | Promise<void>;
  };

/** The backend answers with the changed team; tests look at the resulting seats. */
function changed(props: Props, slots: SlotItem[], change: FormationChange): SlotItem[] {
  if (change.type === "move") {
    const next = [...slots];
    const [moved] = next.splice(slots.findIndex(s => s.id === change.slotId), 1);
    next.splice(slots.findIndex(s => s.id === change.overSlotId), 0, moved);
    return next;
  }
  return slots.map((slot: SlotItem) => {
    if (slot.id !== change.slotId) return slot;
    if (change.type === "servant") return {
      ...slot, servant: props.servants.find(s => s.variantKey === change.servantVariantKey) ?? null,
    };
    if (change.type === "mlbRequired") return { ...slot, craftEssenceMlbRequired: change.required };
    const group: CraftEssence[] = change.craftEssenceIds.map(id => props.craftEssences.find(ce => ce.id === id)
      ?? { id, name: `未收录礼装 #${id}`, category: "other", rarity: 0 });
    return {
      ...slot, craftEssenceIds: change.craftEssenceIds, craftEssence: group[0] ?? null, craftEssences: group,
      craftEssenceMultiSelect: slot.type === "support" && group.length > 1,
      craftEssenceMlbRequired: change.mlbRequired ?? slot.craftEssenceMlbRequired ?? true,
    };
  });
}

export function ContentGrid(props: Props) {
  const [queue] = useState(() => new ProjectSaveQueue(async next => next));
  const slots = useRef<SlotItem[]>(props.slots);
  useLayoutEffect(() => {
    queue.refresh(props.activeProject ? [props.activeProject] : []);
  }, [queue, props.activeProject]);
  useLayoutEffect(() => {
    slots.current = props.slots.map((slot: SlotItem) => {
      const saved = props.activeProject?.slots.find(s => s.id === slot.id);
      if (slot.type !== "support" || slot.craftEssenceIds || !saved) return slot;
      const ids = saved.craftEssenceIds?.length ? saved.craftEssenceIds
        : saved.craftEssenceId != null ? [saved.craftEssenceId] : [];
      return ids.length ? { ...slot, craftEssenceIds: ids } : slot;
    });
  }, [props.slots, props.activeProject]);
  return <ActualContentGrid onUpdateOwnedGrandSlot={vi.fn()} {...props}
    grandClassDefinitions={GRAND_CLASS_DEFINITIONS}
    onUpdateActiveProject={async (id, keys, edit) => {
      await queue.command(id, keys, async current => {
        const next = { ...current, ...edit(current) };
        await props.onUpdateActiveProject(next);
        return next;
      });
    }}
    onFormationChange={(keys, edit) => {
      if (!props.activeProject) return;
      void queue.command(props.activeProject.id, keys, async current => {
        const before = slots.current;
        const next = changed(props, before, edit(before));
        await props.onSlotsChange(next);
        if (slots.current === before) slots.current = next;
        return current;
      }).catch(console.error);
    }}
    onDeleteSlotServant={props.onDeleteSlotServant ?? (async (projectId, slotId) => {
      const { project } = await invoke<{ project: Project }>("delete_slot_servant", { projectId, slotId });
      await props.onUpdateActiveProject(project);
    })} />;
}
