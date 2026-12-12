import { servantLabel } from "../../components/common/battleActorLabels";
import type {
  AttackCard
} from "../../types/command";
import type { Servant } from "../../types/servant";
import {
  CARD_LABELS,
  FIXED_ATTACK_CARD_COUNT
} from "./battleSceneModel";

export function attackSummary(card: AttackCard, partyServants: (Servant | null)[]): string {
  const match = card.card?.match(/^servant_([1-3])_(np|buster|arts|quick|all)$/);
  if (!match) return "未设置攻击";
  const index = Number(match[1]) - 1;
  const kind = match[2];
  return `${servantLabel(index, partyServants[index] ?? null)} ${CARD_LABELS[kind]}`;
}

export function attackSlotLabel(index: number): string {
  return index < FIXED_ATTACK_CARD_COUNT ? `指令卡${["一", "二", "三"][index]}` : "";
}
