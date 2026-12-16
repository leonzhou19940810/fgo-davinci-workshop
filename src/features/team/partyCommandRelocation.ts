import type {
  AdvancedAttackAction,
  AdvancedBattleScene,
  AdvancedCommandCardCondition,
  AdvancedNpSlotCondition,
  AttackCard,
  BattleScene,
  BattleTurn,
  PreparationAction
} from "../../types/command";
import type { PartyMember } from "./partyMembers";
import { memberRefAt, resolveMemberRefIndex, slotStringForMemberRef } from "./partyMembers";

function relocateMemberRef(
  previousMembers: PartyMember[],
  nextMembers: PartyMember[],
  fallbackValue: string | null | undefined,
  memberId: string | null | undefined,
  servantId: number | null | undefined,
  isSupport: boolean | null | undefined
): {
  value: string | null;
  memberId: string | null;
  servantId: number | null;
  isSupport: boolean;
} {
  const fallbackRef = memberRefAt(previousMembers, fallbackValue);
  const resolvedMemberId = memberId ?? fallbackRef.memberId;
  const resolvedServantId = servantId ?? fallbackRef.servantId;
  const resolvedIsSupport = isSupport ?? fallbackRef.isSupport;
  const index = resolveMemberRefIndex(
    nextMembers,
    fallbackValue,
    resolvedMemberId,
    resolvedServantId,
    resolvedIsSupport
  );
  const nextMember = index == null ? null : nextMembers[index] ?? null;

  return {
    value: index == null ? fallbackValue ?? null : `servant_${index + 1}`,
    // A stable slot/member can keep its memberId while its servant changes.
    // Refresh all identity fields from the next lineup so logs and later
    // runtime resolution do not retain the replaced servant's id.
    memberId: nextMember?.memberId ?? resolvedMemberId,
    servantId: nextMember?.servant?.id ?? resolvedServantId,
    isSupport: nextMember?.isSupport ?? resolvedIsSupport,
  };
}

export function relocatePreparationActionMembers(
  action: PreparationAction,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): PreparationAction {
  if (action.type === "servant") {
    const sourceRef = relocateMemberRef(
      previousMembers,
      nextMembers,
      action.servant,
      action.servantMemberId,
      action.servantId,
      action.servantIsSupport
    );
    const targetRef = relocateMemberRef(
      previousMembers,
      nextMembers,
      action.target,
      action.targetMemberId,
      action.targetServantId,
      action.targetIsSupport
    );
    return {
      ...action,
      servant: sourceRef.value,
      servantMemberId: sourceRef.memberId,
      servantId: sourceRef.servantId,
      servantIsSupport: sourceRef.isSupport,
      target: targetRef.value,
      targetMemberId: targetRef.memberId,
      targetServantId: targetRef.servantId,
      targetIsSupport: targetRef.isSupport,
    };
  }

  if (action.type === "equipment") {
    const targetRef = relocateMemberRef(
      previousMembers,
      nextMembers,
      action.target,
      action.targetMemberId,
      action.targetServantId,
      action.targetIsSupport
    );
    const orderChange = action.orderChange
      ? (() => {
        const frontRef = relocateMemberRef(
          previousMembers,
          nextMembers,
          action.orderChange?.front,
          action.orderChange?.frontMemberId,
          action.orderChange?.frontServantId,
          action.orderChange?.frontIsSupport
        );
        const backRef = relocateMemberRef(
          previousMembers,
          nextMembers,
          action.orderChange?.back,
          action.orderChange?.backMemberId,
          action.orderChange?.backServantId,
          action.orderChange?.backIsSupport
        );
        return {
          ...action.orderChange,
          front: frontRef.value,
          frontMemberId: frontRef.memberId,
          frontServantId: frontRef.servantId,
          frontIsSupport: frontRef.isSupport,
          back: backRef.value,
          backMemberId: backRef.memberId,
          backServantId: backRef.servantId,
          backIsSupport: backRef.isSupport,
        };
      })()
      : action.orderChange;
    return {
      ...action,
      target: targetRef.value,
      targetMemberId: targetRef.memberId,
      targetServantId: targetRef.servantId,
      targetIsSupport: targetRef.isSupport,
      orderChange,
    };
  }

  if (action.type === "enemyTarget") return action;

  const targetRef = relocateMemberRef(
    previousMembers,
    nextMembers,
    action.target,
    action.targetMemberId,
    action.targetServantId,
    action.targetIsSupport
  );
  return {
    ...action,
    target: targetRef.value,
    targetMemberId: targetRef.memberId,
    targetServantId: targetRef.servantId,
    targetIsSupport: targetRef.isSupport,
  };
}

