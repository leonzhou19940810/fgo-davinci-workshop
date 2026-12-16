import changeOrderRulesJson from "../../../src-tauri/src/resources/change_order_servants.json";
import type {
  BattleScene,
  BattleTurn,
  PreparationAction
} from "../../types/command";
import type { Servant } from "../../types/servant";
import type { PartyMember } from "./partyMembers";
import { parseServantPosition, partyMembersToServants, resolvePreparationAction, toPartyMembers } from "./partyMembers";

type ChangeOrderRule = {
  servantId: number;
  trigger:
  | { type: "attackCard"; card: "np"; activationUseCount?: number }
  | { type: "servantSkill"; skill: string };
  effect:
  | { type: "removeSelf" }
  | { type: "removeFirstAlly" }
  | { type: "withdrawSelfToBack" };
  timing?: "immediate" | "endOfTurn";
};

const CHANGE_ORDER_RULES = changeOrderRulesJson as ChangeOrderRule[];

function compactBackline(members: PartyMember[]) {
  const backline = members
    .slice(3)
    .filter((member) => Boolean(member.servant));
  for (let i = 3; i < members.length; i += 1) {
    members[i] = backline[i - 3] ?? { memberId: null, servant: null, isSupport: false };
  }
}

function removeAt(members: PartyMember[], index: number) {
  if (index < 0 || index >= 3 || !members[index]?.servant) return;
  const replacementIndex = members.findIndex((member, i) => i >= 3 && member.servant);
  members[index] =
    replacementIndex === -1
      ? { memberId: null, servant: null, isSupport: false }
      : { ...members[replacementIndex] };
  if (replacementIndex !== -1) {
    members[replacementIndex] = { memberId: null, servant: null, isSupport: false };
  }
  compactBackline(members);
}

function withdrawToBack(members: PartyMember[], index: number) {
  if (index < 0 || index >= 3) return;
  const member = members[index];
  if (!member?.servant) return;
  if (members.slice(0, 3).filter((candidate) => candidate.servant).length < 2) return;
  compactBackline(members);
  const replacementIndex = members.findIndex((candidate, i) => i >= 3 && candidate.servant);
  if (replacementIndex === -1) return;
  // Withdraw to the end of the reserve queue, preserving every member's identity.
  removeAt(members, index);
  const tailIndex = members.findIndex((candidate, i) => i >= 3 && !candidate.servant);
  members[tailIndex] = { ...member };
}

function applyRule(
  members: PartyMember[],
  sourceIndex: number,
  rule: ChangeOrderRule
) {
  if (rule.effect.type === "removeSelf") {
    removeAt(members, sourceIndex);
    return;
  }

  if (rule.effect.type === "removeFirstAlly") {
    const targetIndex = [0, 1, 2].find((i) => i !== sourceIndex && members[i]?.servant);
    if (targetIndex != null) removeAt(members, targetIndex);
    return;
  }

  withdrawToBack(members, sourceIndex);
}

function applyPreparationAction(
  members: PartyMember[],
  action: PreparationAction,
  timing: ChangeOrderRule["timing"] = "immediate"
) {
  const resolvedAction = resolvePreparationAction(action, members);
  if (timing === "endOfTurn" && action.type !== "servant") return;

  if (resolvedAction.type === "equipment" && resolvedAction.orderChange) {
    const frontIndex = parseServantPosition(resolvedAction.orderChange.front);
    const backIndex = parseServantPosition(resolvedAction.orderChange.back);
    if (
      frontIndex != null &&
      backIndex != null &&
      frontIndex < 3 &&
      backIndex >= 3 &&
      members[frontIndex]?.servant &&
      members[backIndex]?.servant
    ) {
      [members[frontIndex], members[backIndex]] = [
        { ...members[backIndex] },
        { ...members[frontIndex] },
      ];
    }
    return;
  }

  if (resolvedAction.type !== "servant") return;
  const sourceIndex = parseServantPosition(resolvedAction.servant);
  if (sourceIndex == null || !resolvedAction.skill) return;
  const servant = members[sourceIndex]?.servant;
  if (!servant) return;
  const rule = CHANGE_ORDER_RULES.find(
    (r) =>
      r.servantId === servant.id &&
      r.trigger.type === "servantSkill" &&
      r.trigger.skill === resolvedAction.skill &&
      (r.timing ?? "immediate") === timing
  );
  if (rule) applyRule(members, sourceIndex, rule);
}

