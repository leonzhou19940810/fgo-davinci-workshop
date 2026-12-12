import { Text } from "@radix-ui/themes";
import { AddRowTrigger } from "../../components/common/AddRowTrigger";
import { CommandDraftHeading } from "../../components/common/CommandDraftHeading";
import { MysticCodeChoice } from "../../components/common/MysticCodeChoice";
import { SkillOptionButtons } from "../../components/common/SkillOptionButtons";
import { SkillTargetChoices } from "../../components/common/SkillTargetChoices";
import { mysticCodeSkill } from "../../types/mysticCode";
import { servantSlotIndex } from "../battle/battleSceneModel";
import { FaceChip } from "./AdvancedFaceChip";
import {
  type FrontServant,
  type PartySlot
} from "./advancedCommandModel";
import type { AdvancedStrategyEditorProps } from "./advancedStrategyTypes";
import { useAdvancedStrategy } from "./useAdvancedStrategy";

export function AdvancedControlDraft({
  controlDraft,
  controlDraftRef,
  controlMembers,
  disableAutoSkillTargetRecognition,
  editingControlIndex,
  faces,
  finishControlAction,
  finishControlOrderChangeAction,
  finishControlSkillSelection,
  mysticCode,
  mysticCodeGender,
  mysticSkillEntries,
  selectControlSkill,
  setControlDraft,
  setEditingControlIndex,
  skillIcons
}: Pick<AdvancedStrategyEditorProps & ReturnType<typeof useAdvancedStrategy>,
  | "controlDraft"
  | "controlDraftRef"
  | "controlMembers"
  | "disableAutoSkillTargetRecognition"
  | "editingControlIndex"
  | "faces"
  | "finishControlAction"
  | "finishControlOrderChangeAction"
  | "finishControlSkillSelection"
  | "mysticCode"
  | "mysticCodeGender"
  | "mysticSkillEntries"
  | "selectControlSkill"
  | "setControlDraft"
  | "setEditingControlIndex"
  | "skillIcons"
>) {
  return <>{(
    !controlDraft ? (
      <div className="command-entry-actions">
        <AddRowTrigger iconSize={16} transparentIconBackground onClick={() => setControlDraft({ step: "source" })}>
          添加控制指令
        </AddRowTrigger>
      </div>
    ) : (
      <div ref={controlDraftRef} className="command-inline-draft">
        <CommandDraftHeading
          title={editingControlIndex != null ? "编辑控制指令" : "添加控制指令"}
          hint={controlDraft.step === "source" ? "选择前排从者或御主礼装" : controlDraft.step === "option" ? "选择技能" : controlDraft.step === "target" ? "选择目标" : controlDraft.step === "orderChange" ? "从前排和后排各选择一名从者" : "选择技能选项"}
          onReselect={controlDraft.step === "option" ? () => setControlDraft({ step: "source" }) : undefined}
          onCancel={() => { setControlDraft(null); setEditingControlIndex(null); }}
        />
        <div className="battle-choice-row">
          {controlDraft.step === "source" ? (
            <>
              {[0, 1, 2].map((index) => {
                const member = controlMembers[index] ?? { servant: null, isSupport: false };
                const servant = member.servant;
                return (
                  <FaceChip
                    key={index}
                    servant={servant}
                    index={index}
                    src={servant ? faces[servant.variantKey] : null}
                    isSupport={member.isSupport}
                    onClick={() =>
                      setControlDraft({
                        step: "option",
                        source: `servant_${index + 1}` as FrontServant,
                      })
                    }
                  />
                );
              })}
              <MysticCodeChoice code={mysticCode} gender={mysticCodeGender} onClick={() => setControlDraft({ step: "option", source: "equipment" })} />
            </>
          ) : controlDraft.step === "option" ? (
            <>
              {controlDraft.source !== "equipment" && (() => {
                const index = servantSlotIndex(controlDraft.source) ?? 0;
                const member = controlMembers[index] ?? { servant: null, isSupport: false };
                const servant = member.servant;
                return <FaceChip
                  servant={servant}
                  index={index}
                  src={servant ? faces[servant.variantKey] : null}
                  isSupport={member.isSupport}
                  selected
                  onClick={() => setControlDraft({ step: "source" })}
                />;
              })()}
              {controlDraft.source === "equipment" && <MysticCodeChoice code={mysticCode} gender={mysticCodeGender} selected onClick={() => setControlDraft({ step: "source" })} />}
              <div className="battle-option-group command-skill-options">
                <SkillOptionButtons
                  showLabel
                  servant={
                    controlDraft.source !== "equipment"
                      ? (controlMembers[servantSlotIndex(controlDraft.source) ?? 0]?.servant ?? null)
                      : null
                  }
                  skillIcons={skillIcons}
                  entries={controlDraft.source === "equipment" ? mysticSkillEntries : undefined}
                  onSelect={(skill) => selectControlSkill(controlDraft.source, skill)}
                />
              </div>
            </>
          ) : controlDraft.step === "skillSelection" ? (
            <>
              {controlDraft.options.map((option) => (
                <button
                  type="button"
                  className="battle-option-btn"
                  key={option.index}
                  onClick={() => finishControlSkillSelection(controlDraft, option)}
                >
                  {option.label}
                </button>
              ))}
            </>
          ) : controlDraft.step === "target" ? (
            <>
              <SkillTargetChoices
                allowNoTarget={controlDraft.allowNoTarget !== false}
                onNoTarget={() => finishControlAction(controlDraft, null)}
                onOrderChange={
                  controlDraft.source === "equipment" &&
                    (disableAutoSkillTargetRecognition ||
                      mysticCodeSkill(mysticCode, controlDraft.option)?.targetingMode == null ||
                      mysticCodeSkill(mysticCode, controlDraft.option)?.targetingMode === "unknown")
                    ? () => setControlDraft({
                      step: "orderChange",
                      source: "equipment",
                      option: controlDraft.option,
                      front: null,
                    })
                    : undefined
                }
              >
                {controlMembers
                  .slice(0, 3)
                  .map((member, index) => {
                    const servant = member.servant;
                    return (
                      <FaceChip
                        key={index}
                        servant={servant}
                        index={index}
                        src={servant ? faces[servant.variantKey] : null}
                        isSupport={member.isSupport}
                        onClick={() => finishControlAction(controlDraft, `servant_${index + 1}`)}
                      />
                    );
                  })}
              </SkillTargetChoices>
              {controlDraft.allowNoTarget === true && (
                <Text size="1" color="gray" className="battle-targeting-mode-hint">
                  该技能存在可选择目标与无需选择目标两种形态
                </Text>
              )}
            </>
          ) : (
            <>
              {Array.from(
                { length: 6 },
                (_, index) => controlMembers[index] ?? { servant: null, isSupport: false }
              ).map((member, index) => {
                const servant = member.servant;
                const slot = `servant_${index + 1}` as PartySlot;
                const needsFront = controlDraft.front == null;
                const selectable = Boolean(servant) && (needsFront ? index < 3 : index >= 3);
                return (
                  <FaceChip
                    key={index}
                    servant={servant}
                    index={index}
                    src={servant ? faces[servant.variantKey] : null}
                    active={selectable || controlDraft.front === slot}
                    selected={controlDraft.front === slot}
                    isSupport={member.isSupport}
                    onClick={() => {
                      if (!selectable) return;
                      if (needsFront) {
                        setControlDraft({ ...controlDraft, front: slot });
                      } else {
                        finishControlOrderChangeAction(controlDraft, slot);
                      }
                    }}
                  />
                );
              })}
              <Text size="2" weight="medium" className="battle-order-change-hint">
                {controlDraft.front == null ? "选择前排" : "选择后排"}
              </Text>
            </>
          )}
        </div>
      </div>
    )
  )}</>;
}
