import { Cross2Icon } from "@radix-ui/react-icons";
import { Text } from "@radix-ui/themes";
import type React from "react";
import { BattleActorIcon } from "../../components/common/BattleActorIcon";
import { EnemyTargetActionSummary } from "../../components/common/EnemyTargetActionSummary";
import { MysticCodeIcon } from "../../components/common/MysticCodeIcon";
import { ServantChoice } from "../../components/common/ServantChoice";
import { battleActorLabel, servantLabel } from "../../components/common/battleActorLabels";
import { convertFileSrc } from "../../tauri";
import type { MysticCodeGender } from "../../types/appUiSettings";
import type {
  AttackCard,
  PreparationAction
} from "../../types/command";
import { mysticCodeSkill, type MysticCode } from "../../types/mysticCode";
import type { Servant } from "../../types/servant";
import {
  partyMembersToServants,
  resolveMemberRefIndex,
  type PartyMember
} from "../team/partyServants";
import { type SkillIcons } from "../team/useServantSkillIcons";
import { MashSkillTwoSummary } from "./MashSkillTwoChoice";
import {
  COMMAND_SPELL_LABELS,
  SKILL_LABELS,
  skillSlotIndex
} from "./battleSceneModel";
import { type CommandSpellSkillIcons } from "./useCommandSpellSkillIcons";

export function ServantFaceButton({
  servant,
  index,
  faceSrc,
  onClick,
  disabled = false,
  selected = false,
  isSupport = false,
}: {
  servant: Servant | null;
  index: number;
  faceSrc: string | null | undefined;
  onClick: () => void;
  disabled?: boolean;
  selected?: boolean;
  isSupport?: boolean;
}) {
  return <ServantChoice
    servant={servant}
    index={index}
    src={faceSrc}
    isSupport={isSupport}
    disabled={disabled}
    selected={selected}
    onClick={onClick}
    className="battle-face-btn"
  />;
}

function ServantInlineFace({
  servant,
  index,
  faceSrc,
  isSupport = false,
}: {
  servant: Servant | null;
  index: number;
  faceSrc: string | null | undefined;
  isSupport?: boolean;
}) {
  return (
    <BattleActorIcon
      kind="servant"
      src={faceSrc}
      label={servantLabel(index, servant)}
      isSupport={isSupport}
      size="inline"
    />
  );
}

