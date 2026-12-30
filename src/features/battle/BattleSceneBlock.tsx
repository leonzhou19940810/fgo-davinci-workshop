import { ChevronDownIcon, ChevronUpIcon } from "@radix-ui/react-icons";
import { IconButton, Text } from "@radix-ui/themes";
import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { ActionRowControls } from "../../components/common/ActionRowControls";
import { AddRowTrigger } from "../../components/common/AddRowTrigger";
import { CommandDraftHeading } from "../../components/common/CommandDraftHeading";
import { CommandSpellChoice } from "../../components/common/CommandSpellChoice";
import { CommandSpellOptionButtons } from "../../components/common/CommandSpellOptionButtons";
import { MysticCodeChoice } from "../../components/common/MysticCodeChoice";
import { SectionHeading } from "../../components/common/SectionHeading";
import { SkillOptionButtons } from "../../components/common/SkillOptionButtons";
import { SkillTargetChoices } from "../../components/common/SkillTargetChoices";
import { convertFileSrc } from "../../tauri";
import type { MysticCodeGender, SkillEditorLayout } from "../../types/appUiSettings";
import type {
  AttackCard,
  BattleTurn,
  PreparationAction,
} from "../../types/command";
import { mysticCodeSkill, type MysticCode } from "../../types/mysticCode";
import type { Servant } from "../../types/servant";
import { GrandCardStrategyPanel } from "../advanced/AdvancedGrandStrategyPanel";
import {
  deriveMembersAfterAttackCards,
  deriveMembersAfterPreparationActions,
  memberRefAt,
  partyMembersToServants,
  resolveMemberRefIndex,
  toPartyMembers,
  type PartyMember
} from "../team/partyServants";
import { useServantFaceImages } from "../team/useServantFaceImages";
import { useServantSkillIcons, type SkillIcons } from "../team/useServantSkillIcons";
import { AttackCommandDraft } from "./AttackCommandDraft";
import { ActionClearButton, ActionDeleteButton, AttackActionFace, PreparationActionSummary, ServantFaceButton } from "./BattleActionSummary";
import type { CommandStep } from "./CommandWorkspace";
import { CardComboPicker } from "./CardComboPicker";
import { CriticalStrategyEditor } from "./CriticalStrategyEditor";
import { EnemyTargetButtons, EnemyTargetSelector } from "./EnemyTargetSelector";
import { QuickNpPalette } from "./QuickNpPalette";
import { SimplePreparationPanel } from "./SimplePreparationPanel";
import { attackSlotLabel, attackSummary } from "./attackSummaryLabels";
import {
  CARD_LABELS,
  FIXED_ATTACK_CARD_COUNT,
  createId,
  emptyLegacyFields,
  normalizeAttackPriority,
  preparationDraftTitle,
  preparationEditDraft,
  sourceIndex,
  type AttackDraft,
  type AttackSource,
  type EnemyTarget,
  type PartySlot,
  type PrepDraft,
  type PrepSource
} from "./battleSceneModel";
import {
  makeOrderChangeAction,
  makePreparationAction,
  selectPreparationSkillOption,
  startPreparationSkill,
  type PreparationResult
} from "./preparationActions";
import { collectPreparationSkillUsage, type PreparationSkillUsage } from "./preparationSkillUsage";
import { useCommandSpellSkillIcons } from "./useCommandSpellSkillIcons";
import { useServantSkillSelections } from "./useServantSkillSelections";
import { useServantSkillTargeting } from "./useServantSkillTargeting";

interface BattleSceneBlockProps {
  quickMode?: boolean;
  previousSkillUsage?: PreparationSkillUsage;
  skillEditorLayout?: SkillEditorLayout;
  scene: BattleTurn;
  partyServants: (Servant | null)[];
  partyMembers?: PartyMember[];
  disableAutoSkillTargetRecognition?: boolean;
  mysticCode?: MysticCode | null;
  homeMasterCode?: MysticCode | null;
  mysticCodeGender?: MysticCodeGender;
  turnAttackModesEnabled?: boolean;
  step?: CommandStep;
  onChange: (updated: BattleTurn) => void;
}

