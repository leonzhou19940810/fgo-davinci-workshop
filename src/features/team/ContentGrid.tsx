import { ContentGridView } from "./ContentGridView";
import type { ContentGridProps as BaseProps } from "./contentGridControllerTypes";
import type { SlotItem as DisplaySlot } from "./contentGridTypes";
import { useContentGrid } from "./useContentGrid";

// The catalog may not include every ID saved on another server.
export type SlotItem = DisplaySlot & { craftEssenceIds?: number[] };
export type DeleteSlotServant = (projectId: string, slotId: string) => Promise<void>;
type ContentGridProps = BaseProps & { onDeleteSlotServant: DeleteSlotServant };

export function ContentGrid(props: ContentGridProps) {
  return <ProjectContentGrid key={props.activeProject?.id} {...props} />;
}

function ProjectContentGrid(props: ContentGridProps) {
  const model = useContentGrid(props);
  return <ContentGridView {...model} />;
}
