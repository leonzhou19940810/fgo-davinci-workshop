import { useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc } from "../../tauri";
import type {
  AdvancedBattleScene,
  AdvancedBattleTurn,
  AdvancedCommandCardCondition,
  PreparationAction,
} from "../../types/command";
import { type MysticCode } from "../../types/mysticCode";
import type {
  GrandClassDefinition,
  GrandServantConfig
} from "../../types/project";
import {
  makeOrderChangeAction,
  makePreparationAction,
  selectPreparationSkillOption,
  startPreparationSkill,
  type PreparationResult
} from "../battle/preparationActions";
import { collectPreparationSkillUsage } from "../battle/preparationSkillUsage";
import type { useServantSkillSelections } from "../battle/useServantSkillSelections";
import type { useServantSkillTargeting } from "../battle/useServantSkillTargeting";
import {
  deriveMembersAfterPreparationActions,
  partyMembersToServants,
  type PartyMember
} from "../team/partyServants";
import { type SkillIcons } from "../team/useServantSkillIcons";
import {
  EMPTY_STARTUP_ACTIONS,
  createDefaultAdvancedTurn,
  defaultCommandCard,
  mainGrandBackSlot,
  type PartySlot,
  type PrepDraft,
  type PrepSource
} from "./advancedCommandModel";

