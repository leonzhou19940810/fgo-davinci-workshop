import {
  Cross2Icon,
} from "@radix-ui/react-icons";
import { Button, Dialog, Flex, Select, Text } from "@radix-ui/themes";
import { Fragment } from "react";
import { ActionRowControls } from "../../components/common/ActionRowControls";
import { SectionHeading } from "../../components/common/SectionHeading";
import { servantLabel } from "../../components/common/battleActorLabels";
import type {
  AdvancedCommandCardCondition
} from "../../types/command";
import { EnemyTargetSelector } from "../battle/EnemyTargetSelector";
import { SimplePreparationPanel } from "../battle/SimplePreparationPanel";
import { preparationEditDraft } from "../battle/battleSceneModel";
import {
  memberRefAt
} from "../team/partyServants";
import { AdvancedPreparationActionSummary } from "./AdvancedActionSummary";
import { AdvancedCommandCardButton } from "./AdvancedCommandCardButton";
import { AdvancedControlDraft } from "./AdvancedControlDraft";
import { GrandOutputSettings } from "./AdvancedGrandOutputSettings";
import { GrandCardStrategyPanel } from "./AdvancedGrandStrategyPanel";
import { AdvancedPreparationDraft } from "./AdvancedPreparationDraft";
import { QuickGrandNpPanel } from "./QuickGrandNpPanel";
import type { AdvancedStrategyEditorProps } from "./advancedStrategyTypes";
import { useAdvancedStrategy } from "./useAdvancedStrategy";