export function relocateAdvancedBattleSceneMembers(
  scene: AdvancedBattleScene,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): AdvancedBattleScene {
  const mainOutput = scene.mainOutput
    ? (() => {
      const ref = slotStringForMemberRef(
        previousMembers,
        nextMembers,
        scene.mainOutput?.servant,
        scene.mainOutput?.memberId,
        scene.mainOutput?.servantId,
        scene.mainOutput?.isSupport,
        3
      );
      return {
        ...scene.mainOutput,
        servant: ref.value as AdvancedBattleScene["mainOutput"] extends infer T
          ? T extends { servant: infer S }
          ? S
          : never
          : never,
        memberId: ref.memberId,
        servantId: ref.servantId,
        isSupport: ref.isSupport,
      };
    })()
    : scene.mainOutput;
  return {
    ...scene,
    mainOutput,
    commandConditions: scene.commandConditions?.map((condition) =>
      relocateAdvancedCommandCardCondition(condition, previousMembers, nextMembers)
    ),
    controlActions: scene.controlActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers)
    ),
    turns: scene.turns?.map((turn) => ({
      ...turn,
      actions: turn.actions.map((action) =>
        relocatePreparationActionMembers(action, previousMembers, nextMembers)
      ),
    })),
    startupActions: scene.startupActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers)
    ),
    rules: scene.rules.map((rule) => ({
      ...rule,
      npConditionGroups: rule.npConditionGroups.map((group) => ({
        ...group,
        slots: group.slots.map((slot) =>
          relocateAdvancedNpSlotCondition(slot, previousMembers, nextMembers)
        ),
      })),
      commandConditionGroups: rule.commandConditionGroups.map((group) => ({
        ...group,
        cards: group.cards.map((condition) =>
          relocateAdvancedCommandCardCondition(condition, previousMembers, nextMembers)
        ),
      })),
      actions: rule.actions.map((action) =>
        action.type === "attack"
          ? relocateAdvancedAttackActionMembers(action, previousMembers, nextMembers)
          : relocatePreparationActionMembers(action, previousMembers, nextMembers)
      ),
    })),
  };
}

function relocateAdvancedAttackActionMembers(
  action: AdvancedAttackAction,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): AdvancedAttackAction {
  return relocateAttackCardMembers(action, previousMembers, nextMembers) as AdvancedAttackAction;
}

function relocateAdvancedNpSlotCondition(
  condition: AdvancedNpSlotCondition,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): AdvancedNpSlotCondition {
  const ref = slotStringForMemberRef(
    previousMembers,
    nextMembers,
    condition.servant,
    condition.memberId,
    condition.servantId,
    condition.isSupport,
    3
  );
  return {
    ...condition,
    servant: (ref.value ?? condition.servant) as AdvancedNpSlotCondition["servant"],
    memberId: ref.memberId,
    servantId: ref.servantId,
    isSupport: ref.isSupport,
  };
}

function relocateAdvancedCommandCardCondition(
  condition: AdvancedCommandCardCondition,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): AdvancedCommandCardCondition {
  if (condition.servant === "any") return condition;
  const ref = slotStringForMemberRef(
    previousMembers,
    nextMembers,
    condition.servant,
    condition.memberId,
    condition.servantId,
    condition.isSupport,
    3
  );
  return {
    ...condition,
    servant: (ref.value ?? condition.servant) as AdvancedCommandCardCondition["servant"],
    memberId: ref.memberId,
    servantId: ref.servantId,
    isSupport: ref.isSupport,
  };
}

function relocateAttackCardMembers(
  card: AttackCard,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): AttackCard {
  const match = card.card?.match(/^(servant_[1-6])_(.+)$/);
  if (!match) return card;
  const ref = slotStringForMemberRef(
    previousMembers,
    nextMembers,
    match[1],
    card.memberId,
    card.servantId,
    card.isSupport,
    3
  );
  return {
    ...card,
    card: ref.value ? `${ref.value}_${match[2]}` : card.card,
    memberId: ref.memberId,
    servantId: ref.servantId,
    isSupport: ref.isSupport,
  };
}

