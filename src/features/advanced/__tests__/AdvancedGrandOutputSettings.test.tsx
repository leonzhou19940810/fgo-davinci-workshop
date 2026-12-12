import { describe, expect, it, vi } from "vitest";
import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { GrandOutputSettings } from "../AdvancedGrandOutputSettings";
import { normalizeGrandServants } from "../advancedCommandModel";
import type { Servant } from "../../../types/servant";

describe("compact GrandOutputSettings", () => {
  it("updates the inline priority while preserving member identity and the other role", async () => {
    const servant: Servant = { id: 1, variantKey: "1", name_cn: "甲", name_jp: "甲", name_en: "A", class: "saber", rarity: 5 };
    const main = { memberId: "owned", slotIndex: 0, servantId: 1, isSupport: false, role: "main", npCard: "auto" as const, priority: "damage" as const };
    const deputy = { ...main, memberId: "support", slotIndex: 1, isSupport: true, role: "deputy" };
    const onChange = vi.fn();
    renderWithTheme(<GrandOutputSettings compact
      partyMembers={[{ memberId: "owned", servant, isSupport: false }, { memberId: "support", servant, isSupport: true }]}
      grandServants={[main, deputy]} faces={{}} onChange={onChange} />);

    const user = userEvent.setup();
    await user.click(screen.getByRole("combobox", { name: "主冠位出卡策略" }));
    await user.click(screen.getByRole("option", { name: "NP 优先" }));
    expect(onChange).toHaveBeenCalledWith([{ ...main, priority: "np" }, deputy]);
  });
  it("retains automatic binding through normalization and clears it only for the explicitly edited role", async () => {
    const servant: Servant = { id: 1, variantKey: "1", name_cn: "甲", name_jp: "甲", name_en: "A", class: "saber", rarity: 5 };
    const main = { memberId: "owned", slotIndex: 0, servantId: 1, isSupport: false, role: "main", npCard: "auto" as const, priority: "damage" as const, formationLinked: true };
    const deputy = { ...main, memberId: "support", slotIndex: 1, isSupport: true, role: "deputy", formationLinked: false };
    expect(normalizeGrandServants([main, deputy])[0]).toEqual(main);
    expect(normalizeGrandServants([main, deputy])[1]).not.toHaveProperty("formationLinked");
    const onChange = vi.fn();
    renderWithTheme(<GrandOutputSettings compact partyMembers={[{ memberId: "owned", servant, isSupport: false }, { memberId: "support", servant, isSupport: true }]}
      grandServants={[main, deputy]} faces={{}} onChange={onChange} />);
    const user = userEvent.setup();
    await user.click(screen.getByRole("combobox", { name: "副冠位宝具颜色" }));
    await user.click(screen.getByRole("option", { name: "蓝卡" }));
    expect(onChange.mock.lastCall![0][0]).toEqual(main);
    expect(onChange.mock.lastCall![0][1]).toMatchObject({ memberId: "support", role: "deputy", npCard: "arts" });
    expect(onChange.mock.lastCall![0][1]).not.toHaveProperty("formationLinked");
    await user.click(screen.getByRole("combobox", { name: "主冠位出卡策略" }));
    await user.click(screen.getByRole("option", { name: "NP 优先" }));
    expect(onChange.mock.lastCall![0][0]).toMatchObject({ memberId: "owned", role: "main", priority: "np" });
    expect(onChange.mock.lastCall![0][0]).not.toHaveProperty("formationLinked");
  });

  it("clears the automatic marker for both roles when explicitly swapping the primary output", async () => {
    const servant: Servant = { id: 1, variantKey: "1", name_cn: "甲", name_jp: "甲", name_en: "A", class: "saber", rarity: 5 };
    const main = { memberId: "owned", slotIndex: 0, servantId: 1, isSupport: false, role: "main", npCard: "auto" as const, priority: "damage" as const, formationLinked: true };
    const deputy = { ...main, memberId: "support", slotIndex: 1, isSupport: true, role: "deputy" };
    const onChange = vi.fn();
    renderWithTheme(<GrandOutputSettings compact partyMembers={[{ memberId: "owned", servant, isSupport: false }, { memberId: "support", servant, isSupport: true }]}
      grandServants={[main, deputy]} faces={{}} onChange={onChange} />);
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "副冠位：甲" }));
    await user.click(screen.getByRole("button", { name: "设为主" }));
    expect(onChange.mock.lastCall![0]).toEqual([
      expect.objectContaining({ memberId: "support", role: "main", isSupport: true }),
      expect.objectContaining({ memberId: "owned", role: "deputy", isSupport: false }),
    ]);
    for (const config of onChange.mock.lastCall![0]) expect(config).not.toHaveProperty("formationLinked");
  });

  it("clears the inherited marker when explicitly replacing owned main with the same-ID support member", async () => {
    const servant: Servant = { id: 1, variantKey: "1", name_cn: "甲", name_jp: "甲", name_en: "A", class: "saber", rarity: 5 };
    const main = { memberId: "owned", slotIndex: 0, servantId: 1, isSupport: false, role: "main", npCard: "auto" as const, priority: "damage" as const, formationLinked: true };
    const onChange = vi.fn();
    renderWithTheme(<GrandOutputSettings compact partyMembers={[{ memberId: "owned", servant, isSupport: false }, { memberId: "support", servant, isSupport: true }]}
      grandServants={[main]} faces={{}} onChange={onChange} />);
    const user = userEvent.setup();
    await user.click(screen.getAllByRole("button", { name: "更换" })[0]);
    const dialog = screen.getByRole("dialog", { name: "更换冠位从者" });
    await user.click(within(dialog).getAllByRole("button", { name: "甲" })[1]);
    await user.click(within(dialog).getByRole("button", { name: "确认更换" }));
    expect(onChange).toHaveBeenCalledWith([{ memberId: "support", slotIndex: 1, servantId: 1, isSupport: true, role: "main", npCard: "auto", priority: "damage" }]);
  });

});
