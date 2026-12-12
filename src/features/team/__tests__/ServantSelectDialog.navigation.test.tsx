import { describe,expect,it,vi } from "vitest";

import { screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";



import type { Servant } from "../../../types/servant";

import { setup } from "./helpers/ServantSelectDialogFixtures";


import { FIXTURE } from "./helpers/ServantSelectDialogFixtures";
describe("ServantSelectDialog", () => {



  it("renders the dialog title and search field", () => {
    setup();
    expect(screen.getByText("选择从者")).toBeInTheDocument();
    expect(
      screen.getByPlaceholderText("搜索从者名称...")
    ).toBeInTheDocument();
  });



  it("renders all plus five rarity buttons on the right", async () => {
    const user = userEvent.setup();
    setup({
      servants: [
        ...FIXTURE,
        {
          id: 16,
          variantKey: "16",
          name_cn: "阿拉什",
          name_jp: "アーラシュ",
          name_en: "Arash",
          class: "Archer",
          rarity: 1,
        },
      ],
    });

    const rarityGroup = screen.getByRole("group", { name: "稀有度筛选" });
    expect(within(rarityGroup).getAllByRole("button")).toHaveLength(6);
    expect(
      within(rarityGroup).getByRole("button", { name: "全部稀有度" })
    ).toHaveAttribute("aria-pressed", "true");
    expect(
      within(rarityGroup).queryByRole("button", { name: "★0" })
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("combobox", { name: "稀有度筛选" })
    ).not.toBeInTheDocument();

    await user.click(within(rarityGroup).getByRole("button", { name: "★1" }));
    expect(screen.getByText("阿拉什")).toBeInTheDocument();
    expect(screen.queryByText("梅林")).not.toBeInTheDocument();
    await user.click(
      within(rarityGroup).getByRole("button", { name: "全部稀有度" })
    );
    expect(screen.getByText("梅林")).toBeInTheDocument();
  });



  it("renders available classes as a flat icon group", () => {
    setup();

    expect(screen.getByRole("group", { name: "职阶筛选" })).toBeInTheDocument();
    const allClasses = screen.getByRole("button", { name: "全部职阶" });
    expect(allClasses).toHaveAttribute(
      "aria-pressed",
      "true"
    );
    expect(
      allClasses.querySelector(".servant-class-filter-icon.gold")
    ).toHaveAttribute(
      "src",
      expect.stringContaining("gold_all.png")
    );
    expect(screen.getByRole("button", { name: "术阶" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "枪阶" })).toBeInTheDocument();
    expect(
      screen.queryByRole("combobox", { name: "职阶筛选" })
    ).not.toBeInTheDocument();
  });



  it("renders noble phantasm names in the second row", () => {
    setup();
    expect(screen.getByText("永久关闭的理想乡")).toBeInTheDocument();
  });



  it("renders the class icon before the servant name with rarity-based color", () => {
    setup({
      servants: [
        FIXTURE[0],
        {
          id: 16,
          variantKey: "16",
          name_cn: "阿拉什",
          name_jp: "アーラシュ",
          name_en: "Arash",
          class: "Archer",
          rarity: 1,
          noblePhantasmName: "流星一条",
        },
      ],
    });

    const goldOption = screen.getByText("阿尔托莉雅·卡斯特").closest('[role="option"]');
    const goldIcon = within(goldOption as HTMLElement).getByRole("img", {
      name: "术阶",
    });
    expect(goldIcon).toHaveAttribute(
      "src",
      expect.stringContaining("gold_caster.png")
    );
    expect(
      goldIcon.compareDocumentPosition(screen.getByText("阿尔托莉雅·卡斯特")) &
        Node.DOCUMENT_POSITION_FOLLOWING
    ).toBeTruthy();

    const silverOption = screen.getByText("阿拉什").closest('[role="option"]');
    expect(
      within(silverOption as HTMLElement).getByRole("img", { name: "弓阶" })
    ).toHaveAttribute("src", expect.stringContaining("silver_archer.png"));
    expect(goldOption?.querySelector(".servant-class-badge")).toBeNull();
  });



  it("renders multiple variants for the same servant id", () => {
    setup({
      servants: [
        {
          id: 1,
          variantKey: "1:1",
          faceId: 800170,
          name_cn: "玛修",
          name_jp: "マシュ",
          name_en: "Mash",
          class: "Shielder",
          rarity: 4,
          noblePhantasmName: "已然遥远的理想之城",
        },
        {
          id: 1,
          variantKey: "1:2",
          faceId: 800151,
          name_cn: "玛修",
          name_jp: "マシュ",
          name_en: "Mash",
          class: "Shielder",
          rarity: 4,
          noblePhantasmName: "依然存在的梦想之城",
        },
      ],
    });

    expect(screen.getAllByText("玛修")).toHaveLength(2);
    expect(screen.getByText("已然遥远的理想之城")).toBeInTheDocument();
    expect(screen.getByText("依然存在的梦想之城")).toBeInTheDocument();
  });



  it("virtualizes large lists and only resolves visible faces", async () => {
    const servants: Servant[] = Array.from({ length: 120 }, (_, i) => ({
      id: i + 1,
      variantKey: String(i + 1),
      name_cn: `从者 ${i + 1}`,
      name_jp: `サーヴァント ${i + 1}`,
      name_en: `Servant ${i + 1}`,
      class: "Caster",
      rarity: 5,
      noblePhantasmName: `宝具 ${i + 1}`,
    }));

    setup({ servants });

    const options = screen.queryAllByRole("option");
    expect(options.length).toBeGreaterThan(0);
    expect(options.length).toBeLessThan(40);

    await waitFor(() => {
      const faceCalls = vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "get_servant_face_path");
      expect(faceCalls.length).toBeGreaterThan(0);
      expect(faceCalls.length).toBeLessThan(40);
    });
  });



  it("supports keyboard selection (ArrowDown + Enter)", async () => {
    const user = userEvent.setup();
    const { onSelect } = setup();
    await user.click(
      screen.getByPlaceholderText("搜索从者名称...")
    );
    await user.keyboard("{ArrowDown}{Enter}");
    // activeIndex starts at 0; ArrowDown takes it to index 1 (梅林).
    expect(onSelect).toHaveBeenCalledWith(
      expect.objectContaining({ id: 150, name_cn: "梅林" })
    );
  });
});
