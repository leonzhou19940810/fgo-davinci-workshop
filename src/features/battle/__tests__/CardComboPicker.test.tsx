import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { BattleSceneBlock } from "../BattleSceneBlock";
import { commandTimeline } from "../commandTimelineSummary";
import type { BattleTurn } from "../../../types/command";
import type { PartyMember } from "../../team/partyServants";

const members: PartyMember[] = [1, 2, 3].map(id => ({
  memberId: `member-${id}`, isSupport: false,
  servant: { id, variantKey: String(id), name_cn: `从者${id}`, name_jp: "", name_en: "", class: "saber", rarity: 5 },
}));
const turn = (patch: Partial<BattleTurn> = {}): BattleTurn => ({
  id: "turn", preparationActions: [], servantActions: [], equipmentActions: [], commandSpellActions: [], attackMode: "normal",
  attackPriority: [{ id: "one", card: "servant_1_np", memberId: "member-1", servantId: 1 }, { id: "two", card: null }, { id: "three", card: null }], ...patch,
});

function Editor({ initial, quickMode = true, onChange }: { initial: BattleTurn; quickMode?: boolean; onChange: (value: BattleTurn) => void }) {
  const [value, setValue] = useState(initial);
  return <BattleSceneBlock quickMode={quickMode} skillEditorLayout="simple" scene={value} partyMembers={members}
    partyServants={members.map(member => member.servant)} turnAttackModesEnabled onChange={next => { onChange(next); setValue(next); }} />;
}

describe("card combo picker", () => {
  it.each([true, false])("sets and clears a combo without touching the configured cards (quick: %s)", async quickMode => {
    const user = userEvent.setup(); const onChange = vi.fn(); const initial = turn();
    renderWithTheme(<Editor initial={initial} quickMode={quickMode} onChange={onChange} />);
    const group = within(await screen.findByRole("group", { name: "出卡打法" }));
    expect(group.getByRole("button", { name: "按顺序" })).toHaveAttribute("aria-pressed", "true");
    for (const [label, cardCombo] of [["同从者三连", "sameServant"], ["同色连携", "sameColor"], ["暴击优先", "critical"], ["按顺序", null]] as const) {
      await user.click(group.getByRole("button", { name: label }));
      expect(onChange.mock.lastCall![0]).toMatchObject({ cardCombo, attackMode: "normal", attackPriority: initial.attackPriority });
      expect(group.getByRole("button", { name: label })).toHaveAttribute("aria-pressed", "true");
    }
  });

  it("explains only the critical combo", async () => {
    const user = userEvent.setup();
    renderWithTheme(<Editor initial={turn()} onChange={vi.fn()} />);
    const group = within(await screen.findByRole("group", { name: "出卡打法" }));
    for (const label of ["同从者三连", "同色连携"]) {
      await user.click(group.getByRole("button", { name: label }));
      expect(document.querySelector(".card-combo-hint")).not.toBeInTheDocument();
    }
    await user.click(group.getByRole("button", { name: "暴击优先" }));
    expect(screen.getByText(/其余自动选暴击率最高的卡/)).toBeInTheDocument();
  });

  it("is hidden while another attack mode decides the cards", () => {
    renderWithTheme(<Editor initial={turn({ attackMode: "critical", cardCombo: "sameColor" })} onChange={vi.fn()} />);
    expect(screen.queryByRole("group", { name: "出卡打法" })).not.toBeInTheDocument();
  });

  it("names the combo in the battle timeline", () => {
    const summary = (patch: Partial<BattleTurn>) => commandTimeline([{ id: "wave", turns: [turn(patch)] }], members)[0].turns[0].summary;
    expect(summary({ cardCombo: "sameServant" })).toEqual(["出卡打法 · 同从者三连", expect.stringContaining("宝具")]);
    expect(summary({})).toHaveLength(1);
  });
});
