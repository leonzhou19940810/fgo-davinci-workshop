import { Text } from "@radix-ui/themes";
import { AddRowTrigger } from "../../components/common/AddRowTrigger";
import { CommandDraftHeading } from "../../components/common/CommandDraftHeading";
import { CommandSpellChoice } from "../../components/common/CommandSpellChoice";
import { CommandSpellOptionButtons } from "../../components/common/CommandSpellOptionButtons";
import { MysticCodeChoice } from "../../components/common/MysticCodeChoice";
import { SkillOptionButtons } from "../../components/common/SkillOptionButtons";
import { SkillTargetChoices } from "../../components/common/SkillTargetChoices";
import { mysticCodeSkill } from "../../types/mysticCode";
import { EnemyTargetButtons } from "../battle/EnemyTargetSelector";
import { preparationDraftTitle, servantSlotIndex } from "../battle/battleSceneModel";
import { FaceChip } from "./AdvancedFaceChip";
import {
  type PartySlot
} from "./advancedCommandModel";
import type { AdvancedStrategyEditorProps } from "./advancedStrategyTypes";
import { useAdvancedStrategy } from "./useAdvancedStrategy";

export function AdvancedPreparationDraft({
  disableAutoSkillTargetRecognition,
  editingPrepIndex,
  faces,
  finishOrderChangeAction,
  finishPrepAction,
  finishStartupSkillSelection,
  grandAutoOrderChange,
  mainGrandSlot,
  mysticCode,
  mysticCodeGender,
  mysticSkillEntries,
  prepDraft,
  prepMembers,
  preparationDraftRef,
  selectStartupSkill,
  setEditingPrepIndex,
  setPrepDraft,
  skillEditorLayout,
  skillIcons,
  startupSelectableSlots
}: Pick<AdvancedStrategyEditorProps & ReturnType<typeof useAdvancedStrategy>,
  | "disableAutoSkillTargetRecognition"
  | "editingPrepIndex"
  | "faces"
  | "finishOrderChangeAction"
  | "finishPrepAction"
  | "finishStartupSkillSelection"
  | "grandAutoOrderChange"
  | "mainGrandSlot"
  | "mysticCode"
  | "mysticCodeGender"
  | "mysticSkillEntries"
  | "prepDraft"
  | "prepMembers"
  | "preparationDraftRef"
  | "selectStartupSkill"
  | "setEditingPrepIndex"
  | "setPrepDraft"
  | "skillEditorLayout"
  | "skillIcons"
  | "startupSelectableSlots"
>) {
  return <>{(
    !prepDraft ? (
      skillEditorLayout === "simple" ? null : <div className="command-entry-actions">            <AddRowTrigger
        onClick={() => setPrepDraft({ step: "source" })}
      >
        添加技能指令
      </AddRowTrigger>
        <button type="button" onClick={() => setPrepDraft({ step: "option", source: "commandSpell" })}><i className="command-diamond" />使用令咒</button><button type="button" onClick={() => setPrepDraft({ step: "target", source: "enemyTarget", option: "select" })}><i className="command-diamond" />选择敌方目标</button></div>
    ) : (
      <div ref={preparationDraftRef} className="command-inline-draft">
        <CommandDraftHeading
          title={preparationDraftTitle(prepDraft, editingPrepIndex != null)}
          hint={prepDraft.step === "source" ? "选择前排从者或御主礼装" : prepDraft.step === "option" ? "选择技能" : prepDraft.step === "target" ? "选择目标" : prepDraft.step === "orderChange" ? "从前排和后排各选择一名从者" : "选择技能选项"}
          onReselect={prepDraft.step === "option" && prepDraft.source !== "commandSpell" ? () => setPrepDraft({ step: "source" }) : undefined}
          onCancel={() => { setPrepDraft(null); setEditingPrepIndex(null); }}
        />
        <div className="battle-choice-row">
          {prepDraft.step === "source" ? (
            <>
              {[0, 1, 2].map((index) => {
                const member = prepMembers[index] ?? { servant: null, isSupport: false };
                const servant = member.servant;
                return (
                  <FaceChip
                    key={index}
                    servant={servant}
                    index={index}
                    src={servant ? faces[servant.variantKey] : null}
                    isSupport={member.isSupport}
                    onClick={() =>
                      setPrepDraft({
                        step: "option",
                        source: `servant_${index + 1}` as PartySlot,
                      })
                    }
                  />
                );
              })}
              <MysticCodeChoice code={mysticCode} gender={mysticCodeGender} onClick={() => setPrepDraft({ step: "option", source: "equipment" })} />
            </>
          ) : prepDraft.step === "option" ? (
            <>
              {prepDraft.source !== "equipment" && prepDraft.source !== "commandSpell" && (() => {
                const index = servantSlotIndex(prepDraft.source) ?? 0;
                const member = prepMembers[index] ?? { servant: null, isSupport: false };
                const servant = member.servant;
                return <FaceChip
                  servant={servant}
                  index={index}
                  src={servant ? faces[servant.variantKey] : null}
                  isSupport={member.isSupport}
                  selected
                  onClick={() => setPrepDraft({ step: "source" })}
                />;
              })()}
              {prepDraft.source === "equipment" && <MysticCodeChoice code={mysticCode} gender={mysticCodeGender} selected onClick={() => setPrepDraft({ step: "source" })} />}
              {prepDraft.source === "commandSpell" && <CommandSpellChoice gender={mysticCodeGender} selected onClick={() => setPrepDraft({ step: "option", source: "commandSpell" })} />}
              {prepDraft.source === "commandSpell"
                ? <div className="battle-option-group command-skill-options"><CommandSpellOptionButtons onSelect={option => setPrepDraft({ step: "target", source: prepDraft.source, option })} /></div>
                : (
                  <div className="battle-option-group command-skill-options">
                    <SkillOptionButtons
                      showLabel
                      servant={
                        prepDraft.source !== "equipment"
                          ? (prepMembers[servantSlotIndex(prepDraft.source) ?? 0]?.servant ?? null)
                          : null
                      }
                      skillIcons={skillIcons}
                      entries={prepDraft.source === "equipment" ? mysticSkillEntries : undefined}
                      onSelect={(skill) => selectStartupSkill(prepDraft.source, skill)}
                    />
                  </div>
                )}
            </>
          ) : prepDraft.step === "skillSelection" ? (
            <>
              {prepDraft.options.map((option) => (
                <button
                  type="button"
                  className="battle-option-btn"
                  key={option.index}
                  onClick={() => finishStartupSkillSelection(prepDraft, option)}
                >
                  {option.label}
                </button>
              ))}
            </>
          ) : prepDraft.step === "target" ? (
            <>
              {prepDraft.source === "enemyTarget" ? (
                <EnemyTargetButtons
                  ariaLabel="选择敌方目标"
                  onChange={(target) => { if (target) finishPrepAction(prepDraft, target); }}
                />
              ) : <>
                <SkillTargetChoices
                  allowNoTarget={prepDraft.allowNoTarget !== false}
                  onNoTarget={() => finishPrepAction(prepDraft, null)}
                  onOrderChange={
                    prepDraft.source === "equipment" &&
                      (disableAutoSkillTargetRecognition ||
                        mysticCodeSkill(mysticCode, prepDraft.option)?.targetingMode == null ||
                        mysticCodeSkill(mysticCode, prepDraft.option)?.targetingMode === "unknown")
                      ? () => setPrepDraft({
                        step: "orderChange",
                        source: "equipment",
                        option: prepDraft.option,
                        front: null,
                      })
                      : undefined
                  }
                >
                  {startupSelectableSlots.map((index) => {
                    const member = prepMembers[index] ?? { servant: null, isSupport: false };
                    const servant = member.servant;
                    return (
                      <FaceChip
                        key={index}
                        servant={servant}
                        index={index}
                        src={servant ? faces[servant.variantKey] : null}
                        isSupport={member.isSupport}
                        onClick={() => finishPrepAction(prepDraft, `servant_${index + 1}`)}
                      />
                    );
                  })}
                </SkillTargetChoices>
                {prepDraft.allowNoTarget === true && (
                  <Text size="1" color="gray" className="battle-targeting-mode-hint">
                    该技能存在可选择目标与无需选择目标两种形态
                  </Text>
                )}
              </>}
            </>
          ) : (
            <>
              {Array.from(
                { length: 6 },
                (_, index) => prepMembers[index] ?? { servant: null, isSupport: false }
              ).map((member, index) => {
                const servant = member.servant;
                const slot = `servant_${index + 1}` as PartySlot;
                const needsFront = prepDraft.front == null;
                const selectable =
                  Boolean(servant) &&
                  (needsFront
                    ? index < 3 || (grandAutoOrderChange === true && index === mainGrandSlot)
                    : index >= 3);
                return (
                  <FaceChip
                    key={index}
                    servant={servant}
                    index={index}
                    src={servant ? faces[servant.variantKey] : null}
                    active={selectable || prepDraft.front === slot}
                    selected={prepDraft.front === slot}
                    isSupport={member.isSupport}
                    onClick={() => {
                      if (!selectable) return;
                      if (needsFront) {
                        setPrepDraft({ ...prepDraft, front: slot });
                      } else {
                        finishOrderChangeAction(prepDraft, slot);
                      }
                    }}
                  />
                );
              })}
              <Text size="2" weight="medium" className="battle-order-change-hint">
                {prepDraft.front == null ? "选择前排" : "选择后排"}
              </Text>
            </>
          )}
        </div>
      </div>
    )
  )}</>;
}
