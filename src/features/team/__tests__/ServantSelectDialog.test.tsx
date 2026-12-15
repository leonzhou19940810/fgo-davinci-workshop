import { describe,expect,it,vi } from "vitest";

import { screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";




import { setup } from "./helpers/ServantSelectDialogFixtures";


import { FIXTURE } from "./helpers/ServantSelectDialogFixtures";
describe("ServantSelectDialog", () => {


  it("offers any servant only when the support action is available", async () => {
    const user = userEvent.setup();
    const regular = setup();
    expect(screen.queryByRole("button", { name: "从者不限" })).not.toBeInTheDocument();
    regular.unmount();

    const onSelectAnySupport = vi.fn().mockResolvedValue(undefined);
    const { onSelect, onOpenChange } = setup({ onSelectAnySupport });
    await user.type(screen.getByPlaceholderText("搜索从者名称..."), "找不到的从者");
    await user.click(screen.getByRole("button", { name: "从者不限" }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(onSelectAnySupport).toHaveBeenCalledTimes(1);
    expect(onSelect).not.toHaveBeenCalled();
    expect(screen.getByPlaceholderText("搜索从者名称...")).toHaveValue("");
  });



  it("keeps the picker open and permits retry if selecting any support fails", async () => {
    const user = userEvent.setup();
    const onSelectAnySupport = vi.fn().mockRejectedValueOnce(new Error("保存失败")).mockResolvedValueOnce(undefined);
    const { onOpenChange } = setup({ onSelectAnySupport });
    await user.click(screen.getByRole("button", { name: "从者不限" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("设置从者不限失败：保存失败");
    expect(onOpenChange).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "从者不限" }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(onSelectAnySupport).toHaveBeenCalledTimes(2);
  });



  it("filters by Chinese name (case-insensitive substring)", async () => {
    const user = userEvent.setup();
    setup();

    expect(screen.getByText("梅林")).toBeInTheDocument();
    expect(screen.getByText("斯卡哈")).toBeInTheDocument();

    await user.type(
      screen.getByPlaceholderText("搜索从者名称..."),
      "梅"
    );
    expect(screen.getByText("梅林")).toBeInTheDocument();
    expect(screen.queryByText("斯卡哈")).not.toBeInTheDocument();
  });



  it("filters and displays by server Chinese name when present", async () => {
    const user = userEvent.setup();
    setup({
      servants: [
        {
          id: 1,
          variantKey: "1",
          name_cn: "旧中文名",
          name_cn_server: "国服中文名",
          name_jp: "サーヴァント",
          name_en: "Servant",
          class: "Shielder",
          rarity: 4,
          noblePhantasmName: "宝具",
        },
      ],
    });

    expect(screen.getByText("国服中文名")).toBeInTheDocument();
    await user.type(screen.getByPlaceholderText("搜索从者名称..."), "国服");
    expect(screen.getByText("国服中文名")).toBeInTheDocument();
  });



  it("filters by overwrite servant aliases while displaying the formal name", async () => {
    const user = userEvent.setup();
    setup({
      servants: [
        {
          id: 244,
          variantKey: "244",
          name_cn: "吉娜可·加里吉利",
          name_jp: "ジナコ＝カリギリ",
          name_en: "Jinako Carigiri",
          overWriteServantNames: [
            {
              ids: [1],
              nameCn: "伟大的石像神",
              nameJp: "大いなる石像神",
            },
          ],
          class: "Moon Cancer",
          rarity: 5,
          noblePhantasmName: "肉弹啊，明天再开始努力吧",
        },
        ...FIXTURE,
      ],
    });

    await user.type(screen.getByPlaceholderText("搜索从者名称..."), "石像神");
    expect(screen.getByText("吉娜可·加里吉利")).toBeInTheDocument();
    expect(screen.queryByText("伟大的石像神")).not.toBeInTheDocument();

    await user.clear(screen.getByPlaceholderText("搜索从者名称..."));
    await user.type(screen.getByPlaceholderText("搜索从者名称..."), "大いなる");
    expect(screen.getByText("吉娜可·加里吉利")).toBeInTheDocument();
  });



  it("filters by English name (case-insensitive)", async () => {
    const user = userEvent.setup();
    setup();
    await user.type(
      screen.getByPlaceholderText("搜索从者名称..."),
      "scath"
    );
    expect(screen.getByText("斯卡哈")).toBeInTheDocument();
    expect(screen.queryByText("梅林")).not.toBeInTheDocument();
  });



  it("filters by class icon and rarity", async () => {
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
          noblePhantasmName: "流星一条",
        },
      ],
    });

    await user.click(screen.getByRole("button", { name: "弓阶" }));
    await user.click(screen.getByRole("button", { name: "★1" }));
    expect(screen.getByText("阿拉什")).toBeInTheDocument();
    expect(screen.queryByText("梅林")).not.toBeInTheDocument();
  });



  it("layers silver and gold class icons and updates the selected state", async () => {
    const user = userEvent.setup();
    setup();

    const allClasses = screen.getByRole("button", { name: "全部职阶" });
    const caster = screen.getByRole("button", { name: "术阶" });
    expect(
      caster.querySelector(".servant-class-filter-icon.silver")
    ).toHaveAttribute(
      "src",
      expect.stringContaining("silver_caster.png")
    );
    expect(
      caster.querySelector(".servant-class-filter-icon.gold")
    ).toHaveAttribute(
      "src",
      expect.stringContaining("gold_caster.png")
    );

    await user.click(caster);

    expect(allClasses).toHaveAttribute("aria-pressed", "false");
    expect(caster).toHaveAttribute("aria-pressed", "true");
  });



  it("groups playable Beast variants under the Beast icon", async () => {
    const user = userEvent.setup();
    setup({
      servants: [
        {
          id: 377,
          variantKey: "377",
          name_cn: "所多玛之兽／德拉科",
          name_jp: "ソドムズビースト／ドラコー",
          name_en: "Sodom's Beast/Draco",
          class: "Beast",
          rarity: 5,
        },
        {
          id: 417,
          variantKey: "417",
          name_cn: "埃列什基伽勒",
          name_jp: "エレシュキガル",
          name_en: "Ereshkigal",
          class: "BeastEresh",
          rarity: 5,
        },
        FIXTURE[0],
      ],
    });

    await user.click(screen.getByRole("button", { name: "兽阶" }));
    expect(screen.getByText("所多玛之兽／德拉科")).toBeInTheDocument();
    expect(screen.getByText("埃列什基伽勒")).toBeInTheDocument();
    expect(screen.queryByText("阿尔托莉雅·卡斯特")).not.toBeInTheDocument();
  });



  it("uses the Extra1 grouped filter for Grand projects", () => {
    setup({
      defaultClassFilter: "Extra1",
      servants: [
        {
          id: 1,
          variantKey: "1",
          name_cn: "玛修",
          name_jp: "マシュ",
          name_en: "Mash",
          class: "Shielder",
          rarity: 4,
        },
        {
          id: 2,
          variantKey: "2",
          name_cn: "贞德",
          name_jp: "ジャンヌ",
          name_en: "Jeanne",
          class: "Ruler",
          rarity: 5,
        },
        {
          id: 3,
          variantKey: "3",
          name_cn: "阿比盖尔",
          name_jp: "アビゲイル",
          name_en: "Abigail",
          class: "Foreigner",
          rarity: 5,
        },
      ],
    });

    expect(screen.getByRole("button", { name: "Extra1" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("玛修")).toBeInTheDocument();
    expect(screen.getByText("贞德")).toBeInTheDocument();
    expect(screen.queryByText("阿比盖尔")).not.toBeInTheDocument();
  });



  it("overlays the rarity on the servant face", () => {
    setup();

    const option = screen.getByText("梅林").closest('[role="option"]');
    const face = option?.querySelector(".servant-face-frame");
    const rarity = within(option as HTMLElement).getByLabelText("稀有度 5 星");

    expect(face).toContainElement(rarity);
    expect(rarity).toHaveTextContent("★★★★★");
    expect(
      screen.getByText("梅林").parentElement
    ).not.toContainElement(rarity);
  });



  it("requests each variant face by its max variant id", async () => {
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

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("get_servant_face_path", {
        servantId: 1,
        faceId: 800170,
        variantKey: "1:1",
      });
      expect(invoke).toHaveBeenCalledWith("get_servant_face_path", {
        servantId: 1,
        faceId: 800151,
        variantKey: "1:2",
      });
    });
  });



  it("hides servants whose ids appear in disabledIds", () => {
    setup({ disabledIds: [150] });
    expect(screen.queryByText("梅林")).not.toBeInTheDocument();
    // Other servants are still visible.
    expect(screen.getByText("阿尔托莉雅·卡斯特")).toBeInTheDocument();
    expect(screen.getByText("斯卡哈")).toBeInTheDocument();
  });



  it("invokes onSelect and closes the dialog on row click", async () => {
    const user = userEvent.setup();
    const { onSelect, onOpenChange } = setup();
    await user.click(screen.getByText("梅林"));
    expect(onSelect).toHaveBeenCalledWith(
      expect.objectContaining({ id: 150, name_cn: "梅林" })
    );
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });



  it("shows the empty-state when nothing matches", async () => {
    const user = userEvent.setup();
    setup();
    await user.type(
      screen.getByPlaceholderText("搜索从者名称..."),
      "no-such-servant-zzzz"
    );
    expect(
      screen.getByText("未找到匹配的从者")
    ).toBeInTheDocument();
  });
});
it.each(["light", "dark"] as const)("shows stacked and individual bond bonuses in %s mode", async appearance => {
  const user = userEvent.setup();
  const items = [
    { ceId: 2052, name: "检查报告", borrowed: false },
    { ceId: 910, name: "午茶时光", borrowed: true },
  ];
  setup({ appearance, bondEquipment: items.map(item => ({ ...item, key: String(item.ceId), id: item.ceId })) });
  const toggle = screen.getByRole("switch", { name: "羁绊点数加成礼装推荐" });
  await screen.findByText("梅林");
  const matched = items.map(item => ({ ...item, percent: 20, flat: 0 }));
  vi.mocked(invoke).mockResolvedValueOnce({ summary: "整队", warnings: [], bonusesByServant: {
    150: { totalPercent: 40, totalFlat: 0, matched },
    215: { totalPercent: 40, totalFlat: 50, matched },
    284: { totalPercent: 0, totalFlat: 50, matched },
  } });
  await user.click(toggle);
  expect(await screen.findByText("+40%")).toBeVisible();
  expect(screen.getByText("+50")).toBeVisible();
  expect(screen.getByText("+40% +50")).toBeVisible();
  expect(screen.getAllByRole("option")[0]).toHaveTextContent("斯卡哈");
  expect(screen.getByRole("combobox", { name: "推荐依据的礼装" })).toHaveTextContent("整队礼装叠加（全部 2 张）");
  expect(invoke).toHaveBeenCalledWith("get_team_bond_bonuses", { items });
  await user.hover(screen.getByText("+40%"));
  expect(await screen.findByRole("tooltip")).toHaveTextContent("检查报告 +20% · 助战 午茶时光 +20%");
  await user.click(screen.getByRole("combobox", { name: "推荐依据的礼装" }));
  vi.mocked(invoke).mockResolvedValueOnce({ summary: "单张", warnings: [], bonusesByServant: {
    150: { totalPercent: 20, totalFlat: 0, matched: matched.slice(0, 1) },
  } });
  await user.click(screen.getByRole("option", { name: "检查报告" }));
  expect(await screen.findByText("+20%")).toBeVisible();
  expect(invoke).toHaveBeenCalledWith("get_team_bond_bonuses", { items: [items[0]] });
  await user.click(toggle);
  expect(screen.queryByText("+20%")).toBeNull();
  expect(screen.getAllByRole("option")[0]).toHaveTextContent("阿尔托莉雅");
});
