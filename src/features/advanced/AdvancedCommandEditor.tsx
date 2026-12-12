import { Button, Flex, Text } from "@radix-ui/themes";
import { useEffect, useMemo, useState } from "react";
import type { MysticCodeGender, SkillEditorLayout } from "../../types/appUiSettings";
import type {
  AdvancedBattleScene
} from "../../types/command";
import { type MysticCode } from "../../types/mysticCode";
import type {
  GrandCardStrategy,
  GrandClass,
  GrandClassDefinition,
  GrandServantConfig,
} from "../../types/project";
import type { Servant } from "../../types/servant";
import { CommandWorkspace, type CommandStep } from "../battle/CommandWorkspace";
import { useCommandDocument } from "../battle/useCommandDocument";
import { useCommandSpellSkillIcons } from "../battle/useCommandSpellSkillIcons";
import { useServantSkillSelections } from "../battle/useServantSkillSelections";
import { useServantSkillTargeting } from "../battle/useServantSkillTargeting";
import {
  deriveMembersAfterPreparationActions,
  partyMembersToServants,
  resolvePreparationAction,
  toPartyMembers,
  type PartyMember
} from "../team/partyServants";
import { useServantFaceImages } from "../team/useServantFaceImages";
import { useServantSkillIcons } from "../team/useServantSkillIcons";
import { GrandRoleSummary } from "./AdvancedActionSummary";
import { AdvancedStrategyEditor } from "./AdvancedStrategyEditor";
import {
  prepSummary
} from "./advancedCommandModel";

interface AdvancedCommandEditorProps {
  initialEditorMode?: "quick" | "detailed";
  skillEditorLayout?: SkillEditorLayout;
  projectId: string | null;
  onBusyChange?: (busy: boolean) => void;
  partyLineup: (Servant | null)[];
  partyMembers?: PartyMember[];
  disableAutoSkillTargetRecognition?: boolean;
  mysticCode?: MysticCode | null;
  homeMasterCode?: MysticCode | null;
  mysticCodeGender?: MysticCodeGender;
  grandServants?: GrandServantConfig[];
  grandClass?: GrandClass;
  grandClassDefinition?: GrandClassDefinition;
  grandCardStrategy?: GrandCardStrategy;
  grandCardPriorityEnabled?: boolean;
  onGrandServantsChange?: (grandServants: GrandServantConfig[]) => void;
}

