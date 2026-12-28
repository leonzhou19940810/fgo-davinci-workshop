import type { OperationKeys, ProjectPatch } from "../projects/projectSaveQueue";
import type { ChaldeaAccountSnapshot } from "../../types/chaldeaAccount";
import type { CraftEssence } from "../../types/craftEssence";
import type {
  FormationChange,
  GrandClassDefinition,
  OwnedGrandSlotChange,
  Project
} from "../../types/project";
import type { Servant } from "../../types/servant";
import type { SlotItem } from "./ContentGrid";

export interface ContentGridProps {
  servants: Servant[];
  craftEssences: CraftEssence[];
  slots: SlotItem[];
  onFormationChange: (keys: OperationKeys, change: (latest: SlotItem[]) => FormationChange) => void;
  /**
   * Active project, the source of truth for the pinned support servant.
   * When `null`, the support slot still renders but selecting a servant
   * is a no-op until a project is created/selected.
  */
  activeProject: Project | null;
  grandClassDefinitions?: GrandClassDefinition[];
  onUpdateActiveProject: ProjectPatch;
  onUpdateOwnedGrandSlot: (
    projectId: string,
    slotId: string,
    servantId: number,
    change: OwnedGrandSlotChange,
  ) => Promise<void>;
  onClearSupportServant?: (projectId: string) => Promise<void>;
  accountSnapshot?: ChaldeaAccountSnapshot | null;
}