export function PreparationActionSummary({
  action,
  partyMembers,
  faces,
  skillIcons,
  commandSpellIcons,
  mysticCode,
  homeMasterCode,
  mysticCodeGender,
}: {
  action: PreparationAction;
  partyMembers: PartyMember[];
  faces: Record<string, string | null>;
  skillIcons: Record<string, SkillIcons>;
  commandSpellIcons: CommandSpellSkillIcons;
  mysticCode?: MysticCode | null;
  homeMasterCode?: MysticCode | null;
  mysticCodeGender?: MysticCodeGender;
}) {
  if (action.type === "enemyTarget") {
    return <EnemyTargetActionSummary
      target={action.target}
      code={mysticCode ?? homeMasterCode}
      gender={mysticCodeGender}
      label={actionSummary(action, partyMembers)}
    />;
  }
  const partyServants = partyMembersToServants(partyMembers);
  const targetIndex = frontMemberIndex(
    partyMembers,
    action.target,
    action.type === "servant" ||
      action.type === "equipment" ||
      action.type === "commandSpell"
      ? action.targetMemberId
      : null,
    action.type === "servant" ||
      action.type === "equipment" ||
      action.type === "commandSpell"
      ? action.targetServantId
      : null,
    action.type === "servant" ||
      action.type === "equipment" ||
      action.type === "commandSpell"
      ? action.targetIsSupport
      : false
  );
  const orderChangeSlots =
    action.type === "equipment" && action.orderChange
      ? {
        front: memberIndex(
          partyMembers,
          action.orderChange.front,
          action.orderChange.frontMemberId,
          action.orderChange.frontServantId,
          action.orderChange.frontIsSupport
        ),
        back: memberIndex(
          partyMembers,
          action.orderChange.back,
          action.orderChange.backMemberId,
          action.orderChange.backServantId,
          action.orderChange.backIsSupport
        ),
      }
      : null;
  let sourceFace: React.ReactNode;
  let sourceText: string;
  let skillIconSrc: string | null;
  let skillLabel: string;
  let skillSlot = 0;
  let skillServant: Servant | null = null;

  if (action.type === "servant") {
    const src = frontMemberIndex(
      partyMembers,
      action.servant,
      action.servantMemberId,
      action.servantId,
      action.servantIsSupport
    );
    const member =
      src == null
        ? { servant: null, isSupport: false }
        : partyMembers[src] ?? { servant: null, isSupport: false };
    const servant = member.servant;
    skillServant = servant;
    sourceFace = (
      <ServantInlineFace
        servant={servant}
        index={src ?? 0}
        faceSrc={servant ? faces[servant.variantKey] : null}
        isSupport={member.isSupport}
      />
    );
    sourceText = src == null ? "从者" : servantLabel(src, servant);
    const idx = skillSlotIndex(action.skill);
    const skillEntry = servant && idx >= 0 ? (skillIcons[servant.variantKey]?.[idx] ?? null) : null;
    skillIconSrc = skillEntry?.src ?? null;
    skillLabel = skillEntry?.name || (SKILL_LABELS[action.skill ?? ""] ?? "技能");
    skillSlot = idx >= 0 ? idx : 0;

  } else {
    const kind = action.type === "equipment" ? "equipment" : "commandSpell";
    sourceFace = action.type === "equipment" ? (
      <MysticCodeIcon code={mysticCode} gender={mysticCodeGender} label="御主礼装" size="2" inline />
    ) : (
      <BattleActorIcon kind={kind} gender={mysticCodeGender} label={battleActorLabel({ kind })} size="inline" />
    );
    sourceText = action.type === "equipment" ? (mysticCode?.name ?? "御主礼装") : "令咒";
    if (action.type === "equipment") {
      const entry = mysticCodeSkill(mysticCode, action.skill ?? "");
      skillIconSrc = entry?.iconPath ? convertFileSrc(entry.iconPath) : null;
      skillLabel = entry?.name ?? SKILL_LABELS[action.skill ?? ""] ?? "技能";
      skillSlot = Math.max(0, skillSlotIndex(action.skill));
    } else {
      const entry = action.spell ? commandSpellIcons[action.spell] : null;
      skillIconSrc = entry?.src ?? null;
      skillLabel = entry?.name ?? "行动";
    }
  }

  return (
    <span
      className="battle-action-summary"
      aria-label={actionSummary(action, partyMembers)}
    >
      <span className="command-row-source">{sourceFace}<Text size="2" weight="medium" className="battle-action-name">
        {sourceText}
      </Text></span>
      <span className="command-row-skill">
        <MashSkillTwoSummary action={action} servant={skillServant} src={skillIconSrc} name={skillLabel} fallback={String(skillSlot + 1)} />
        {action.type === "servant" && action.skillSelection ? <small>并选择 {action.skillSelection.label ?? `选项 ${action.skillSelection.index + 1}`}</small> : null}
      </span>
      <span className="command-row-outcome">
        {orderChangeSlots?.front != null && orderChangeSlots.back != null ? (
          <>
            <ServantInlineFace
              servant={partyServants[orderChangeSlots.front] ?? null}
              index={orderChangeSlots.front}
              faceSrc={
                partyServants[orderChangeSlots.front]
                  ? faces[partyServants[orderChangeSlots.front]!.variantKey]
                  : null
              }
              isSupport={partyMembers[orderChangeSlots.front]?.isSupport ?? false}
            />
            <span className="battle-action-to">↔</span>
            <ServantInlineFace
              servant={partyServants[orderChangeSlots.back] ?? null}
              index={orderChangeSlots.back}
              faceSrc={
                partyServants[orderChangeSlots.back]
                  ? faces[partyServants[orderChangeSlots.back]!.variantKey]
                  : null
              }
              isSupport={partyMembers[orderChangeSlots.back]?.isSupport ?? false}
            />
          </>
        ) : (
          targetIndex != null && (
            <>
              <ServantInlineFace
                servant={partyServants[targetIndex] ?? null}
                index={targetIndex}
                faceSrc={
                  partyServants[targetIndex]
                    ? faces[partyServants[targetIndex]!.variantKey]
                    : null
                }
                isSupport={partyMembers[targetIndex]?.isSupport ?? false}
              />
              <Text size="2" weight="medium" className="battle-action-name">
                {servantLabel(targetIndex, partyServants[targetIndex] ?? null)}
              </Text>
            </>
          )
        )}
      </span>
    </span>
  );
}

function memberIndex(
  members: PartyMember[],
  fallbackValue: string | null | undefined,
  memberId: string | null | undefined,
  servantId: number | null | undefined,
  isSupport: boolean | null | undefined
): number | null {
  return resolveMemberRefIndex(members, fallbackValue, memberId, servantId, isSupport);
}

function frontMemberIndex(
  members: PartyMember[],
  fallbackValue: string | null | undefined,
  memberId: string | null | undefined,
  servantId: number | null | undefined,
  isSupport: boolean | null | undefined
): number | null {
  const index = memberIndex(members, fallbackValue, memberId, servantId, isSupport);
  return index != null && index >= 0 && index < 3 ? index : null;
}