export function useAdvancedStrategy({
  disableAutoSkillTargetRecognition,
  skillTargetStatus,
  skillSelection,
  activeTurnIndex,
  grandClassDefinition,
  grandServants,
  mysticCode,
  onChange,
  onTurnChange,
  partyMembers,
  scene
}: {
  disableAutoSkillTargetRecognition: boolean;
  skillTargetStatus: ReturnType<typeof useServantSkillTargeting>;
  skillSelection: ReturnType<typeof useServantSkillSelections>;
  activeTurnIndex: number;
  grandClassDefinition: GrandClassDefinition | undefined;
  grandServants: GrandServantConfig[];
  mysticCode: MysticCode | null;
  onChange: (scene: AdvancedBattleScene) => void;
  onTurnChange: (turn: AdvancedBattleTurn) => void;
  partyMembers: PartyMember[];
  scene: AdvancedBattleScene;
}) {
  const preparationDraftRef = useRef<HTMLDivElement>(null);
  const controlDraftRef = useRef<HTMLDivElement>(null);
  const [editingCardSlot, setEditingCardSlot] = useState<number | null>(null);
  const [editingControlIndex, setEditingControlIndex] = useState<number | null>(null);
  const [editingPrepIndex, setEditingPrepIndex] = useState<number | null>(null);
  const [controlDraft, setControlDraft] = useState<PrepDraft | null>(null);
  const [prepDraft, setPrepDraft] = useState<PrepDraft | null>(null);
  const hasActionDraft = Boolean(prepDraft || controlDraft);
  useEffect(() => {
    if (!hasActionDraft) return;
    const cancel = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setPrepDraft(null);
      setControlDraft(null);
      setEditingPrepIndex(null);
      setEditingControlIndex(null);
    };
    document.addEventListener("keydown", cancel);
    return () => document.removeEventListener("keydown", cancel);
  }, [hasActionDraft]);
  useEffect(() => {
    const draft = prepDraft ? preparationDraftRef.current : controlDraft ? controlDraftRef.current : null;
    draft?.scrollIntoView({ block: "nearest" });
  }, [prepDraft, controlDraft, editingPrepIndex, editingControlIndex]);
  const partyLineup = useMemo(() => partyMembersToServants(partyMembers), [partyMembers]);
  const mysticSkillEntries: SkillIcons = [1, 2, 3].map((slot) => {
    const skill = mysticCode?.skills.find((entry) => entry.slot === slot);
    return {
      src: skill?.iconPath ? convertFileSrc(skill.iconPath) : null,
      name: skill?.name ?? "",
    };
  }) as SkillIcons;
  const grandAutoOrderChange = scene.grandAutoOrderChange ?? null;
  const mainGrandSlot = mainGrandBackSlot(grandServants, grandClassDefinition);
  const mainGrandServant = mainGrandSlot == null ? null : partyLineup[mainGrandSlot] ?? null;
  const orderChangeConfig = grandServants.find((config) => config.slotIndex === mainGrandSlot);
  const orderChangeRole = orderChangeConfig?.role ?? orderChangeConfig?.lancerRole;
  const orderChangeLabel = `${grandClassDefinition?.roles.find((role) => role.role === orderChangeRole)?.label ?? "主"}冠位从者`;
  const startupSelectableSlots = useMemo(() => {
    const slots = [0, 1, 2];
    if (mainGrandSlot != null && grandAutoOrderChange === true) {
      slots.push(mainGrandSlot);
    }
    return slots;
  }, [grandAutoOrderChange, mainGrandSlot]);
  const commandConditions = scene.commandConditions ?? [0, 1, 2, 3, 4].map(defaultCommandCard);
  const controlActions = scene.controlActions ?? EMPTY_STARTUP_ACTIONS;
  const turns = useMemo(
    () => scene.turns?.length ? scene.turns : [createDefaultAdvancedTurn()],
    [scene.turns]
  );
  const activeTurn = turns[activeTurnIndex] ?? turns[0];
  const startupActions = activeTurn.actions;
  const previousTurnActions = useMemo(
    () => turns.slice(0, activeTurnIndex).flatMap((turn) => turn.actions),
    [activeTurnIndex, turns]
  );
  const controlActionLineups = useMemo(() => {
    const lineups: PartyMember[][] = [];
    let lineup = partyMembers;
    for (const action of controlActions) {
      lineups.push(lineup);
      lineup = deriveMembersAfterPreparationActions(lineup, [action]);
    }
    return lineups;
  }, [partyMembers, controlActions]);
  const postControlMembers = useMemo(
    () => deriveMembersAfterPreparationActions(partyMembers, controlActions),
    [partyMembers, controlActions]
  );
  const turnStartMembers = useMemo(
    () => deriveMembersAfterPreparationActions(postControlMembers, previousTurnActions),
    [postControlMembers, previousTurnActions]
  );
  const startupActionLineups = useMemo(() => {
    const lineups: PartyMember[][] = [];
    let lineup = turnStartMembers;
    for (const action of startupActions) {
      lineups.push(lineup);
      lineup = deriveMembersAfterPreparationActions(lineup, [action]);
    }
    return lineups;
  }, [turnStartMembers, startupActions]);
  const currentPartyMembers = useMemo(
    () => deriveMembersAfterPreparationActions(turnStartMembers, startupActions),
    [turnStartMembers, startupActions]
  );
  const usedSkills = useMemo(
    () => collectPreparationSkillUsage(partyMembers, [...controlActions, ...previousTurnActions, ...startupActions]),
    [partyMembers, controlActions, previousTurnActions, startupActions]
  );
  const editingCard =
    editingCardSlot == null
      ? null
      : commandConditions.find((card) => card.slot === editingCardSlot) ??
      defaultCommandCard(editingCardSlot);

  const updateCommandCard = (
    slot: number,
    updater: (card: AdvancedCommandCardCondition) => AdvancedCommandCardCondition
  ) => {
    onChange({
      ...scene,
      commandConditions: commandConditions.map((card) =>
        card.slot === slot ? updater(card) : card
      ),
    });
  };

  const updateStartupActions = (actions: PreparationAction[]) => {
    onTurnChange({ ...activeTurn, actions });
  };

  const updateControlActions = (actions: PreparationAction[]) => {
    onChange({ ...scene, controlActions: actions });
  };

  const prepMembers = editingPrepIndex == null ? currentPartyMembers : startupActionLineups[editingPrepIndex] ?? turnStartMembers;
  const controlMembers = editingControlIndex == null ? postControlMembers : controlActionLineups[editingControlIndex] ?? partyMembers;
  const commitPrep = (action: PreparationAction) => {
    updateStartupActions(editingPrepIndex == null ? [...startupActions, action] : startupActions.map((existing, index) => index === editingPrepIndex ? { ...action, id: existing.id } : existing));
    setPrepDraft(null); setEditingPrepIndex(null);
  };
  const commitControl = (action: PreparationAction) => {
    updateControlActions(editingControlIndex == null ? [...controlActions, action] : controlActions.map((existing, index) => index === editingControlIndex ? { ...action, id: existing.id } : existing));
    setControlDraft(null); setEditingControlIndex(null);
  };
  const preparationContext = { members: prepMembers, mysticCode, disableAutoSkillTargetRecognition, skillTargetStatus, skillSelection };
  const controlContext = { ...preparationContext, members: controlMembers };
  const applyPreparationResult = (result: PreparationResult, control = false) => {
    if (result.type === "action") (control ? commitControl : commitPrep)(result.action);
    else (control ? setControlDraft : setPrepDraft)(result.draft);
  };
  const finishPrepAction = (draft: Extract<PrepDraft, { step: "target" }>, target: string | null) => {
    commitPrep(makePreparationAction(draft, target, prepMembers));
  };
  const finishControlAction = (draft: Extract<PrepDraft, { step: "target" }>, target: string | null) => {
    commitControl(makePreparationAction(draft, target, controlMembers));
  };
  const finishOrderChangeAction = (draft: Extract<PrepDraft, { step: "orderChange" }>, back: PartySlot) => {
    const action = makeOrderChangeAction(draft, back, prepMembers);
    if (action) commitPrep(action);
  };
  const finishControlOrderChangeAction = (draft: Extract<PrepDraft, { step: "orderChange" }>, back: PartySlot) => {
    const action = makeOrderChangeAction(draft, back, controlMembers);
    if (action) commitControl(action);
  };
  const selectControlSkill = (source: PrepSource, skill: string) => {
    applyPreparationResult(startPreparationSkill(controlContext, source, skill), true);
  };
  const selectStartupSkill = (source: PrepSource, skill: string) => {
    applyPreparationResult(startPreparationSkill(preparationContext, source, skill));
  };
  const finishControlSkillSelection = (draft: Extract<PrepDraft, { step: "skillSelection" }>, option: { index: number; label: string }) => {
    applyPreparationResult(selectPreparationSkillOption(controlContext, draft, option), true);
  };
  const finishStartupSkillSelection = (draft: Extract<PrepDraft, { step: "skillSelection" }>, option: { index: number; label: string }) => {
    applyPreparationResult(selectPreparationSkillOption(preparationContext, draft, option));
  };
  return {
    activeTurn,
    commandConditions,
    commitPrep,
    controlActionLineups,
    controlActions,
    controlDraft,
    controlDraftRef,
    controlMembers,
    currentPartyMembers,
    editingCard,
    editingCardSlot,
    editingControlIndex,
    editingPrepIndex,
    finishControlAction,
    finishControlOrderChangeAction,
    finishControlSkillSelection,
    finishOrderChangeAction,
    finishPrepAction,
    finishStartupSkillSelection,
    grandAutoOrderChange,
    hasActionDraft,
    mainGrandServant,
    mainGrandSlot,
    mysticSkillEntries,
    orderChangeLabel,
    partyLineup,
    prepDraft,
    prepMembers,
    preparationDraftRef,
    selectControlSkill,
    selectStartupSkill,
    setControlDraft,
    setEditingCardSlot,
    setEditingControlIndex,
    setEditingPrepIndex,
    setPrepDraft,
    startupActionLineups,
    startupActions,
    startupSelectableSlots,
    updateCommandCard,
    updateControlActions,
    updateStartupActions,
    usedSkills
  };
}
