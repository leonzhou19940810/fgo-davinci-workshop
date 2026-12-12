import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { BattleSceneBlock } from "../BattleSceneBlock";
import type { BattleTurn } from "../../../types/command";
import type { PartyMember } from "../../team/partyServants";

const members: PartyMember[] = [1, 2, 3, 4, 5, 6].map((id, index) => ({
  memberId: `member-${id}`, isSupport: index === 2,
  servant: { id, variantKey: String(id), name_cn: `从者${id}`, name_jp: "", name_en: "", class: "saber", rarity: 5 },
}));
const turn = (patch: Partial<BattleTurn> = {}): BattleTurn => ({
  id: "turn", preparationActions: [], servantActions: [], equipmentActions: [], commandSpellActions: [],
  attackMode: "normal", attackPriority: [1, 2, 3].map(id => ({ id: `card-${id}`, card: null })), ...patch,
});

function Editor({ initial, party = members, onChange = vi.fn() }: { initial: BattleTurn; party?: PartyMember[]; onChange?: (value: BattleTurn) => void }) {
  const [value, setValue] = useState(initial);
  return <BattleSceneBlock quickMode skillEditorLayout="simple" scene={value} partyMembers={party} partyServants={party.map(member => member.servant)}
    turnAttackModesEnabled onChange={next => { onChange(next); setValue(next); }} />;
}

