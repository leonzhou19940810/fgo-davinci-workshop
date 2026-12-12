import { ChevronUpIcon, ChevronDownIcon, Cross2Icon } from "@radix-ui/react-icons";
import { IconButton, Text } from "@radix-ui/themes";
import { SectionHeading } from "../../components/common/SectionHeading";
import { QuickNpPalette } from "../battle/QuickNpPalette";
import type { PartyMember } from "../team/partyServants";
import type { GrandCardRuleConfig, GrandCardRuleSlotConfig, GrandCardStrategy } from "../../types/project";
import { createId, defaultRuleSlot } from "./advancedCommandModel";

function memberIndex(slot: GrandCardRuleSlotConfig, members: PartyMember[]): number {
  if (slot.memberId != null) return members.findIndex(member => member.memberId === slot.memberId
    && (slot.servantId == null || member.servant?.id === slot.servantId && member.isSupport === (slot.isSupport === true)));
  if (slot.slotIndex != null) return members[slot.slotIndex]?.servant ? slot.slotIndex : -1;
  // A servant-only legacy rule matches both copies. It is not a unique quick selection.
  const matches = members.flatMap((member, index) => member.servant?.id === slot.servantId ? [index] : []);
  return matches.length === 1 ? matches[0] : -1;
}

function quickSlots(rule: GrandCardRuleConfig | undefined, members: PartyMember[]): GrandCardRuleSlotConfig[] | null {
  if (!rule || rule.slots.length !== 3) return null;
  const selected: GrandCardRuleSlotConfig[] = [];
  let padding = false;
  for (const slot of rule.slots) {
    if (slot.kind === "any" && slot.color === "any" && !slot.grandServant && slot.memberId == null && slot.slotIndex == null && slot.servantId == null) {
      padding = true;
    } else if (!padding && slot.kind === "np" && !slot.grandServant && memberIndex(slot, members) >= 0 && memberIndex(slot, members) < 3) {
      selected.push(slot);
    } else return null;
  }
  return selected.length ? selected : null;
}

export function QuickGrandNpPanel({ strategy, members, faces, disabled, onChange }: {
  strategy?: GrandCardStrategy;
  members: PartyMember[];
  faces: Record<string, string | null>;
  disabled: boolean;
  onChange: (strategy: GrandCardStrategy) => void;
}) {
  const rules = strategy?.customRules ?? [];
  const represented = quickSlots(rules[0], members);
  const selected = represented ?? [];
  const remainingCount = rules.length - (represented ? 1 : 0);
  const orders = members.slice(0, 3).map((_, index) => selected.flatMap((slot, order) => memberIndex(slot, members) === index ? [order + 1] : []));
  const save = (slots: GrandCardRuleSlotConfig[]) => {
    const rest = represented ? rules.slice(1) : rules;
    const customRules = slots.length ? [{
      ...(represented ? rules[0] : { id: createId("grand_rule"), name: "快捷宝具" }),
      slots: [...slots, ...Array.from({ length: 3 - slots.length }, defaultRuleSlot)],
    }, ...rest] : rest;
    onChange({ ...strategy, customRules });
  };
  const toggle = (index: number) => {
    if (orders[index].length) {
      save(selected.filter(slot => memberIndex(slot, members) !== index));
      return;
    }
    if (selected.length >= 3) return;
    const member = members[index];
    save([...selected, { memberId: member.memberId, slotIndex: index, servantId: member.servant?.id ?? null,
      isSupport: member.isSupport, grandServant: false, kind: "np", color: member.servant?.noblePhantasmCard ?? "any" }]);
  };
  return <section className="battle-phase quick-attack-phase quick-grand-np">
    <SectionHeading english="NOBLE PHANTASM">宝具顺序</SectionHeading>
    <QuickNpPalette members={members} faces={faces} orders={orders} disabled={disabled} available={orders.map(order => order.length > 0 || selected.length < 3)} toggle onSelect={toggle} />
    {selected.length > 0 ? <ol className="quick-np-sequence" aria-label="当前回合宝具顺序">
      {selected.map((slot, order) => {
        const member = members[memberIndex(slot, members)];
        return <li key={order}>
          <span className="quick-np-sequence-number">{order + 1}</span>
          <span className="quick-np-sequence-name">{member?.servant?.name_cn ?? "未在场从者"}{member?.isSupport ? " · 助战" : ""}</span>
          <span className="quick-np-move">
          <IconButton type="button" variant="ghost" size="1" color="gray" disabled={disabled || order === 0} aria-label={`前移宝具 ${order + 1}`}
            onClick={() => { const next = [...selected]; [next[order - 1], next[order]] = [next[order], next[order - 1]]; save(next); }}><ChevronUpIcon /></IconButton>
          <IconButton type="button" variant="ghost" size="1" color="gray" disabled={disabled || order === selected.length - 1} aria-label={`后移宝具 ${order + 1}`}
            onClick={() => { const next = [...selected]; [next[order + 1], next[order]] = [next[order], next[order + 1]]; save(next); }}><ChevronDownIcon /></IconButton>
          </span>
          <IconButton type="button" variant="ghost" size="1" color="gray" disabled={disabled} aria-label={`取消宝具 ${order + 1}`}
            onClick={() => save(selected.filter((_, index) => order !== index))}><Cross2Icon /></IconButton>
        </li>;
      })}
    </ol> : <Text as="p" size="1" color="gray" className="quick-np-hint">{rules.length ? "已有复杂出卡规则；点选宝具会优先于这些规则" : "点击宝具，按选择顺序优先释放"}</Text>}
    {selected.length > 0 && <Text as="p" size="1" color="gray" className="quick-np-hint">宝具未就绪时沿用后续策略</Text>}
    {remainingCount > 0 && <Text as="p" size="1" color="gray" className="quick-np-hint" aria-label="保留出卡规则">保留 {remainingCount} 条出卡规则，可在「宝具与出卡策略」编辑</Text>}
  </section>;
}
