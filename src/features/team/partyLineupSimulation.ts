import changeOrderRulesJson from "../../../src-tauri/src/resources/change_order_servants.json";
import type {
  BattleScene,
  BattleTurn,
  PreparationAction
} from "../../types/command";
import type { Servant } from "../../types/servant";
import type { PartyMember } from "./partyMembers";
import { parseServantPosition, partyMembersToServants, toPartyMembers } from "./partyMembers";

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

/** The support takes a place even when any servant may be borrowed. */
function occupied(member: PartyMember | undefined): boolean {
  return member != null && (member.servant != null || member.isSupport);
}

const EMPTY_MEMBER: PartyMember = { memberId: null, servant: null, isSupport: false };

function compactBackline(members: PartyMember[]) {
  const backline = members
    .slice(3)
    .filter(occupied);
  for (let i = 3; i < members.length; i += 1) {
    members[i] = backline[i - 3] ?? { ...EMPTY_MEMBER };
  }
}

function removeAt(members: PartyMember[], index: number) {
  if (index < 0 || index >= 3 || !occupied(members[index])) return;
  const replacementIndex = members.findIndex((member, i) => i >= 3 && occupied(member));
  members[index] =
    replacementIndex === -1
      ? { ...EMPTY_MEMBER }
      : { ...members[replacementIndex] };
  if (replacementIndex !== -1) {
    members[replacementIndex] = { ...EMPTY_MEMBER };
  }
  compactBackline(members);
}

function withdrawToBack(members: PartyMember[], index: number) {
  if (index < 0 || index >= 3) return;
  const member = members[index];
  if (!occupied(member)) return;
  if (members.slice(0, 3).filter(occupied).length < 2) return;
  compactBackline(members);
  const replacementIndex = members.findIndex((candidate, i) => i >= 3 && occupied(candidate));
  if (replacementIndex === -1) return;
  // Withdraw to the end of the reserve queue, preserving every member's identity.
  removeAt(members, index);
  const tailIndex = members.findIndex((candidate, i) => i >= 3 && !occupied(candidate));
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
    const targetIndex = [0, 1, 2].find((i) => i !== sourceIndex && occupied(members[i]));
    if (targetIndex != null) removeAt(members, targetIndex);
    return;
  }

  withdrawToBack(members, sourceIndex);
}

interface WrittenMember {
  value: string | null | undefined;
  memberId?: string | null;
  servantId?: number | null;
  isSupport?: boolean | null;
}

/** Where the member an action names stands now: null when none is named, undefined when
 * they are not in the row the action needs. The runner skips such an action
 * (`current_slot_for_member_ref`). */
function standingAt(
  members: PartyMember[],
  original: PartyMember[],
  { value, memberId, servantId, isSupport }: WrittenMember,
  row: "front" | "back" = "front",
): number | null | undefined {
  const inRow = (index: number) => (row === "front" ? index < 3 : index >= 3);
  const byMember = memberId ? members.findIndex(member =>
    occupied(member) && member.memberId === memberId) : -1;
  const found = byMember >= 0 || servantId == null ? byMember : members.findIndex(member =>
    member.servant?.id === servantId && member.isSupport === (isSupport === true));
  if (found >= 0) return inRow(found) ? found : undefined;
  if (value == null) return null;
  // Written as a position only, or the servant has left the field.
  const written = parseServantPosition(value);
  if (written == null || !occupied(original[written])) return undefined;
  const { memberId: id, servant, isSupport: support } = original[written];
  const now = members.findIndex(member => occupied(member) && member.isSupport === support
    && (id != null ? member.memberId === id : member.servant?.id === servant?.id));
  const index = now >= 0 ? now : written;
  return inRow(index) && occupied(members[index]) ? index : undefined;
}