describe("quick battle actions", () => {
  it("shows skills and one-click noble phantasms together and keeps unset special rules collapsed", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    renderWithTheme(<Editor initial={turn()} onChange={onChange} />);
    expect(await screen.findByRole("group", { name: "简易技能设置" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "添加从者3宝具" }));
    expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ attackPriority: [
      expect.objectContaining({ id: "card-1", card: "servant_3_np", memberId: "member-3", servantId: 3, isSupport: true }),
      { id: "card-2", card: null }, { id: "card-3", card: null },
    ] }));
    expect(screen.queryByRole("group", { name: "敌方目标选择" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /特殊设置/ }));
    expect(screen.getByRole("group", { name: "敌方目标选择" })).toBeInTheDocument();
  });

  it("does not mark every legacy member selected when member IDs are absent", async () => {
    const user = userEvent.setup();
    const legacyParty = members.map(member => ({ ...member, memberId: null }));
    renderWithTheme(<Editor initial={turn()} party={legacyParty} />);
    await user.click(screen.getByRole("button", { name: "添加从者1宝具" }));
    expect(screen.getByRole("button", { name: "取消从者1宝具" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "添加从者2宝具" })).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByRole("button", { name: "添加从者3宝具" })).toHaveAttribute("aria-pressed", "false");
  });

  it("toggles only the chosen member's NPs, retaining duplicates until explicitly cancelled", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const party = members.map(member => ({ ...member }));
    party[1] = { memberId: "support-twin", servant: party[0].servant, isSupport: true };
    const initial = turn({ attackPriority: [
      { id: "one", card: "servant_1_np", memberId: "member-1", servantId: 1, isSupport: false },
      { id: "two", card: "servant_2_np", memberId: "support-twin", servantId: 1, isSupport: true },
      { id: "three", card: "servant_3_arts", memberId: "member-3", servantId: 3 },
      { id: "four", card: "servant_1_np", memberId: "member-1", servantId: 1, isSupport: false },
    ], enemyTarget: "enemy_3", advancedCardStrategy: { customRules: [] } });
    renderWithTheme(<Editor initial={initial} party={party} onChange={onChange} />);
    expect(onChange).not.toHaveBeenCalled();
    const buttons = screen.getAllByRole("button", { name: "取消从者1宝具" });
    expect(within(buttons[0]).getByLabelText("出卡顺序 1、4")).toBeInTheDocument();
    await user.click(buttons[0]);
    const saved = onChange.mock.lastCall![0] as BattleTurn;
    expect(saved.attackPriority).toEqual([
      { id: "one", card: null, memberId: null, servantId: null, isSupport: false },
      initial.attackPriority[1], initial.attackPriority[2],
    ]);
    expect(saved.enemyTarget).toEqual(initial.enemyTarget);
    expect(saved.advancedCardStrategy).toEqual(initial.advancedCardStrategy);
    expect(screen.getByRole("button", { name: "取消从者1宝具" })).toHaveTextContent("助战");
  });

  it("preserves stale legacy references when cancelling a clearly identified member", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    const stale = { id: "stale", card: "servant_1_np", memberId: "removed-member", servantId: 999 };
    renderWithTheme(<Editor initial={turn({ attackPriority: [
      { id: "valid", card: "servant_1_np", memberId: "member-1", servantId: 1 },
      stale, { id: "empty", card: null },
    ] })} onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: "取消从者1宝具" }));
    expect(onChange.mock.lastCall![0].attackPriority[0].card).toBeNull();
    expect(onChange.mock.lastCall![0].attackPriority[1]).toEqual(stale);
  });

  it("shows chosen NP order, moves cards inline and clears without changing hidden settings", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const initial = turn({ enemyTarget: "enemy_2", advancedCardStrategy: { customRules: [] } });
    renderWithTheme(<Editor initial={initial} onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: "添加从者1宝具" }));
    await user.click(screen.getByRole("button", { name: "添加从者3宝具" }));
    const own = screen.getByRole("button", { name: "取消从者1宝具" });
    const support = screen.getByRole("button", { name: "取消从者3宝具" });
    expect(own).toHaveAttribute("aria-pressed", "true");
    expect(within(own).getByLabelText("出卡顺序 1")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "前移出卡 2" }));
    expect(within(support).getByLabelText("出卡顺序 1")).toBeInTheDocument();
    const saved = onChange.mock.lastCall![0] as BattleTurn;
    expect(saved.attackPriority[0]).toMatchObject({ card: "servant_3_np", memberId: "member-3", isSupport: true });
    expect(saved.attackPriority[1]).toMatchObject({ card: "servant_1_np", memberId: "member-1" });
    expect(saved.enemyTarget).toBe(initial.enemyTarget);
    expect(saved.advancedCardStrategy).toEqual(initial.advancedCardStrategy);
    await user.click(screen.getAllByRole("button", { name: "清除指令卡" })[0]);
    expect(screen.getByRole("button", { name: "添加从者3宝具" })).toHaveAttribute("aria-pressed", "false");
    expect(onChange.mock.lastCall![0].attackPriority[0].card).toBeNull();
    expect(onChange.mock.lastCall![0].attackPriority[1].card).toBe("servant_1_np");
  });

  it("fills the first empty card and appends only after all slots are filled, preserving hidden strategies", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    const initial = turn({
      attackPriority: [{ id: "one", card: "servant_1_arts" }, { id: "two", card: null }, { id: "three", card: "servant_3_np" }],
      enemyTarget: "enemy_4", advancedCardStrategy: { customRules: [] },
      criticalStrategy: { memberPriority: [{ memberId: "member-2", slotIndex: 1, servantId: 2, isSupport: false }], chainPriority: ["arts", "mighty"] },
    });
    renderWithTheme(<Editor initial={initial} onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: "添加从者2宝具" }));
    await user.click(screen.getByRole("button", { name: "添加从者1宝具" }));
    const saved = onChange.mock.lastCall![0];
    expect(saved.attackPriority).toEqual([
      initial.attackPriority[0], expect.objectContaining({ id: "two", card: "servant_2_np" }), initial.attackPriority[2],
      expect.objectContaining({ card: "servant_1_np", memberId: "member-1" }),
    ]);
    expect(saved.criticalStrategy).toEqual(initial.criticalStrategy);
    expect(saved.advancedCardStrategy).toEqual(initial.advancedCardStrategy);
    expect(saved.enemyTarget).toBe("enemy_4");
  });

  it("uses the lineup after order change and prior attacks for the next noble phantasm", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    const party = members.map(member => ({ ...member }));
    party[0] = { ...party[0], servant: { ...party[0].servant!, id: 16, variantKey: "16", name_cn: "阿拉什" } };
    renderWithTheme(<Editor party={party} initial={turn({
      preparationActions: [{ type: "equipment", id: "swap", skill: "skill_3", target: null,
        orderChange: { front: "servant_2", frontMemberId: "member-2", back: "servant_4", backMemberId: "member-4" } }],
      attackPriority: [{ id: "one", card: "servant_1_np" }, { id: "two", card: null }, { id: "three", card: null }],
    })} onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: "添加从者2宝具" }));
    expect(onChange.mock.lastCall![0].attackPriority[1]).toMatchObject({ card: "servant_1_np", memberId: "member-2", servantId: 2 });
  });

  it("preserves special attack mode when expanding settings or reordering skills", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    const initial = turn({ attackMode: "critical", criticalStrategy: { memberPriority: [], chainPriority: ["arts"] },
      preparationActions: [{ type: "equipment", id: "first", skill: "skill_1", target: null }, { type: "equipment", id: "second", skill: "skill_2", target: null }] });
    renderWithTheme(<Editor initial={initial} onChange={onChange} />);
    expect(screen.getByRole("button", { name: /特殊设置.*暴击/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "添加从者1宝具" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "下移行动 1" }));
    expect(onChange.mock.lastCall![0]).toMatchObject({ attackMode: "critical", criticalStrategy: initial.criticalStrategy });
    expect((onChange.mock.lastCall![0] as BattleTurn).preparationActions.map(action => action.id)).toEqual(["second", "first"]);
    await user.click(screen.getByRole("button", { name: /特殊设置/ }));
    expect(screen.getByRole("button", { name: "暴击模式" })).toHaveAttribute("aria-pressed", "true");
  });

  it("opens a single skill action inline without losing its saved selection on cancel", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    renderWithTheme(<Editor initial={turn({ preparationActions: [{ type: "servant", id: "selected", servant: "servant_1", servantMemberId: "member-1", skill: "skill_2", skillFormId: 2550, target: "servant_3", targetMemberId: "member-3", targetIsSupport: true }] })} onChange={onChange} />);
    const row = screen.getByRole("button", { name: "编辑行动 1" }).closest(".battle-action-row")!;
    await user.click(within(row as HTMLElement).getByRole("button", { name: "编辑行动 1" }));
    expect(row.nextElementSibling).toHaveClass("command-inline-draft");
    await user.keyboard("{Escape}");
    expect(onChange).not.toHaveBeenCalled();
  });
});