export function AdvancedStrategyEditor({
  quickMode = false,
  skillEditorLayout,
  scene,
  partyMembers,
  faces,
  skillIcons,
  commandSpellIcons,
  mysticCode,
  homeMasterCode,
  mysticCodeGender,
  skillTargetStatus,
  skillSelection,
  disableAutoSkillTargetRecognition,
  grandServants,
  grandClassDefinition,
  grandCardStrategy,
  onGrandServantsChange,
  activeTurnIndex,
  step,
  onChange,
  onTurnChange
}: AdvancedStrategyEditorProps) {
  const {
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
  } = useAdvancedStrategy({
    disableAutoSkillTargetRecognition, skillTargetStatus, skillSelection,
    activeTurnIndex,
    grandClassDefinition,
    grandServants,
    mysticCode,
    onChange,
    onTurnChange,
    partyMembers,
    scene,
  });

  const controlDraftEditor = <AdvancedControlDraft
    controlDraft={controlDraft}
    controlDraftRef={controlDraftRef}
    controlMembers={controlMembers}
    disableAutoSkillTargetRecognition={disableAutoSkillTargetRecognition}
    editingControlIndex={editingControlIndex}
    faces={faces}
    finishControlAction={finishControlAction}
    finishControlOrderChangeAction={finishControlOrderChangeAction}
    finishControlSkillSelection={finishControlSkillSelection}
    mysticCode={mysticCode}
    mysticCodeGender={mysticCodeGender}
    mysticSkillEntries={mysticSkillEntries}
    selectControlSkill={selectControlSkill}
    setControlDraft={setControlDraft}
    setEditingControlIndex={setEditingControlIndex}
    skillIcons={skillIcons}
  />
    ;

  const preparationDraftEditor = <AdvancedPreparationDraft
    disableAutoSkillTargetRecognition={disableAutoSkillTargetRecognition}
    editingPrepIndex={editingPrepIndex}
    faces={faces}
    finishOrderChangeAction={finishOrderChangeAction}
    finishPrepAction={finishPrepAction}
    finishStartupSkillSelection={finishStartupSkillSelection}
    grandAutoOrderChange={grandAutoOrderChange}
    mainGrandSlot={mainGrandSlot}
    mysticCode={mysticCode}
    mysticCodeGender={mysticCodeGender}
    mysticSkillEntries={mysticSkillEntries}
    prepDraft={prepDraft}
    prepMembers={prepMembers}
    preparationDraftRef={preparationDraftRef}
    selectStartupSkill={selectStartupSkill}
    setEditingPrepIndex={setEditingPrepIndex}
    setPrepDraft={setPrepDraft}
    skillEditorLayout={skillEditorLayout}
    skillIcons={skillIcons}
    startupSelectableSlots={startupSelectableSlots}
  />
    ;

  return (
    <div className={`advanced-strategy-editor${quickMode ? " is-quick-actions" : ""}`}>
      {step === "basic" && activeTurnIndex === 0 && <section className="battle-phase advanced-strategy-section">
        <SectionHeading rail english="GRAND">冠位配置</SectionHeading>
        <div className="advanced-main-output-grid">
          <span className="advanced-delete-spacer" aria-hidden />
          <GrandOutputSettings
            compact
            partyMembers={partyMembers}
            faces={faces}
            grandServants={grandServants}
            grandClassDefinition={grandClassDefinition}
            onChange={onGrandServantsChange}
          />
        </div>
      </section>}

      {step === "basic" && activeTurnIndex === 0 && <section className="battle-phase advanced-strategy-section">
        <SectionHeading
          rail
          english="STARTUP"
          className="command-heading-with-action"
          accessory={
          mainGrandSlot != null && grandAutoOrderChange != null ? (
            <Button
              type="button"
              variant="ghost"
              color="gray"
              className="command-heading-action"
              onClick={() => onChange({ ...scene, grandAutoOrderChange: !grandAutoOrderChange })}
            >
              {grandAutoOrderChange ? "改为配置指令卡" : "改为自动换位"}
            </Button>
          ) : undefined
        }
        >启动条件</SectionHeading>
        <div className="advanced-condition-row">
          <span className="advanced-delete-spacer" aria-hidden />
          {mainGrandSlot != null && grandAutoOrderChange == null ? (
            <div className="advanced-grand-order-choice">
              <Text size="2" weight="medium">
                {orderChangeLabel}配置在后排，是否自动换位至前排？
              </Text>
              <div className="battle-choice-row">
                <button
                  type="button"
                  className="battle-option-btn"
                  onClick={() => onChange({ ...scene, grandAutoOrderChange: true })}
                >
                  是
                </button>
                <button
                  type="button"
                  className="battle-option-btn"
                  onClick={() => onChange({ ...scene, grandAutoOrderChange: false })}
                >
                  否
                </button>
              </div>
            </div>
          ) : mainGrandSlot != null && grandAutoOrderChange === true ? (
            <div className="advanced-grand-order-note">
              <Text size="2" weight="medium">
                第一回合会自动将
                {mainGrandServant ? ` ${mainGrandServant.name_cn} ` : orderChangeLabel}
                和前排指令卡最多的从者交换。
              </Text>
            </div>
          ) : (
            <div className="advanced-manual-startup-condition">
              <div className="advanced-card-row">
                {commandConditions.map((card) => (
                  <AdvancedCommandCardButton
                    key={card.slot}
                    card={card}
                    partyMembers={partyMembers}
                    faces={faces}
                    onClick={() => setEditingCardSlot(card.slot)}
                  />
                ))}
              </div>
            </div>
          )}
        </div>
      </section>}

      {step === "control" && activeTurnIndex === 0 && <section className="battle-phase advanced-strategy-section">
        <div className="advanced-rule-section">
          {controlActions.map((action, index) => (
            <Fragment key={action.id}>
              <div className="battle-action-row committed advanced-action-row">
                <button
                  type="button"
                  className="advanced-inline-delete"
                  aria-label="删除控制行动"
                  disabled={controlDraft != null}
                  onClick={() => updateControlActions(controlActions.filter((_, i) => i !== index))}
                >
                  <Cross2Icon width={13} height={13} />
                </button>
                <ActionRowControls
                  index={index}
                  count={controlActions.length}
                  disabled={controlDraft != null}
                  onEdit={() => { setEditingControlIndex(index); setControlDraft({ step: "source" }); }}
                  onMove={direction => { const next = [...controlActions];[next[index], next[index + direction]] = [next[index + direction], next[index]]; updateControlActions(next); }}
                />
                <AdvancedPreparationActionSummary
                  action={action}
                  partyMembers={controlActionLineups[index] ?? partyMembers}
                  faces={faces}
                  skillIcons={skillIcons}
                  commandSpellIcons={commandSpellIcons}
                  mysticCode={mysticCode}
                  homeMasterCode={homeMasterCode}
                  mysticCodeGender={mysticCodeGender}
                />
              </div>
              {editingControlIndex === index && controlDraftEditor}
            </Fragment>
          ))}
          {editingControlIndex == null && controlDraftEditor}
        </div>
      </section>}

      {step === "prep" && <section className="battle-phase advanced-strategy-section quick-preparation-phase">
        {quickMode && <SectionHeading english="SKILLS">技能顺序</SectionHeading>}
        <SimplePreparationPanel
          inlineTargets={quickMode}
          usedSkills={usedSkills}
          actionCount={startupActions.length}
          enabled={skillEditorLayout === "simple"}
          members={currentPartyMembers}
          faces={faces}
          skillIcons={skillIcons}
          mysticCode={mysticCode}
          gender={mysticCodeGender}
          disableAutoSkillTargetRecognition={disableAutoSkillTargetRecognition}
          skillTargetStatus={skillTargetStatus}
          skillSelection={skillSelection}
          isSkillLoading={servant => skillTargetStatus.isLoading(servant) || skillSelection.isLoading(servant)}
          disabled={prepDraft != null}
          onAction={commitPrep}
        >
          <div className="advanced-rule-section">
            {startupActions.map((action, index) => (
              <Fragment key={action.id}>
                <div className="battle-action-row committed advanced-action-row">
                  <button
                    type="button"
                    className="advanced-inline-delete"
                    aria-label="删除行动"
                    disabled={prepDraft != null}
                    onClick={() => updateStartupActions(startupActions.filter((_, i) => i !== index))}
                  >
                    <Cross2Icon width={13} height={13} />
                  </button>
                  <ActionRowControls
                    index={index}
                    count={startupActions.length}
                    disabled={prepDraft != null}
                    onEdit={() => { setEditingPrepIndex(index); setPrepDraft(preparationEditDraft(action)); }}
                    onMove={direction => { const next = [...startupActions];[next[index], next[index + direction]] = [next[index + direction], next[index]]; updateStartupActions(next); }}
                  />
                  <AdvancedPreparationActionSummary
                    action={action}
                    partyMembers={startupActionLineups[index] ?? partyMembers}
                    faces={faces}
                    skillIcons={skillIcons}
                    commandSpellIcons={commandSpellIcons}
                    mysticCode={mysticCode}
                    homeMasterCode={homeMasterCode}
                    mysticCodeGender={mysticCodeGender}
                  />
                </div>
                {editingPrepIndex === index && preparationDraftEditor}
              </Fragment>
            ))}
            {editingPrepIndex == null && preparationDraftEditor}
          </div>
        </SimplePreparationPanel>
      </section>}

      {step === "enemy" && <EnemyTargetSelector
        className="advanced-strategy-section"
        value={scene.enemyTarget}
        onChange={(enemyTarget) => onChange({ ...scene, enemyTarget })}
      />}

      {quickMode && <QuickGrandNpPanel
        strategy={activeTurn.grandCardStrategy ?? grandCardStrategy}
        members={currentPartyMembers}
        faces={faces}
        disabled={hasActionDraft}
        onChange={strategy => onTurnChange({ ...activeTurn, grandCardStrategy: strategy })}
      />}

      {step === "attack" && (
        <GrandCardStrategyPanel
          strategy={activeTurn.grandCardStrategy ?? grandCardStrategy}
          embedded
          partyMembers={partyMembers}
          faces={faces}
          onChange={strategy => onTurnChange({ ...activeTurn, grandCardStrategy: strategy })}
        />
      )}

      <Dialog.Root
        open={editingCardSlot != null && editingCard != null}
        onOpenChange={(open) => {
          if (!open) setEditingCardSlot(null);
        }}
      >
        <Dialog.Content maxWidth="360px">
          <Dialog.Title>设置指令卡</Dialog.Title>
          <Dialog.Description className="sr-only">
            设置指令卡匹配的从者和色卡条件。
          </Dialog.Description>
          {editingCard && (
            <div className="advanced-card-editor">
              <label>
                从者
                <Select.Root
                  value={editingCard.servant}
                  onValueChange={(value) => {
                    const ref =
                      value === "any"
                        ? { memberId: null, servantId: null, isSupport: false }
                        : memberRefAt(partyMembers, value);
                    updateCommandCard(editingCard.slot, (prev) => ({
                      ...prev,
                      servant: value as AdvancedCommandCardCondition["servant"],
                      memberId: ref.memberId,
                      servantId: ref.servantId,
                      isSupport: ref.isSupport,
                      minCritChance: null,
                    }));
                  }}
                >
                  <Select.Trigger aria-label="从者" />
                  <Select.Content>
                    <Select.Item value="any">任意</Select.Item>
                    <Select.Item value="servant_1">{servantLabel(0, partyLineup[0] ?? null)}</Select.Item>
                    <Select.Item value="servant_2">{servantLabel(1, partyLineup[1] ?? null)}</Select.Item>
                    <Select.Item value="servant_3">{servantLabel(2, partyLineup[2] ?? null)}</Select.Item>
                  </Select.Content>
                </Select.Root>
              </label>
              <label>
                色卡
                <Select.Root
                  value={editingCard.suit}
                  onValueChange={(value) =>
                    updateCommandCard(editingCard.slot, (prev) => ({
                      ...prev,
                      suit: value as AdvancedCommandCardCondition["suit"],
                      minCritChance: null,
                    }))
                  }
                >
                  <Select.Trigger aria-label="色卡" />
                  <Select.Content>
                    <Select.Item value="any">任意</Select.Item>
                    <Select.Item value="buster">红卡</Select.Item>
                    <Select.Item value="arts">蓝卡</Select.Item>
                    <Select.Item value="quick">绿卡</Select.Item>
                  </Select.Content>
                </Select.Root>
              </label>
            </div>
          )}
          <Flex justify="end" mt="4">
            <Dialog.Close>
              <Button type="button">完成</Button>
            </Dialog.Close>
          </Flex>
        </Dialog.Content>
      </Dialog.Root>
    </div>
  );
}
