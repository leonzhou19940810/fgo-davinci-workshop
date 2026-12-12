import type {
  PreparationAction
} from "../../types/command";
import type { Project } from "../../types/project";
import type { Servant } from "../../types/servant";
import type { SlotItem } from "./ContentGrid";

export interface PartyMember {
  memberId?: string | null;
  servant: Servant | null;
  isSupport: boolean;
}

export function toPartyMembers(lineup: (Servant | null)[]): PartyMember[] {
  return lineup.map((servant) => ({ memberId: null, servant, isSupport: false }));
}

export function partyMembersToServants(members: PartyMember[]): (Servant | null)[] {
  return members.map((member) => member.servant);
}

/**
 * Derive the full party from the team-builder slots.
 *
 * The display order of `slots` is authoritative, including the support
 * slot. The returned `PartyMember` keeps the support-slot identity with
 * that party entry so UI badges can distinguish a borrowed servant from
 * an owned copy of the same servant.
 */
export function derivePartyMembers(
  slots: SlotItem[],
  activeProject: Project | null,
  servants: Servant[]
): PartyMember[] {
  const supportPinned =
    activeProject?.supportServantId != null
      ? (servants.find((s) => s.variantKey === activeProject.supportServantVariantKey) ??
        servants.find((s) => s.id === activeProject.supportServantId) ??
        null)
      : null;
  return slots.map((slot) => ({
    memberId: slot.id,
    servant: slot.type === "support" ? supportPinned : slot.servant,
    isSupport: slot.type === "support",
  }));
}

/**
 * Derive the front-line party (positions 1-3) from the team-builder slots.
 *
 * The display order of `slots` is authoritative — whichever cell sits in
 * the first three positions is part of the front-line, including the
 * support slot. When the support slot lands in positions 1-3 it
 * contributes the project's pinned support servant
 * (`Project.supportServantId`); the per-slot `servantId` for support is
 * always null and must not be read here.
 */
export function derivePartyServants(
  slots: SlotItem[],
  activeProject: Project | null,
  servants: Servant[]
): (Servant | null)[] {
  return derivePartyLineup(slots, activeProject, servants).slice(0, 3);
}

export function derivePartyLineup(
  slots: SlotItem[],
  activeProject: Project | null,
  servants: Servant[]
): (Servant | null)[] {
  return partyMembersToServants(derivePartyMembers(slots, activeProject, servants));
}

export function parseServantPosition(value: string | null | undefined): number | null {
  const match = value?.match(/^servant_([1-6])(?:_|$)/);
  if (!match) return null;
  return Number(match[1]) - 1;
}

export function memberRefAt(
  members: PartyMember[],
  value: string | null | undefined
): { memberId: string | null; servantId: number | null; isSupport: boolean } {
  const index = parseServantPosition(value);
  const member = index == null ? null : members[index] ?? null;
  return {
    memberId: member?.memberId ?? null,
    servantId: member?.servant?.id ?? null,
    isSupport: member?.isSupport === true,
  };
}

export function resolveMemberRefIndex(
  members: PartyMember[],
  fallbackValue: string | null | undefined,
  memberId: string | null | undefined,
  servantId: number | null | undefined,
  isSupport: boolean | null | undefined
): number | null {
  if (memberId) {
    const index = members.findIndex((member) => member.memberId === memberId);
    if (index >= 0) return index;
  }
  if (servantId != null) {
    const support = isSupport === true;
    const index = members.findIndex(
      (member) => member.servant?.id === servantId && member.isSupport === support
    );
    if (index >= 0) return index;
  }
  return parseServantPosition(fallbackValue);
}

function resolveActionSlot(
  members: PartyMember[],
  fallbackValue: string | null | undefined,
  memberId: string | null | undefined,
  servantId: number | null | undefined,
  isSupport: boolean | null | undefined
): string | null {
  const index = resolveMemberRefIndex(members, fallbackValue, memberId, servantId, isSupport);
  return index == null ? fallbackValue ?? null : `servant_${index + 1}`;
}

export function slotStringForMemberRef(
  previousMembers: PartyMember[],
  nextMembers: PartyMember[],
  fallbackValue: string | null | undefined,
  memberId: string | null | undefined,
  servantId: number | null | undefined,
  isSupport: boolean | null | undefined,
  maxIndex: number
): { value: string | null; memberId: string | null; servantId: number | null; isSupport: boolean } {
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
  return {
    value: index != null && index < maxIndex ? `servant_${index + 1}` : fallbackValue ?? null,
    memberId: resolvedMemberId,
    servantId: resolvedServantId,
    isSupport: resolvedIsSupport,
  };
}

export function resolvePreparationAction(action: PreparationAction, members: PartyMember[]): PreparationAction {
  if (action.type === "servant") {
    return {
      ...action,
      servant: resolveActionSlot(
        members,
        action.servant,
        action.servantMemberId,
        action.servantId,
        action.servantIsSupport
      ),
      target: resolveActionSlot(
        members,
        action.target,
        action.targetMemberId,
        action.targetServantId,
        action.targetIsSupport
      ),
    };
  }
  if (action.type === "equipment") {
    return {
      ...action,
      target: resolveActionSlot(
        members,
        action.target,
        action.targetMemberId,
        action.targetServantId,
        action.targetIsSupport
      ),
      orderChange: action.orderChange
        ? {
          ...action.orderChange,
          front: resolveActionSlot(
            members,
            action.orderChange.front,
            action.orderChange.frontMemberId,
            action.orderChange.frontServantId,
            action.orderChange.frontIsSupport
          ),
          back: resolveActionSlot(
            members,
            action.orderChange.back,
            action.orderChange.backMemberId,
            action.orderChange.backServantId,
            action.orderChange.backIsSupport
          ),
        }
        : action.orderChange,
    };
  }
  if (action.type === "enemyTarget") {
    return action;
  }
  return {
    ...action,
    target: resolveActionSlot(
      members,
      action.target,
      action.targetMemberId,
      action.targetServantId,
      action.targetIsSupport
    ),
  };
}