function applyAttackCard(
  members: PartyMember[],
  card: string | null | undefined,
  npUseCounts: Map<number, number>
) {
  const sourceIndex = parseServantPosition(card);
  if (sourceIndex == null || !card?.endsWith("_np")) return;
  const servant = members[sourceIndex]?.servant;
  if (!servant) return;
  const nextCount = (npUseCounts.get(servant.id) ?? 0) + 1;
  npUseCounts.set(servant.id, nextCount);
  const rule = CHANGE_ORDER_RULES.find(
    (r) =>
      r.servantId === servant.id &&
      r.trigger.type === "attackCard" &&
      r.trigger.card === "np" &&
      (r.timing ?? "immediate") === "immediate" &&
      (r.trigger.activationUseCount == null ||
        r.trigger.activationUseCount === nextCount)
  );
  if (rule) applyRule(members, sourceIndex, rule);
}

export function deriveMembersAfterPreparationActions(
  initialMembers: PartyMember[],
  actions: PreparationAction[]
): PartyMember[] {
  const members = initialMembers.map((member) => ({ ...member }));
  for (const action of actions) {
    applyPreparationAction(members, action);
  }
  return members;
}

export function deriveMembersAfterAttackCards(
  initialMembers: PartyMember[],
  cards: ReadonlyArray<{ card: string | null | undefined }>
): PartyMember[] {
  const members = initialMembers.map((member) => ({ ...member }));
  const npUseCounts = new Map<number, number>();
  for (const card of cards) {
    applyAttackCard(members, card.card, npUseCounts);
  }
  return members;
}

export function deriveLineupAfterPreparationActions(
  initialLineup: (Servant | null)[],
  actions: PreparationAction[]
): (Servant | null)[] {
  return partyMembersToServants(
    deriveMembersAfterPreparationActions(toPartyMembers(initialLineup), actions)
  );
}

export function deriveLineupAfterAttackCards(
  initialLineup: (Servant | null)[],
  cards: ReadonlyArray<{ card: string | null | undefined }>
): (Servant | null)[] {
  return partyMembersToServants(
    deriveMembersAfterAttackCards(toPartyMembers(initialLineup), cards)
  );
}

export function deriveScenePartyServants(
  initialLineup: (Servant | null)[],
  scenes: BattleScene[]
): (Servant | null)[][] {
  return deriveScenePartyLineups(initialLineup, scenes).map((lineup) =>
    lineup.slice(0, 3)
  );
}

export function deriveScenePartyLineups(
  initialLineup: (Servant | null)[],
  scenes: BattleScene[]
): (Servant | null)[][] {
  return deriveScenePartyMembers(toPartyMembers(initialLineup), scenes).map(
    partyMembersToServants
  );
}

export function deriveScenePartyMembers(
  initialMembers: PartyMember[],
  scenes: BattleScene[]
): PartyMember[][] {
  const members = initialMembers.map((member) => ({ ...member }));
  const sceneMembers: PartyMember[][] = [];
  const npUseCounts = new Map<number, number>();

  for (const scene of scenes) {
    sceneMembers.push(members.map((member) => ({ ...member })));

    for (const turn of sceneTurns(scene)) {
      applyTurnLineupChanges(members, turn, npUseCounts);
    }
  }

  return sceneMembers;
}

export function deriveTurnPartyMembers(
  initialMembers: PartyMember[],
  scenes: BattleScene[],
  targetSceneIndex: number,
  targetTurnIndex: number
): PartyMember[] {
  const members = initialMembers.map((member) => ({ ...member }));
  const npUseCounts = new Map<number, number>();

  for (const [sceneIndex, scene] of scenes.entries()) {
    if (sceneIndex > targetSceneIndex) break;
    const turns = sceneTurns(scene);
    for (const [turnIndex, turn] of turns.entries()) {
      if (sceneIndex === targetSceneIndex && turnIndex >= targetTurnIndex) {
        return members.map((member) => ({ ...member }));
      }
      applyTurnLineupChanges(members, turn, npUseCounts);
    }
  }

  return members.map((member) => ({ ...member }));
}

function sceneTurns(scene: BattleScene): BattleTurn[] {
  if (scene.turns?.length) return scene.turns;
  return [
    {
      id: `${scene.id}_legacy_turn_1`,
      preparationActions: scene.preparationActions ?? [],
      servantActions: scene.servantActions ?? [],
      equipmentActions: scene.equipmentActions ?? [],
      commandSpellActions: scene.commandSpellActions ?? [],
      enemyTarget: scene.enemyTarget ?? null,
      attackPriority: scene.attackPriority ?? [],
    },
  ];
}

function applyTurnLineupChanges(
  members: PartyMember[],
  turn: BattleTurn,
  npUseCounts: Map<number, number>
) {
  for (const action of turn.preparationActions ?? turn.servantActions) {
    applyPreparationAction(members, action, "immediate");
  }

  if ((turn.attackMode ?? "normal") === "normal") {
    for (const card of turn.attackPriority) {
      applyAttackCard(members, card.card, npUseCounts);
    }
  }

  for (const action of turn.preparationActions ?? turn.servantActions) {
    applyPreparationAction(members, action, "endOfTurn");
  }
}
