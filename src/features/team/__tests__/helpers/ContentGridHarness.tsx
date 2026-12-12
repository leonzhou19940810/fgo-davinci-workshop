import type { ComponentProps } from "react";
import { vi } from "vitest";
import { ContentGrid as ActualContentGrid } from "../../ContentGrid";
import { GRAND_CLASS_DEFINITIONS } from "./ContentGridFixtures";

type GridProps = ComponentProps<typeof ActualContentGrid>;

export function ContentGrid(
  props: Omit<GridProps, "onUpdateOwnedGrandSlot"> & Partial<Pick<GridProps, "onUpdateOwnedGrandSlot">>,
) {
  return <ActualContentGrid onUpdateOwnedGrandSlot={vi.fn()} {...props} grandClassDefinitions={GRAND_CLASS_DEFINITIONS} />;
}
