import {
  useDroppable
} from "@dnd-kit/core";
import {
  useSortable
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import {
  Pencil1Icon,
  TrashIcon
} from "@radix-ui/react-icons";
import {
  Box,
  ContextMenu,
  Flex,
  Text
} from "@radix-ui/themes";
import type { CSSProperties } from "react";
import type { Project, ProjectGroup } from "../../types/project";
import {
  projectDragId,
  projectGroupDragId
} from "./projectCatalogOrder";
import { projectModeLabel } from "./projectCatalogView";

export function SortableProjectGroup({
  group,
  count,
  active,
  onSelect,
}: {
  group: ProjectGroup;
  count: number;
  active: boolean;
  onSelect: () => void;
}) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging, isOver } =
    useSortable({
      id: projectGroupDragId(group.id),
    });
  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  } as CSSProperties;
  return (
    <button
      ref={setNodeRef}
      type="button"
      style={style}
      className="project-manager-group project-manager-sortable-group"
      data-active={active}
      data-dragging={isDragging}
      data-drop-target={isOver}
      onClick={onSelect}
      {...attributes}
      {...listeners}
    >
      <Text size="2">{group.name}</Text>
      <Text size="1" color="gray">{count}</Text>
    </button>
  );
}

export function ProjectGroupDropTarget({
  name,
  count,
  active,
  onSelect,
}: {
  name: string;
  count: number;
  active: boolean;
  onSelect: () => void;
}) {
  const { isOver, setNodeRef } = useDroppable({ id: projectGroupDragId(null) });
  return (
    <button
      ref={setNodeRef}
      type="button"
      className="project-manager-group"
      data-active={active}
      data-drop-target={isOver}
      onClick={onSelect}
    >
      <Text size="2">{name}</Text>
      <Text size="1" color="gray">{count}</Text>
    </button>
  );
}

export function SortableProject({
  project,
  onRequestRename,
  onRequestDelete,
}: {
  project: Project;
  onRequestRename: () => void;
  onRequestDelete: () => void;
}) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } = useSortable({
    id: projectDragId(project.id),
  });
  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  } as CSSProperties;
  return (
    <ContextMenu.Root>
      <ContextMenu.Trigger>
        <button
          ref={setNodeRef}
          type="button"
          style={style}
          className="project-manager-project"
          data-dragging={isDragging}
          {...attributes}
          {...listeners}
        >
          <Box className="project-manager-project-copy">
            <Text as="div" size="2" weight="medium">{project.name}</Text>
            <Text as="div" size="1" color="gray">{projectModeLabel(project)}</Text>
          </Box>
        </button>
      </ContextMenu.Trigger>
      <ContextMenu.Content>
        <ContextMenu.Item onSelect={onRequestRename}>
          <Flex align="center" gap="2">
            <Pencil1Icon width={12} height={12} />
            <Text size="2">重命名队伍</Text>
          </Flex>
        </ContextMenu.Item>
        <ContextMenu.Separator />
        <ContextMenu.Item color="red" onSelect={onRequestDelete}>
          <Flex align="center" gap="2">
            <TrashIcon width={12} height={12} />
            <Text size="2">删除队伍</Text>
          </Flex>
        </ContextMenu.Item>
      </ContextMenu.Content>
    </ContextMenu.Root>
  );
}
