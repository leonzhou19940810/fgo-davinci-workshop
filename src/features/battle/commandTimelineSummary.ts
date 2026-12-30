import type { BattleScene, BattleTurn } from "../../types/command";
import { prepSummary } from "../advanced/advancedCommandModel";
import { servantLabel } from "../../components/common/battleActorLabels";
import {
  deriveMembersAfterAttackCards,
  deriveMembersAfterPreparationActions,
  deriveTurnPartyMembers,
  partyMembersToServants,
  resolveMemberRefIndex,
  resolvePreparationAction,
  type PartyMember,
} from "../team/partyServants";
import { CARD_COMBO_LABELS } from "./cardComboLabels";
import type { CommandTimelineScene } from "./CommandWorkspace";

// Presentation only; every edit continues to use the backend-owned document.
function turnSummary(turn: BattleTurn, initialMembers: PartyMember[]): string[] {
  let members = initialMembers;
  const summary = (turn.preparationActions ?? []).map(action => {
    const line = prepSummary(resolvePreparationAction(action, members), partyMembersToServants(members))
      .replace(" to ", " → ").replace("Order Change", "换人");
    members = deriveMembersAfterPreparationActions(members, [action]);
    return line;
  });
  if (turn.enemyTarget) summary.push(`敌方目标 ${turn.enemyTarget.replace("enemy_", "")}`);
  const attackMembers = members;
  const cards = turn.attackPriority ?? [];
  const labels: Record<string, string> = { np: "宝具", buster: "红卡", arts: "蓝卡", quick: "绿卡", all: "任意卡" };
  if ((turn.attackMode ?? "normal") === "normal") {
    if (turn.cardCombo) summary.push(`出卡打法 · ${CARD_COMBO_LABELS[turn.cardCombo]}`);
    cards.forEach((card, index) => {
      if (!card.card) return;
      const match = card.card.match(/^(servant_[1-3])_(np|buster|arts|quick|all)$/);
      if (!match) { summary.push(`攻击：${card.card}`); return; }
      const lineup = deriveMembersAfterAttackCards(attackMembers, cards.slice(0, index));
      const slot = resolveMemberRefIndex(lineup, match[1], card.memberId, card.servantId, card.isSupport);
      summary.push(`${servantLabel(slot ?? Number(match[1].slice(-1)) - 1, slot == null ? null : lineup[slot]?.servant ?? null)} · ${labels[match[2]]}`);
    });
  } else {
    summary.push(turn.attackMode === "critical" ? "暴击出卡策略" : `高级出卡 · ${turn.advancedCardStrategy?.customRules.length ?? 0} 条规则`);
  }
  return summary;
}

export function commandTimeline(scenes: BattleScene[], initialMembers: PartyMember[]): CommandTimelineScene[] {
  return scenes.map((scene, wave) => ({
    id: scene.id,
    turns: scene.turns.map((turn, index) => ({
      id: turn.id,
      summary: turnSummary(turn, deriveTurnPartyMembers(initialMembers, scenes, wave, index)),
    })),
  }));
}