export function AttackActionFace({
  card,
  partyMembers,
  faces,
  onSelect,
}: {
  card: AttackCard;
  partyMembers: PartyMember[];
  faces: Record<string, string | null>;
  onSelect: () => void;
}) {
  const match = card.card?.match(/^servant_([1-3])_/);
  if (!match) return <button type="button" className="command-attack-source command-attack-source-placeholder" onClick={onSelect}>请选择从者</button>;
  const index = Number(match[1]) - 1;
  const member = partyMembers[index] ?? { servant: null, isSupport: false };
  const servant = member.servant;
  return (
    <button type="button" className="command-attack-source" aria-label={`重新选择${servantLabel(index, servant)}`} title="重新选择从者" onClick={onSelect}>
      <ServantInlineFace
        servant={servant}
        index={index}
        faceSrc={servant ? faces[servant.variantKey] : null}
        isSupport={member.isSupport}
      />
      <Text className="battle-action-name">{servantLabel(index, servant)}</Text>
    </button>
  );
}

export function ActionDeleteButton({ onClick, disabled = false }: { onClick: () => void; disabled?: boolean }) {
  return (
    <button
      type="button"
      className="battle-action-delete"
      aria-label="删除行动"
      disabled={disabled}
      onClick={onClick}
    >
      <Cross2Icon width={13} height={13} />
    </button>
  );
}

export function ActionClearButton({ onClick }: { onClick: () => void }) {
  return (
    <button
      type="button"
      className="battle-action-clear"
      aria-label="清除指令卡"
      onClick={onClick}
    >
      <Cross2Icon width={13} height={13} />
    </button>
  );
}

function actionSummary(
  action: PreparationAction,
  partyMembers: PartyMember[]
): string {
  if (action.type === "enemyTarget") {
    return `选择敌方目标 ${action.target?.replace("enemy_", "") ?? "?"}`;
  }
  const partyServants = partyMembersToServants(partyMembers);
  if (action.type === "servant") {
    const src = frontMemberIndex(
      partyMembers,
      action.servant,
      action.servantMemberId,
      action.servantId,
      action.servantIsSupport
    );
    const target = frontMemberIndex(
      partyMembers,
      action.target,
      action.targetMemberId,
      action.targetServantId,
      action.targetIsSupport
    );
    const sourceLabel = src == null ? "从者" : servantLabel(src, partyServants[src] ?? null);
    const selection = action.skillSelection
      ? `并选择 ${action.skillSelection.label ?? `选项 ${action.skillSelection.index + 1}`}`
      : "";
    return target == null
      ? `${sourceLabel} 释放 ${SKILL_LABELS[action.skill ?? ""] ?? "技能"}${selection}`
      : `${sourceLabel} 释放 ${SKILL_LABELS[action.skill ?? ""] ?? "技能"}${selection} to ${servantLabel(target, partyServants[target] ?? null)}`;
  }

  if (action.type === "equipment") {
    if (action.orderChange) {
      const front = memberIndex(
        partyMembers,
        action.orderChange.front,
        action.orderChange.frontMemberId,
        action.orderChange.frontServantId,
        action.orderChange.frontIsSupport
      );
      const back = memberIndex(
        partyMembers,
        action.orderChange.back,
        action.orderChange.backMemberId,
        action.orderChange.backServantId,
        action.orderChange.backIsSupport
      );
      const summary =
        front == null || back == null
          ? null
          : `${servantLabel(front, partyServants[front] ?? null)} ↔ ${servantLabel(back, partyServants[back] ?? null)}`;
      return summary
        ? `御主礼装 释放 ${SKILL_LABELS[action.skill ?? ""] ?? "技能"} Order Change ${summary}`
        : `御主礼装 释放 ${SKILL_LABELS[action.skill ?? ""] ?? "技能"} Order Change`;
    }
    const target = frontMemberIndex(
      partyMembers,
      action.target,
      action.targetMemberId,
      action.targetServantId,
      action.targetIsSupport
    );
    return target == null
      ? `御主礼装 释放 ${SKILL_LABELS[action.skill ?? ""] ?? "技能"}`
      : `御主礼装 释放 ${SKILL_LABELS[action.skill ?? ""] ?? "技能"} to ${servantLabel(target, partyServants[target] ?? null)}`;
  }

  const target = frontMemberIndex(
    partyMembers,
    action.target,
    action.targetMemberId,
    action.targetServantId,
    action.targetIsSupport
  );
  return target == null
    ? `令咒 ${COMMAND_SPELL_LABELS[action.spell ?? ""] ?? "行动"}`
    : `令咒 ${COMMAND_SPELL_LABELS[action.spell ?? ""] ?? "行动"} to ${servantLabel(target, partyServants[target] ?? null)}`;
}
