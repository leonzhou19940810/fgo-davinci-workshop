import { Text } from "@radix-ui/themes";
import { BattleActorIcon } from "../../components/common/BattleActorIcon";
import { EnemyTargetActionSummary } from "../../components/common/EnemyTargetActionSummary";
import { MysticCodeIcon } from "../../components/common/MysticCodeIcon";
import { battleActorLabel, servantLabel } from "../../components/common/battleActorLabels";
import { convertFileSrc } from "../../tauri";
import type { MysticCodeGender } from "../../types/appUiSettings";
import type {
  PreparationAction
} from "../../types/command";
import { mysticCodeSkill, type MysticCode } from "../../types/mysticCode";
import type {
  GrandClassDefinition,
  GrandServantConfig
} from "../../types/project";
import type { Servant } from "../../types/servant";
import { MashSkillTwoSummary } from "../battle/MashSkillTwoChoice";
import { skillSlotIndex } from "../battle/battleSceneModel";
import { type CommandSpellSkillIcons } from "../battle/useCommandSpellSkillIcons";
import {
  partyMembersToServants,
  resolveMemberRefIndex,
  resolvePreparationAction,
  type PartyMember
} from "../team/partyServants";
import { type SkillIcons } from "../team/useServantSkillIcons";
import {
  SKILL_LABELS,
  prepSummary
} from "./advancedCommandModel";

export function GrandRoleSummary({ configs, members, definition }: {
  configs: GrandServantConfig[];
  members: PartyMember[];
  definition?: GrandClassDefinition;
}) {
  return <div className="quick-grand-role-summary" role="group" aria-label="冠位输出角色">
    {configs.length === 0 ? <Text size="1" color="gray">冠位输出待配置，可在高级设置中指定</Text> : configs.map(config => {
      const member = config.memberId != null ? members.find(member => member.memberId === config.memberId) : members[config.slotIndex];
      const role = config.role ?? config.lancerRole;
      const fallbackLabels: Record<string, string> = { main: "主", deputy: "副", single: "单体", aoe: "全体" };
      const label = definition?.roles.find(item => item.role === role)?.label ?? fallbackLabels[role ?? ""] ?? "";
      return <span className="quick-grand-role-summary-item" key={`${role}:${config.memberId ?? config.slotIndex}`}>
        <b>{label}冠位</b><span>{member?.servant?.name_cn ?? "未绑定从者"}</span>
        <small>{config.isSupport ? "助战" : "自有"}{config.formationLinked ? " · 随编队" : ""}</small>
      </span>;
    })}
  </div>;
}

function AdvancedInlineFace({
  servant,
  index,
  src,
  isSupport = false,
}: {
  servant: Servant | null;
  index: number;
  src: string | null | undefined;
  isSupport?: boolean;
}) {
  return (
    <BattleActorIcon
      kind="servant"
      src={src}
      label={servantLabel(index, servant)}
      isSupport={isSupport}
      size="inline"
    />
  );
}