function relocateTurnMemberRef<T extends {
  memberId?: string | null;
  slotIndex?: number | null;
  servantId?: number | null;
  isSupport?: boolean;
}>(
  ref: T,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): T {
  const previous = ref.slotIndex == null ? null : previousMembers[ref.slotIndex] ?? null;
  const memberId = ref.memberId ?? previous?.memberId ?? null;
  const servantId = ref.servantId ?? previous?.servant?.id ?? null;
  const isSupport = ref.isSupport ?? previous?.isSupport ?? false;
  const nextIndex = resolveMemberRefIndex(
    nextMembers,
    ref.slotIndex == null ? null : `servant_${ref.slotIndex + 1}`,
    memberId,
    servantId,
    isSupport
  );
  const next = nextIndex == null ? null : nextMembers[nextIndex] ?? null;
  return {
    ...ref,
    memberId: next?.memberId ?? memberId,
    slotIndex: nextIndex ?? ref.slotIndex,
    servantId: next?.servant?.id ?? servantId,
    isSupport: next?.isSupport ?? isSupport,
  };
}

function relocateCriticalMemberPriority(
  priority: NonNullable<BattleTurn["criticalStrategy"]>["memberPriority"],
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): NonNullable<BattleTurn["criticalStrategy"]>["memberPriority"] {
  if (priority.length === 0) return [];
  const relocated = priority.flatMap((item) => {
    const previous = previousMembers[item.slotIndex] ?? null;
    const memberId = item.memberId ?? previous?.memberId ?? null;
    const servantId = item.servantId ?? previous?.servant?.id ?? null;
    const isSupport = item.isSupport ?? previous?.isSupport ?? false;
    const nextIndex = memberId
      ? nextMembers.findIndex((member) => member.memberId === memberId)
      : nextMembers.findIndex(
        (member) => member.servant?.id === servantId && member.isSupport === isSupport
      );
    if (nextIndex < 0 || !nextMembers[nextIndex]?.servant) return [];
    const next = nextMembers[nextIndex];
    return [{
      memberId: next.memberId ?? memberId,
      slotIndex: nextIndex,
      servantId: next.servant?.id ?? servantId,
      isSupport: next.isSupport,
    }];
  });
  for (const [slotIndex, member] of nextMembers.slice(0, 3).entries()) {
    if (!member.servant) continue;
    const alreadyIncluded = relocated.some((item) =>
      member.memberId
        ? item.memberId === member.memberId
        : item.servantId === member.servant?.id && item.isSupport === member.isSupport
    );
    if (!alreadyIncluded) {
      relocated.push({
        memberId: member.memberId ?? null,
        slotIndex,
        servantId: member.servant.id,
        isSupport: member.isSupport,
      });
    }
  }
  return relocated;
}

function relocateBattleTurnMembers(
  turn: BattleTurn,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): BattleTurn {
  return {
    ...turn,
    preparationActions: turn.preparationActions.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers)
    ),
    servantActions: turn.servantActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers) as typeof action
    ),
    equipmentActions: turn.equipmentActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers) as typeof action
    ),
    commandSpellActions: turn.commandSpellActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers) as typeof action
    ),
    attackPriority: turn.attackPriority.map((card) =>
      relocateAttackCardMembers(card, previousMembers, nextMembers)
    ),
    criticalStrategy: turn.criticalStrategy
      ? {
        ...turn.criticalStrategy,
        memberPriority: relocateCriticalMemberPriority(
          turn.criticalStrategy.memberPriority,
          previousMembers,
          nextMembers
        ),
      }
      : turn.criticalStrategy,
    advancedCardStrategy: turn.advancedCardStrategy
      ? {
        ...turn.advancedCardStrategy,
        customRules: turn.advancedCardStrategy.customRules.map((rule) => ({
          ...rule,
          slots: rule.slots.map((slot) =>
            slot.grandServant
              ? slot
              : relocateTurnMemberRef(slot, previousMembers, nextMembers)
          ),
        })),
      }
      : turn.advancedCardStrategy,
  };
}

export function relocateBattleSceneMembers(
  scene: BattleScene,
  previousMembers: PartyMember[],
  nextMembers: PartyMember[]
): BattleScene {
  return {
    ...scene,
    turns: scene.turns.map((turn) =>
      relocateBattleTurnMembers(turn, previousMembers, nextMembers)
    ),
    preparationActions: scene.preparationActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers)
    ),
    servantActions: scene.servantActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers) as typeof action
    ),
    equipmentActions: scene.equipmentActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers) as typeof action
    ),
    commandSpellActions: scene.commandSpellActions?.map((action) =>
      relocatePreparationActionMembers(action, previousMembers, nextMembers) as typeof action
    ),
    attackPriority: scene.attackPriority?.map((card) =>
      relocateAttackCardMembers(card, previousMembers, nextMembers)
    ),
  };
}