function applyPreparationAction(
  members: PartyMember[],
  original: PartyMember[],
  action: PreparationAction,
  timing: ChangeOrderRule["timing"] = "immediate"
) {
  if (action.type !== "servant" && !(action.type === "equipment" && action.orderChange)) return;
  if (timing === "endOfTurn" && action.type !== "servant") return;
  const target = standingAt(members, original, {
    value: action.target, memberId: action.targetMemberId,
    servantId: action.targetServantId, isSupport: action.targetIsSupport,
  });
  if (target === undefined || (target != null && !members[target].servant)) return;

  if (action.type === "equipment") {
    const change = action.orderChange!;
    const front = standingAt(members, original, {
      value: change.front, memberId: change.frontMemberId,
      servantId: change.frontServantId, isSupport: change.frontIsSupport,
    });
    const back = standingAt(members, original, {
      value: change.back, memberId: change.backMemberId,
      servantId: change.backServantId, isSupport: change.backIsSupport,
    }, "back");
    if (front != null && back != null) {
      [members[front], members[back]] = [{ ...members[back] }, { ...members[front] }];
    }
    return;
  }

  const sourceIndex = standingAt(members, original, {
    value: action.servant, memberId: action.servantMemberId,
    servantId: action.servantId, isSupport: action.servantIsSupport,
  });
  const servant = sourceIndex == null ? null : members[sourceIndex].servant;
  if (sourceIndex == null || !servant || !action.skill) return;
  const rule = CHANGE_ORDER_RULES.find(
    (r) =>
      r.servantId === servant.id &&
      r.trigger.type === "servantSkill" &&
      r.trigger.skill === action.skill &&
      (r.timing ?? "immediate") === timing
  );
  if (rule) applyRule(members, sourceIndex, rule);
}

type NpUseCounts = Map<string | number, number>;

interface LineupCard {
  card: string | null | undefined;
  memberId?: string | null;
}

function applyAttackCard(
  members: PartyMember[],
  { card, memberId }: LineupCard,
  npUseCounts: NpUseCounts
) {
  // The runner presses the card where its member stands now.
  const current = memberId ? members.slice(0, 3).findIndex(member =>
    occupied(member) && member.memberId === memberId) : -1;
  const sourceIndex = current >= 0 ? current : parseServantPosition(card);
  if (sourceIndex == null || !card?.endsWith("_np")) return;
  const servant = members[sourceIndex]?.servant;
  if (!servant) return;
  // Two copies of one servant count for themselves, as in the runner.
  const counted = members[sourceIndex].memberId ?? servant.id;
  const nextCount = (npUseCounts.get(counted) ?? 0) + 1;
  npUseCounts.set(counted, nextCount);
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
    applyPreparationAction(members, initialMembers, action);
  }
  return members;
}

export function deriveMembersAfterAttackCards(
  initialMembers: PartyMember[],
  cards: ReadonlyArray<LineupCard>
): PartyMember[] {
  const members = initialMembers.map((member) => ({ ...member }));
  const npUseCounts = new Map<string | number, number>();
  for (const card of cards) {
    applyAttackCard(members, card, npUseCounts);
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
  const npUseCounts = new Map<string | number, number>();

  for (const scene of scenes) {
    sceneMembers.push(members.map((member) => ({ ...member })));

    for (const turn of sceneTurns(scene)) {
      applyTurnLineupChanges(members, initialMembers, turn, npUseCounts);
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
  const npUseCounts = new Map<string | number, number>();

  for (const [sceneIndex, scene] of scenes.entries()) {
    if (sceneIndex > targetSceneIndex) break;
    const turns = sceneTurns(scene);
    for (const [turnIndex, turn] of turns.entries()) {
      if (sceneIndex === targetSceneIndex && turnIndex >= targetTurnIndex) {
        return members.map((member) => ({ ...member }));
      }
      applyTurnLineupChanges(members, initialMembers, turn, npUseCounts);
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
  original: PartyMember[],
  turn: BattleTurn,
  npUseCounts: NpUseCounts
) {
  for (const action of turn.preparationActions ?? turn.servantActions) {
    applyPreparationAction(members, original, action, "immediate");
  }

  if ((turn.attackMode ?? "normal") === "normal") {
    for (const card of turn.attackPriority) {
      applyAttackCard(members, card, npUseCounts);
    }
  }

  for (const action of turn.preparationActions ?? turn.servantActions) {
    applyPreparationAction(members, original, action, "endOfTurn");
  }
}