export function AdvancedPreparationActionSummary({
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
      label={prepSummary(action, partyMembersToServants(partyMembers))}
    />;
  }
  const partyLineup = partyMembersToServants(partyMembers);
  const resolvedAction = resolvePreparationAction(action, partyMembers);
  // TODO: duplicate
  const targetIndex =
    action.type === "servant"
      ? resolveMemberRefIndex(
        partyMembers,
        action.target,
        action.targetMemberId,
        action.targetServantId,
        action.targetIsSupport
      )
      : action.type === "equipment"
        ? resolveMemberRefIndex(
          partyMembers,
          action.target,
          action.targetMemberId,
          action.targetServantId,
          action.targetIsSupport
        )
        : resolveMemberRefIndex(
          partyMembers,
          action.target,
          action.targetMemberId,
          action.targetServantId,
          action.targetIsSupport
        );
  const orderChangeSlots =
    action.type === "equipment" && action.orderChange
      ? {
        front: resolveMemberRefIndex(
          partyMembers,
          action.orderChange.front,
          action.orderChange.frontMemberId,
          action.orderChange.frontServantId,
          action.orderChange.frontIsSupport
        ),
        back: resolveMemberRefIndex(
          partyMembers,
          action.orderChange.back,
          action.orderChange.backMemberId,
          action.orderChange.backServantId,
          action.orderChange.backIsSupport
        ),
      }
      : null;

  let sourceFace;
  let sourceText: string;
  let skillIconSrc: string | null = null;
  let skillLabel = "技能";
  let skillSlot = 0;
  let skillServant: Servant | null = null;

  if (resolvedAction.type === "servant") {
    const source =
      resolveMemberRefIndex(
        partyMembers,
        action.type === "servant" ? action.servant : null,
        action.type === "servant" ? action.servantMemberId : null,
        action.type === "servant" ? action.servantId : null,
        action.type === "servant" ? action.servantIsSupport : false
      ) ?? 0;
    const member = partyMembers[source] ?? { servant: null, isSupport: false };
    const servant = member.servant;
    skillServant = servant;
    sourceFace = (
      <AdvancedInlineFace
        servant={servant}
        index={source}
        src={servant ? faces[servant.variantKey] : null}
        isSupport={member.isSupport}
      />
    );
    sourceText = servantLabel(source, servant);
    const idx = skillSlotIndex(resolvedAction.skill);
    const skillEntry = servant && idx >= 0 ? (skillIcons[servant.variantKey]?.[idx] ?? null) : null;
    skillIconSrc = skillEntry?.src ?? null;
    skillLabel = skillEntry?.name || (SKILL_LABELS[resolvedAction.skill ?? ""] ?? "技能");
    skillSlot = idx >= 0 ? idx : 0;

  } else {
    const kind = action.type === "equipment" ? "equipment" : "commandSpell";
    sourceFace = action.type === "equipment" ? (
      <MysticCodeIcon code={mysticCode} gender={mysticCodeGender} label="御主礼装" size="2" inline />
    ) : (
      <BattleActorIcon kind={kind} gender={mysticCodeGender} label={battleActorLabel({ kind })} size="inline" />
    );
    sourceText = action.type === "equipment" ? (mysticCode?.name ?? "御主礼装") : "令咒";
    if (resolvedAction.type === "equipment") {
      const entry = mysticCodeSkill(mysticCode, resolvedAction.skill ?? "");
      skillIconSrc = entry?.iconPath ? convertFileSrc(entry.iconPath) : null;
      skillLabel = entry?.name ?? SKILL_LABELS[resolvedAction.skill ?? ""] ?? "技能";
      skillSlot = Math.max(0, skillSlotIndex(resolvedAction.skill));
    } else if (action.type === "commandSpell") {
      const entry = action.spell ? commandSpellIcons[action.spell] : null;
      skillIconSrc = entry?.src ?? null;
      skillLabel = entry?.name ?? "行动";
    }
  }

  return (
    <span className="battle-action-summary" aria-label={prepSummary(resolvedAction, partyLineup)}>
      <span className="command-row-source">{sourceFace}<Text size="2" weight="medium" className="battle-action-name">
        {sourceText}
      </Text></span>
      <span className="command-row-skill">
        <MashSkillTwoSummary action={action} servant={skillServant} src={skillIconSrc} name={skillLabel} fallback={String(skillSlot + 1)} />
        {resolvedAction.type === "servant" && resolvedAction.skillSelection ? <small>并选择 {resolvedAction.skillSelection.label ?? `选项 ${resolvedAction.skillSelection.index + 1}`}</small> : null}
      </span>
      <span className="command-row-outcome">
        {orderChangeSlots?.front != null && orderChangeSlots.back != null ? (
          <>
            <AdvancedInlineFace
              servant={partyLineup[orderChangeSlots.front] ?? null}
              index={orderChangeSlots.front}
              src={
                partyLineup[orderChangeSlots.front]
                  ? faces[partyLineup[orderChangeSlots.front]!.variantKey]
                  : null
              }
              isSupport={partyMembers[orderChangeSlots.front]?.isSupport ?? false}
            />
            <span className="battle-action-to">↔</span>
            <AdvancedInlineFace
              servant={partyLineup[orderChangeSlots.back] ?? null}
              index={orderChangeSlots.back}
              src={
                partyLineup[orderChangeSlots.back]
                  ? faces[partyLineup[orderChangeSlots.back]!.variantKey]
                  : null
              }
              isSupport={partyMembers[orderChangeSlots.back]?.isSupport ?? false}
            />
          </>
        ) : (
          targetIndex != null && (
            <>
              <AdvancedInlineFace
                servant={partyLineup[targetIndex] ?? null}
                index={targetIndex}
                src={partyLineup[targetIndex] ? faces[partyLineup[targetIndex]!.variantKey] : null}
                isSupport={partyMembers[targetIndex]?.isSupport ?? false}
              />
              <Text size="2" weight="medium" className="battle-action-name">
                {servantLabel(targetIndex, partyLineup[targetIndex] ?? null)}
              </Text>
            </>
          )
        )}
      </span>
    </span>
  );
}
