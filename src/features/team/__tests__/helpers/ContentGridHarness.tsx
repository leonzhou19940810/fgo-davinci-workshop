import { useLayoutEffect, useRef, useState, type ComponentProps } from "react";
import { vi } from "vitest";
import { invoke } from "../../../../tauri";
import type { Project } from "../../../../types/project";
import { ProjectSaveQueue } from "../../../projects/projectSaveQueue";
import { ContentGrid as ActualContentGrid, type SlotItem } from "../../ContentGrid";
import { GRAND_CLASS_DEFINITIONS } from "./ContentGridFixtures";

type GridProps = ComponentProps<typeof ActualContentGrid>;
type OptionalHandlers = "onUpdateOwnedGrandSlot" | "onDeleteSlotServant";
type Props = Omit<GridProps, OptionalHandlers | "onSlotsChange" | "onUpdateActiveProject"> &
  Partial<Pick<GridProps, OptionalHandlers>> & {
    onSlotsChange: (slots: SlotItem[]) => void | Promise<void>;
    onUpdateActiveProject: (next: Project) => void | Promise<void>;
  };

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
    onSlotsChange={(keys, edit) => {
      if (!props.activeProject) return;
      void queue.command(props.activeProject.id, keys, async current => {
        const before = slots.current;
        const next = edit(before);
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