export function BattleSceneBlock({
  quickMode = false,
  previousSkillUsage,
  skillEditorLayout = "guided",
  scene,
  partyServants,
  partyMembers,
  disableAutoSkillTargetRecognition = false,
  mysticCode = null,
  homeMasterCode = null,
  mysticCodeGender = "female",
  turnAttackModesEnabled = false,
  step,
  onChange
}: BattleSceneBlockProps) {
  const preparationDraftRef = useRef<HTMLDivElement>(null);
  const [editingPrepIndex, setEditingPrepIndex] = useState<number | null>(null);
  const [prepDraft, setPrepDraft] = useState<PrepDraft | null>(null);
  const [attackDraft, setAttackDraft] = useState<AttackDraft | null>(null);
  const [specialOpen, setSpecialOpen] = useState(false);
  const hasDraft = Boolean(prepDraft || attackDraft);
  useEffect(() => {
    if (!hasDraft) return;
    const cancel = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setPrepDraft(null);
      setEditingPrepIndex(null);
      setAttackDraft(null);
    };
    document.addEventListener("keydown", cancel);
    return () => document.removeEventListener("keydown", cancel);
  }, [hasDraft]);
  useEffect(() => {
    const draft = prepDraft ? preparationDraftRef.current : attackDraft ? document.querySelector(".command-content .command-attack-draft") : null;
    draft?.scrollIntoView({ block: "nearest" });
  }, [prepDraft, attackDraft, editingPrepIndex]);
  const initialPartyMembers = useMemo(
    () => partyMembers ?? toPartyMembers(partyServants),
    [partyMembers, partyServants]
  );
  const initialPartyServants = partyMembersToServants(initialPartyMembers);
  const faces = useServantFaceImages(initialPartyServants);
  const skillIcons = useServantSkillIcons(initialPartyServants);
  const commandSpellIcons = useCommandSpellSkillIcons();
  const skillTargetStatus = useServantSkillTargeting(initialPartyServants);
  const skillSelection = useServantSkillSelections(initialPartyServants);
  const mysticSkillEntries: SkillIcons = [1, 2, 3].map((slot) => {
    const skill = mysticCode?.skills.find((entry) => entry.slot === slot);
    return {
      src: skill?.iconPath ? convertFileSrc(skill.iconPath) : null,
      name: skill?.name ?? "",
    };
  }) as SkillIcons;
  const attackMode = turnAttackModesEnabled || quickMode ? (scene.attackMode ?? "normal") : "normal";
  const preparationActions = useMemo(
    () =>
      scene.preparationActions ??
      [
        ...(scene.servantActions ?? []),
        ...(scene.equipmentActions ?? []),
        ...(scene.commandSpellActions ?? []),
      ],
    [
      scene.commandSpellActions,
      scene.equipmentActions,
      scene.preparationActions,
      scene.servantActions,
    ]
  );
  const preparationActionLineups = useMemo(() => {
    const lineups: PartyMember[][] = [];
    let lineup = initialPartyMembers;
    for (const action of preparationActions) {
      lineups.push(lineup);
      lineup = deriveMembersAfterPreparationActions(lineup, [action]);
    }
    return lineups;
  }, [initialPartyMembers, preparationActions]);
  const currentPartyMembers = useMemo(
    () => deriveMembersAfterPreparationActions(initialPartyMembers, preparationActions),
    [initialPartyMembers, preparationActions]
  );
  const usedSkills = useMemo(
    () => collectPreparationSkillUsage(initialPartyMembers, preparationActions, previousSkillUsage),
    [initialPartyMembers, preparationActions, previousSkillUsage]
  );
  const draftPartyMembers = editingPrepIndex == null ? currentPartyMembers : preparationActionLineups[editingPrepIndex] ?? initialPartyMembers;
  const commitPrep = (action: PreparationAction) => {
    updatePreparationActions(editingPrepIndex == null ? [...preparationActions, action] : preparationActions.map((existing, index) => index === editingPrepIndex ? { ...action, id: existing.id } : existing));
    setPrepDraft(null); setEditingPrepIndex(null);
  };
  const attackPriority = useMemo(
    () => normalizeAttackPriority(scene.attackPriority ?? []),
    [scene.attackPriority]
  );
  const attackActionLineups = useMemo(
    () =>
      attackPriority.map((_, index) =>
        deriveMembersAfterAttackCards(
          currentPartyMembers,
          attackPriority.slice(0, index)
        )
      ),
    [attackPriority, currentPartyMembers]
  );
  const currentAttackPartyMembers = useMemo(
    () => deriveMembersAfterAttackCards(currentPartyMembers, attackPriority),
    [attackPriority, currentPartyMembers]
  );
  const updatePreparationActions = (next: PreparationAction[]) => {
    onChange(emptyLegacyFields({ ...scene, preparationActions: next }));
  };

  const updateAttackPriority = (next: AttackCard[]) => {
    onChange(emptyLegacyFields({ ...scene, attackPriority: next }));
  };

  const emptyAttackIndex = attackPriority.findIndex(card => !card.card);
  const quickAttackIndex = emptyAttackIndex < 0 ? attackPriority.length : emptyAttackIndex;
  const quickAttackMembers = attackActionLineups[quickAttackIndex] ?? currentAttackPartyMembers;
  const addQuickNp = (index: number) => {
    const source = `servant_${index + 1}` as AttackSource;
    const ref = memberRefAt(quickAttackMembers, source);
    const next = [...attackPriority];
    next[quickAttackIndex] = {
      ...(next[quickAttackIndex] ?? { id: createId("atk") }),
      card: `${source}_np`, memberId: ref.memberId, servantId: ref.servantId, isSupport: ref.isSupport,
    };
    updateAttackPriority(next);
  };

  const quickNpOrders = quickAttackMembers.slice(0, 3).map(member => attackPriority.flatMap((card, index) => {
    const match = card.card?.match(/^servant_([1-3])_np$/);
    if (!match) return [];
    const lineup = attackActionLineups[index] ?? currentPartyMembers;
    // Do not bulk-cancel stale or ambiguous legacy references via a fallback slot.
    if (card.memberId != null && !lineup.some(candidate => candidate.memberId === card.memberId)) return [];
    if (card.memberId == null && card.servantId != null && lineup.filter(candidate => candidate.servant?.id === card.servantId && candidate.isSupport === (card.isSupport === true)).length !== 1) return [];
    const sourceIndex = resolveMemberRefIndex(lineup, `servant_${match[1]}`, card.memberId, card.servantId, card.isSupport);
    const sourceMember = sourceIndex == null ? null : lineup[sourceIndex];
    const sameLegacyIdentity = (candidate: PartyMember) => candidate.servant != null && candidate.servant.id === member.servant?.id && candidate.isSupport === member.isSupport;
    const sameMember = member.memberId != null ? sourceMember?.memberId === member.memberId
      : sourceMember != null && sameLegacyIdentity(sourceMember) && quickAttackMembers.filter(sameLegacyIdentity).length === 1;
    return sameMember ? [index + 1] : [];
  }));
  const toggleQuickNp = (index: number) => {
    const selected = quickNpOrders[index];
    if (!selected.length) { addQuickNp(index); return; }
    updateAttackPriority(attackPriority.flatMap((card, cardIndex) => !selected.includes(cardIndex + 1) ? [card]
      : cardIndex < FIXED_ATTACK_CARD_COUNT ? [{ ...card, card: null, memberId: null, servantId: null, isSupport: false }] : []));
  };

  const updateAttackMode = (attackMode: "normal" | "critical" | "advanced") => {
    setAttackDraft(null);
    onChange(emptyLegacyFields({ ...scene, attackMode }));
  };

  const updateEnemyTarget = (enemyTarget: EnemyTarget | null) => {
    onChange(emptyLegacyFields({ ...scene, enemyTarget }));
  };

  const preparationContext = { members: draftPartyMembers, mysticCode, disableAutoSkillTargetRecognition, skillTargetStatus, skillSelection };
  const applyPreparationResult = (result: PreparationResult) => {
    if (result.type === "action") commitPrep(result.action);
    else setPrepDraft(result.draft);
  };
  const finishPrepAction = (draft: Extract<PrepDraft, { step: "target" }>, target: string | null) => {
    commitPrep(makePreparationAction(draft, target, draftPartyMembers));
  };
  const selectPrepSkill = (source: PrepSource, skill: string) => {
    applyPreparationResult(startPreparationSkill(preparationContext, source, skill));
  };
  const finishSkillSelection = (draft: Extract<PrepDraft, { step: "skillSelection" }>, option: { index: number; label: string }) => {
    applyPreparationResult(selectPreparationSkillOption(preparationContext, draft, option));
  };
  const finishOrderChangeAction = (draft: Extract<PrepDraft, { step: "orderChange" }>, back: PartySlot) => {
    const action = makeOrderChangeAction(draft, back, draftPartyMembers);
    if (action) commitPrep(action);
  };

  const finishAttackAction = (source: AttackSource, option: string) => {
    const next = [...attackPriority];
    const card = `${source}_${option}`;
    const draftMembers = attackDraft?.targetIndex != null
      ? attackActionLineups[attackDraft.targetIndex] ?? currentPartyMembers
      : currentAttackPartyMembers;
    const ref = memberRefAt(draftMembers, source);
    const patch = {
      card,
      memberId: ref.memberId,
      servantId: ref.servantId,
      isSupport: ref.isSupport,
    };
    if (attackDraft?.targetIndex != null) {
      next[attackDraft.targetIndex] = {
        ...(next[attackDraft.targetIndex] ?? { id: createId("atk") }),
        ...patch,
      };
    } else {
      next.push({ id: createId("atk"), ...patch });
    }
    updateAttackPriority(next);
    setAttackDraft(null);
  };

  const clearAttackAction = (index: number) => {
    const next = [...attackPriority];
    if (!next[index]) return;
    next[index] = {
      ...next[index], card: null, memberId: null, servantId: null, isSupport: false,
    };
    updateAttackPriority(next);
    if (attackDraft?.targetIndex === index) {
      setAttackDraft(null);
    }
  };

  const renderAttackDraft = (draft: AttackDraft, draftPartyMembers: PartyMember[]) => (
    <AttackCommandDraft
      key={`attack-draft-${draft.targetIndex ?? "new"}`}
      draft={draft}
      members={draftPartyMembers}
      faces={faces}
      onDraftChange={setAttackDraft}
      onSelect={finishAttackAction}
      onCancel={() => setAttackDraft(null)}
    />
  );

  const preparationDraftEditor = (
    <div ref={preparationDraftRef} className={`battle-add-row${prepDraft ? " command-inline-draft" : ""}`}>
      {prepDraft && <CommandDraftHeading
        title={preparationDraftTitle(prepDraft, editingPrepIndex != null)}
        hint={prepDraft.step === "source" ? "选择前排从者或御主礼装" : prepDraft.step === "option" ? "选择技能" : prepDraft.step === "target" ? "选择目标" : prepDraft.step === "orderChange" ? "从前排和后排各选择一名从者" : "选择技能选项"}
        onReselect={prepDraft.step === "option" && prepDraft.source !== "commandSpell" ? () => setPrepDraft({ step: "source" }) : undefined}
        onCancel={() => { setPrepDraft(null); setEditingPrepIndex(null); }}
      />}
      {!prepDraft ? (
        skillEditorLayout === "simple" ? null : <div className="command-entry-actions">
          <AddRowTrigger iconSize={16} transparentIconBackground onClick={() => setPrepDraft({ step: "source" })}>添加技能指令</AddRowTrigger>
          <button type="button" onClick={() => setPrepDraft({ step: "option", source: "commandSpell" })}><i className="command-diamond" />使用令咒</button>
          <button type="button" onClick={() => setPrepDraft({ step: "target", source: "enemyTarget", option: "select" })}><i className="command-diamond" />选择敌方目标</button>
        </div>
      ) : prepDraft.step === "source" ? (
        <div className="battle-choice-row">
          {draftPartyMembers.slice(0, 3).map((member, index) => {
            const servant = member.servant;
            return (
              <ServantFaceButton
                key={index}
                servant={servant}
                index={index}
                faceSrc={servant ? faces[servant.variantKey] : null}
                isSupport={member.isSupport}
                onClick={() =>
                  setPrepDraft({
                    step: "option",
                    source: `servant_${index + 1}` as PrepSource,
                  })
                }
              />
            );
          })}
          <MysticCodeChoice code={mysticCode} gender={mysticCodeGender} onClick={() => setPrepDraft({ step: "option", source: "equipment" })} />
        </div>
      ) : prepDraft.step === "option" ? (
        <div className="battle-choice-row">
          {prepDraft.source !== "equipment" &&
            prepDraft.source !== "commandSpell" && (
              (() => {
                const index = sourceIndex(prepDraft.source) ?? 0;
                const member = draftPartyMembers[index] ?? { servant: null, isSupport: false };
                const servant = member.servant;
                return (
                  <ServantFaceButton
                    servant={servant}
                    index={index}
                    faceSrc={servant ? faces[servant.variantKey] : null}
                    isSupport={member.isSupport}
                    selected
                    onClick={() => setPrepDraft({ step: "source" })}
                  />
                );
              })()
            )}
          {prepDraft.source === "equipment" && (
            <MysticCodeChoice code={mysticCode} gender={mysticCodeGender} selected onClick={() => setPrepDraft({ step: "source" })} />
          )}
          {prepDraft.source === "commandSpell" && (
            <CommandSpellChoice gender={mysticCodeGender} selected onClick={() => setPrepDraft({ step: "option", source: "commandSpell" })} />
          )}
          <div className="battle-option-group command-skill-options">
            {prepDraft.source === "commandSpell"
              ? <CommandSpellOptionButtons onSelect={option => setPrepDraft({ step: "target", source: prepDraft.source, option })} />
              : (
                <SkillOptionButtons
                  showLabel
                  servant={
                    prepDraft.source !== "equipment"
                      ? (draftPartyMembers[sourceIndex(prepDraft.source) ?? 0]?.servant ?? null)
                      : null
                  }
                  skillIcons={skillIcons}
                  entries={prepDraft.source === "equipment" ? mysticSkillEntries : undefined}
                  onSelect={(skill) => selectPrepSkill(prepDraft.source, skill)}
                />
              )}
          </div>
        </div>
      ) : prepDraft.step === "skillSelection" ? (
        <div className="battle-choice-row">
          <div className="battle-option-group">
            {prepDraft.options.map((option) => (
              <button
                type="button"
                key={option.index}
                className="battle-option-btn"
                onClick={() => finishSkillSelection(prepDraft, option)}
              >
                {option.label}
              </button>
            ))}
          </div>
        </div>
      ) : prepDraft.step === "target" ? (
        <div className="battle-choice-row">
          {prepDraft.source === "enemyTarget" ? (
            <EnemyTargetButtons
              ariaLabel="选择敌方目标"
              onChange={(target) => {
                if (target) finishPrepAction(prepDraft, target);
              }}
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
              {draftPartyMembers.slice(0, 3).map((member, index) => {
                const servant = member.servant;
                return (
                  <ServantFaceButton
                    key={index}
                    servant={servant}
                    index={index}
                    faceSrc={servant ? faces[servant.variantKey] : null}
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
        </div>
      ) : (
        <div className="battle-choice-row order-change">
          {Array.from(
            { length: 6 },
            (_, index) => draftPartyMembers[index] ?? { servant: null, isSupport: false }
          ).map((member, index) => {
            const servant = member.servant;
            const slot = `servant_${index + 1}` as PartySlot;
            const needsFront = prepDraft.front == null;
            const selectable = Boolean(servant) && (needsFront ? index < 3 : index >= 3);
            return (
              <ServantFaceButton
                key={index}
                servant={servant}
                index={index}
                faceSrc={servant ? faces[servant.variantKey] : null}
                isSupport={member.isSupport}
                disabled={!selectable}
                selected={prepDraft.front === slot}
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
        </div>
      )}
    </div>
  );

  const attackModeOptions = <div className="command-mode-options" role="group" aria-label="攻击模式">
    {([['normal', '普通模式'], ['critical', '暴击模式'], ['advanced', '高级模式']] as const).map(([mode, label]) => <button type="button" key={mode} aria-pressed={attackMode === mode} onClick={() => updateAttackMode(mode)}><i className="command-diamond" />{label}</button>)}
  </div>;
  const strategyEditor = attackMode === "critical" ? <CriticalStrategyEditor
    strategy={scene.criticalStrategy}
    partyMembers={currentPartyMembers}
    faces={faces}
    onChange={criticalStrategy => onChange(emptyLegacyFields({ ...scene, criticalStrategy }))}
  /> : attackMode === "advanced" ? <GrandCardStrategyPanel
    strategy={scene.advancedCardStrategy}
    partyMembers={currentPartyMembers}
    faces={faces}
    allowGrandServant={false}
    embedded
    onChange={advancedCardStrategy => onChange(emptyLegacyFields({ ...scene, advancedCardStrategy: { ...advancedCardStrategy, customRules: advancedCardStrategy.customRules ?? [] } }))}
  /> : null;
  const specialSummary = [
    scene.enemyTarget ? `敌人 ${scene.enemyTarget.replace("enemy_", "")}` : null,
    attackMode === "critical" ? "暴击策略" : attackMode === "advanced" ? "高级出卡策略" : null,
    attackMode !== "advanced" && scene.advancedCardStrategy?.customRules.length ? `保留 ${scene.advancedCardStrategy.customRules.length} 条高级规则` : null,
  ].filter(Boolean).join(" · ");

  return (
    <div className={`battle-scene-editor${quickMode ? " is-quick-actions" : ""}`}>
      {(quickMode || step == null || step === "prep") && <section className="battle-phase quick-preparation-phase">
        {quickMode && <SectionHeading english="SKILLS">技能顺序</SectionHeading>}
        <SimplePreparationPanel
          inlineTargets={quickMode}
          usedSkills={usedSkills}
          actionCount={preparationActions.length}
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
          <div className="battle-action-list">
            {preparationActions.map((action, index) => (
              <Fragment key={action.id}>
                <div className="battle-action-row committed">
                  <ActionDeleteButton
                    disabled={prepDraft != null}
                    onClick={() =>
                      updatePreparationActions(
                        preparationActions.filter((_, i) => i !== index)
                      )
                    }
                  />
                  <ActionRowControls
                    index={index}
                    count={preparationActions.length}
                    disabled={prepDraft != null}
                    onEdit={() => { setEditingPrepIndex(index); setPrepDraft(preparationEditDraft(action)); }}
                    onMove={direction => { const next = [...preparationActions];[next[index], next[index + direction]] = [next[index + direction], next[index]]; updatePreparationActions(next); }}
                  />
                  <PreparationActionSummary
                    action={action}
                    partyMembers={preparationActionLineups[index] ?? initialPartyMembers}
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

      {!quickMode && (step == null || step === "enemy") && <EnemyTargetSelector
        value={scene.enemyTarget}
        onChange={updateEnemyTarget}
      />}

      {(quickMode ? attackMode === "normal" : step == null || step === "attack") && <section className={`battle-phase quick-attack-phase${turnAttackModesEnabled ? " battle-attack-phase" : ""}`}>
        {quickMode ? <SectionHeading english="ATTACK">宝具与出卡</SectionHeading> : turnAttackModesEnabled ? (
          <div className="battle-attack-heading">
            {attackModeOptions}
            <div className="battle-phase-label">攻击模式</div>
          </div>
        ) : (
          <div className="battle-phase-label">攻击阶段</div>
        )}
        {quickMode && <QuickNpPalette
          members={quickAttackMembers}
          faces={faces}
          disabled={hasDraft}
          orders={quickNpOrders}
          toggle
          onSelect={toggleQuickNp}
        />}
        {attackMode === "normal" && <CardComboPicker
          value={scene.cardCombo ?? null}
          disabled={hasDraft}
          onChange={cardCombo => onChange(emptyLegacyFields({ ...scene, cardCombo }))}
        />}
        {attackMode === "normal" ? (
          <div className="battle-action-list">
            {attackPriority.map((card, index) => {
              const rowDraft = attackDraft?.targetIndex === index ? attackDraft : null;
              const attackPartyMembers =
                attackActionLineups[index] ?? currentPartyMembers;
              const attackPartyServants = partyMembersToServants(attackPartyMembers);
              if (rowDraft) return renderAttackDraft(rowDraft, attackPartyMembers);
              return (
                <div className="battle-action-row committed command-attack-row" key={card.id}>
                  {index >= FIXED_ATTACK_CARD_COUNT ? (
                    <ActionDeleteButton
                      onClick={() =>
                        updateAttackPriority(attackPriority.filter((_, i) => i !== index))
                      }
                    />
                  ) : (
                    card.card ? (
                      <ActionClearButton onClick={() => clearAttackAction(index)} />
                    ) : (
                      <span className="battle-action-delete-placeholder" aria-hidden />
                    )
                  )}
                  {index < FIXED_ATTACK_CARD_COUNT && (
                    <span className="battle-attack-slot-label">{attackSlotLabel(index)}</span>
                  )}
                  <AttackActionFace
                    onSelect={() => setAttackDraft({ step: "source", targetIndex: index })}
                    card={card}
                    partyMembers={attackPartyMembers}
                    faces={faces}
                  />
                  <button
                    type="button"
                    className="battle-attack-edit"
                    aria-label={attackSummary(card, attackPartyServants)}
                    onClick={() => setAttackDraft({ step: "source", targetIndex: index })}
                  >
                    <Text size="2" weight="medium">
                      {CARD_LABELS[card.card?.match(/^servant_[1-3]_(np|buster|arts|quick|all)$/)?.[1] ?? ""] ?? "设置攻击"}
                    </Text>
                  </button>
                  {quickMode && <span className="quick-attack-move">
                    <IconButton
                      type="button"
                      size="1"
                      variant="ghost"
                      color="gray"
                      aria-label={`前移出卡 ${index + 1}`}
                      disabled={hasDraft || index === 0}
                      onClick={() => { const next = [...attackPriority];[next[index - 1], next[index]] = [next[index], next[index - 1]]; updateAttackPriority(next); }}
                    ><ChevronUpIcon /></IconButton>
                    <IconButton
                      type="button"
                      size="1"
                      variant="ghost"
                      color="gray"
                      aria-label={`后移出卡 ${index + 1}`}
                      disabled={hasDraft || index === attackPriority.length - 1}
                      onClick={() => { const next = [...attackPriority];[next[index + 1], next[index]] = [next[index], next[index + 1]]; updateAttackPriority(next); }}
                    ><ChevronDownIcon /></IconButton>
                  </span>}
                </div>
              );
            })}
            {attackDraft?.targetIndex === null ? renderAttackDraft(attackDraft, currentAttackPartyMembers) : (
              <div className="battle-add-row">
                <AddRowTrigger
                  iconSize={16}
                  transparentIconBackground
                  onClick={() => setAttackDraft({ step: "source", targetIndex: null })}
                >添加一项新的行动</AddRowTrigger>
              </div>
            )}
          </div>
        ) : strategyEditor}
      </section>}
      {quickMode && <section className="quick-special-settings">
        <button type="button" className="quick-special-trigger" aria-expanded={specialOpen} onClick={() => setSpecialOpen(value => !value)}>
          <ChevronDownIcon /><strong>特殊设置</strong><span>{specialSummary || "敌方目标 · 出卡策略"}</span>
        </button>
        {specialOpen && <div className="quick-special-content">
          <EnemyTargetSelector value={scene.enemyTarget} onChange={updateEnemyTarget} />
          {(turnAttackModesEnabled || attackMode !== "normal") && attackModeOptions}
          {strategyEditor}
        </div>}
      </section>}
    </div>
  );
}
