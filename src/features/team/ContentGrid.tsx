import { ContentGridView } from "./ContentGridView";
import type { ContentGridProps } from "./contentGridControllerTypes";
import { useContentGrid } from "./useContentGrid";

export type { SlotItem } from "./contentGridTypes";

export function ContentGrid(props: ContentGridProps) {
  const model = useContentGrid(props);
  return <ContentGridView {...model} />;
}
