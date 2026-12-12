import type { MysticCodeGender, SkillEditorLayout } from "../../types/appUiSettings";
import type {
  AdvancedBattleScene,
  AdvancedBattleTurn
} from "../../types/command";
import { type MysticCode } from "../../types/mysticCode";
import type {
  GrandCardStrategy,
  GrandClassDefinition,
  GrandServantConfig
} from "../../types/project";
import { type CommandStep } from "../battle/CommandWorkspace";
import { type CommandSpellSkillIcons } from "../battle/useCommandSpellSkillIcons";
import { useServantSkillSelections } from "../battle/useServantSkillSelections";
import { useServantSkillTargeting } from "../battle/useServantSkillTargeting";
import {
  type PartyMember
} from "../team/partyServants";
import { type SkillIcons } from "../team/useServantSkillIcons";

export type AdvancedStrategyEditorProps = {
  quickMode?: boolean;
  skillEditorLayout: SkillEditorLayout;
  scene: AdvancedBattleScene;
  partyMembers: PartyMember[];
  faces: Record<string, string | null>;
  skillIcons: Record<string, SkillIcons>;
  commandSpellIcons: CommandSpellSkillIcons;
  mysticCode: MysticCode | null;
  homeMasterCode?: MysticCode | null;
  mysticCodeGender: MysticCodeGender;
  skillTargetStatus: ReturnType<typeof useServantSkillTargeting>;
  skillSelection: ReturnType<typeof useServantSkillSelections>;
  disableAutoSkillTargetRecognition: boolean;
  grandServants: GrandServantConfig[];
  grandClassDefinition?: GrandClassDefinition;
  grandCardStrategy?: GrandCardStrategy;
  grandCardPriorityEnabled: boolean;
  onGrandServantsChange?: (grandServants: GrandServantConfig[]) => void;
  activeTurnIndex: number;
  step: CommandStep;
  onChange: (scene: AdvancedBattleScene) => void;
  onTurnChange: (turn: AdvancedBattleTurn) => void;
};