export function AdvancedCommandEditor({
  initialEditorMode = "quick",
  skillEditorLayout = "guided",
  projectId,
  onBusyChange,
  partyLineup,
  partyMembers,
  disableAutoSkillTargetRecognition = false,
  mysticCode = null,
  homeMasterCode = null,
  mysticCodeGender = "female",
  grandServants = [],
  grandClassDefinition,
  grandCardStrategy,
  grandCardPriorityEnabled = false,
  onGrandServantsChange
}: AdvancedCommandEditorProps) {
  const [step, setStep] = useState<CommandStep>("basic");
  const [quickMode, setQuickMode] = useState(initialEditorMode === "quick");
  const editor = useCommandDocument<AdvancedBattleScene>(projectId, true);
  const [projectBusy, setProjectBusy] = useState(false);
  const [projectError, setProjectError] = useState<string | null>(null);
  useEffect(() => {
    onBusyChange?.(projectBusy || (Boolean(projectId) && (editor.busy || (!editor.document && !editor.error))));
    return () => onBusyChange?.(false);
  }, [projectId, editor.busy, editor.document, editor.error, projectBusy, onBusyChange]);
  const persistProject = async (save: () => unknown) => {
    setProjectBusy(true); setProjectError(null);
    try { await save(); }
    catch (reason) { setProjectError(String(reason)); }
    finally { setProjectBusy(false); }
  };
  const initialPartyMembers = useMemo(
    () => partyMembers ?? toPartyMembers(partyLineup),
    [partyMembers, partyLineup]
  );
  const initialPartyLineup = useMemo(
    () => partyMembersToServants(initialPartyMembers),
    [initialPartyMembers]
  );
  const faces = useServantFaceImages(initialPartyLineup);
  const skillIcons = useServantSkillIcons(initialPartyLineup);
  const commandSpellIcons = useCommandSpellSkillIcons();
  const skillTargetStatus = useServantSkillTargeting(initialPartyLineup);
  const skillSelection = useServantSkillSelections(initialPartyLineup);

  const document = editor.document;
  if (!document) return <Text color={editor.error ? "red" : "gray"}>{editor.error ?? (projectId ? "加载指令…" : "请先选择队伍")}</Text>;
  const scene = document.scenes[0];
  const activeTurnIndex = document.turn;
  const activeTurn = scene.turns?.[activeTurnIndex];
  const activeStep = quickMode || (activeTurnIndex > 0 && (step === "basic" || step === "control")) ? "prep" : step;
  const effectiveLayout = quickMode ? "simple" : skillEditorLayout;
  let timelineMembers = deriveMembersAfterPreparationActions(initialPartyMembers, scene.controlActions ?? []);
  const timeline = [{
    id: scene.id, turns: (scene.turns ?? []).map(turn => {
      const summary = turn.actions.map(action => {
        const text = prepSummary(resolvePreparationAction(action, timelineMembers), partyMembersToServants(timelineMembers))
          .replace(" to ", " → ").replace("Order Change", "换人");
        timelineMembers = deriveMembersAfterPreparationActions(timelineMembers, [action]);
        return text;
      });
      if (turn.grandCardStrategy) summary.push("独立出卡策略");
      return { id: turn.id, summary };
    })
  }];
  const configuredConditions = scene.commandConditions?.filter(card => card.servant !== "any" || card.suit !== "any" || card.minCritChance != null).length ?? 0;
  const specialSummary = [
    scene.controlActions?.length ? `${scene.controlActions.length} 项控制行动` : null,
    configuredConditions ? `${configuredConditions} 项启动条件` : null,
    scene.rules.length ? `保留 ${scene.rules.length} 条旧版规则` : null,
    scene.mainOutput?.outputType ? "已配置主输出" : null,
    scene.grandAutoOrderChange ? "自动换位" : null,
    scene.enemyTarget ? `固定敌方目标 ${scene.enemyTarget.replace("enemy_", "")}` : null,
  ].filter(Boolean).join(" · ");
  const showDetailed = (nextStep: CommandStep) => {
    if (nextStep === "basic" || nextStep === "control") editor.navigate(0, 0);
    setStep(nextStep);
    setQuickMode(false);
  };
  return <CommandWorkspace
    fixedPreparation={effectiveLayout === "simple" && activeStep === "prep"}
    advanced
    wave={0}
    waveCount={1}
    turn={activeTurnIndex}
    turns={scene.turns ?? []}
    quickMode={quickMode}
    onQuickModeChange={setQuickMode}
    timeline={timeline}
    onSelectTurn={(_, turn) => editor.navigate(0, turn)}
    onCopyTurn={() => void editor.mutate({ type: "copyTurn" })}
    step={activeStep}
    onStep={setStep}
    busy={editor.busy || projectBusy}
    error={projectError ?? editor.error}
    onTurn={turn => editor.navigate(0, turn)}
    onAddTurn={() => void editor.mutate({ type: "addTurn" })}
    onDeleteTurn={() => void editor.mutate({ type: "deleteTurn" })}
    configuredTurn={Boolean(activeTurn?.actions.length || activeTurn?.grandCardStrategy?.customRules?.length)}
  >
    {quickMode && <Flex className="command-quick-advanced" direction="column" gap="2">
      <Flex align="center" justify="between" wrap="wrap" gap="2">
        <GrandRoleSummary configs={grandServants} members={initialPartyMembers} definition={grandClassDefinition} />
        <Flex gap="2" wrap="wrap">
          <Button type="button" size="1" variant="soft" onClick={() => showDetailed("basic")}>冠位高级设置</Button>
          <Button type="button" size="1" variant="soft" onClick={() => showDetailed("attack")}>宝具与出卡策略</Button>
        </Flex>
      </Flex>
      {specialSummary && <Text size="1" color="gray" aria-label="已配置特殊规则">{specialSummary}</Text>}
    </Flex>}
    <AdvancedStrategyEditor
      key={`${scene.id}:${activeTurnIndex}:${activeStep}:${quickMode}`}
      quickMode={quickMode}
      skillEditorLayout={effectiveLayout}
      scene={scene}
      partyMembers={initialPartyMembers}
      faces={faces}
      skillIcons={skillIcons}
      commandSpellIcons={commandSpellIcons}
      mysticCode={mysticCode}
      homeMasterCode={homeMasterCode}
      mysticCodeGender={mysticCodeGender}
      skillTargetStatus={skillTargetStatus}
      skillSelection={skillSelection}
      disableAutoSkillTargetRecognition={disableAutoSkillTargetRecognition}
      grandServants={grandServants}
      grandClassDefinition={grandClassDefinition}
      grandCardStrategy={grandCardStrategy}
      grandCardPriorityEnabled={grandCardPriorityEnabled}
      onGrandServantsChange={value => void persistProject(() => onGrandServantsChange?.(value))}
      activeTurnIndex={activeTurnIndex}
      step={activeStep}
      onChange={scene => void editor.mutate({ type: "updateScene", scene })}
      onTurnChange={turn => void editor.mutate({ type: "updateTurn", turn })}
    />
  </CommandWorkspace>;
}
