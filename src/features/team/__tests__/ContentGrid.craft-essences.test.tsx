import { describe,expect,it,vi } from "vitest";

import { fireEvent,screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { type SlotItem } from "../ContentGrid";




import type { CraftEssence } from "../../../types/craftEssence";
import type { Project } from "../../../types/project";

import { useCraftEssencePickerData } from "../useCraftEssencePickerData";

import { ContentGrid } from "./helpers/ContentGridHarness";

import { SERVANTS } from "./helpers/ContentGridFixtures";

import { CES } from "./helpers/ContentGridFixtures";

import { buildSlots } from "./helpers/ContentGridFixtures";

import { PROJECT } from "./helpers/ContentGridFixtures";

import { MASH } from "./helpers/ContentGridFixtures";

import { ALTRIA_CASTER } from "./helpers/ContentGridFixtures";



vi.mock("../useCraftEssencePickerData", () => ({
  useCraftEssencePickerData: vi.fn((catalog: CraftEssence[], grandBondOnly: boolean, servantId: number | null) => ({
    craftEssences: grandBondOnly ? servantId == null ? [] : catalog.slice(1, 2) : catalog,
    recommendedIds: catalog.map((ce) => ce.id),
    bonusDetails: {}, emptyReason: grandBondOnly && servantId == null ? "请先选择冠位从者" : null,
    loading: false, error: null,
  })),
}));
describe("ContentGrid", () => {

  it("keeps empty owned slots as one servant picker and exposes the support CE picker", () => {
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    // Empty owned slots use a single picker; support filters retain a CE picker.
    const placeholders = screen.getAllByLabelText("选择礼装");
    expect(placeholders).toHaveLength(1);

    // The 5 party servant slots show "选择从者"; the support slot shows
    // its dedicated "从者不限" affordance instead, so we expect 5 picks of
    // the party label.
    const servantPlaceholders = screen.getAllByText("选择从者");
    expect(servantPlaceholders).toHaveLength(5);
    expect(screen.getByText("从者不限")).toBeVisible();
  });


  it("opens the CE picker dialog when an empty CE plate is clicked", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    // Click the first empty CE plate (located via its aria-label).
    const placeholder = screen.getAllByLabelText("选择礼装")[0];
    await user.click(placeholder);

    const dialog = await screen.findByRole("dialog");
    expect(dialog).toBeInTheDocument();
    expect(within(dialog).getByText("选择礼装")).toBeInTheDocument();
  });


  it("falls back to the CE name in the scrim when the card art is missing", () => {
    // The setup mock returns null for `get_craft_essence_card_path`,
    // so a pinned CE renders the fallback scrim instead of an
    // `<img>` — the scrim shows the CE name as text.
    const slots = buildSlots();
    slots[0] = { ...slots[0], craftEssence: CES[0] };
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.getByText("Kaleidoscope")).toBeInTheDocument();
    // Filled plate is labelled with the CE name (not "选择礼装").
    expect(screen.getByLabelText("礼装：Kaleidoscope")).toBeInTheDocument();
    // Five remaining CE slots still show the empty placeholder.
    expect(screen.getAllByLabelText("选择礼装")).toHaveLength(1);
    // Filled plates expose a clear button (Cross2Icon
    // `aria-label="清除礼装"`).
    expect(screen.getByLabelText("清除礼装")).toBeInTheDocument();
  });


  it("renders the CE card <img> when the resolver returns a path", async () => {
    // Override the default "no card on disk" stub so CE #1 resolves
    // to a real on-disk path. `convertFileSrc` (mocked to return
    // `asset://...`) wraps it for use as `<img src>`.
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_craft_essence_card_path") {
        const { craftEssenceId } = (args ?? {}) as { craftEssenceId?: number };
        return craftEssenceId === 1
          ? "/abs/src-tauri/assets/ces/1/card_ce.png"
          : null;
      }
      return null;
    });

    const slots = buildSlots();
    slots[0] = { ...slots[0], craftEssence: CES[0] };

    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    const img = await screen.findByAltText("Kaleidoscope");
    expect(img.tagName).toBe("IMG");
    expect(img.getAttribute("src")).toBe(
      "asset:///abs/src-tauri/assets/ces/1/card_ce.png"
    );
  });


  it("clearing a pinned CE calls onSlotsChange with the slot's CE nulled", async () => {
    const user = userEvent.setup();
    const onSlotsChange = vi.fn();
    const slots = buildSlots();
    slots[0] = { ...slots[0], craftEssence: CES[0] };

    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={onSlotsChange}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    await user.click(screen.getByLabelText("清除礼装"));

    expect(onSlotsChange).toHaveBeenCalledTimes(1);
    const next = onSlotsChange.mock.calls[0][0] as SlotItem[];
    expect(next[0].craftEssence).toBeNull();
    // Other slots untouched.
    for (let i = 1; i < next.length; i++) {
      expect(next[i].craftEssence).toBeNull();
    }
  });


  it("adds another support CE from the external plus button without a multi-select toggle", async () => {
    const user = userEvent.setup();
    const onSlotsChange = vi.fn();
    const slots = buildSlots();
    slots[2] = { ...slots[2], craftEssence: CES[0], craftEssences: [CES[0]] };
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={onSlotsChange}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    await user.click(screen.getByLabelText("新增礼装"));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).queryByText("多选礼装")).not.toBeInTheDocument();
    expect(
      within(dialog).getByRole("option", { name: "#1 Kaleidoscope" })
    ).toBeDisabled();
    await user.click(within(dialog).getByText("Black Grail"));

    const lastCall = onSlotsChange.mock.calls[onSlotsChange.mock.calls.length - 1];
    const next = lastCall[0] as SlotItem[];
    expect(next[2]).toMatchObject({
      craftEssence: CES[0],
      craftEssences: CES,
      craftEssenceMultiSelect: true,
    });
  });


  it("opens the management page from a configured CE and supports delete and replace", async () => {
    const user = userEvent.setup();
    const onSlotsChange = vi.fn();
    const thirdCe: CraftEssence = {
      id: 3,
      rarity: 4,
      category: "normal",
      name: "Imaginary Element",
    };
    const slots = buildSlots();
    slots[2] = {
      ...slots[2],
      craftEssence: CES[0],
      craftEssences: CES,
      craftEssenceMultiSelect: true,
    };
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={[...CES, thirdCe]}
        slots={slots}
        onSlotsChange={onSlotsChange}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    await user.click(screen.getByLabelText("礼装：Kaleidoscope等 2 张"));
    const manageDialog = await screen.findByRole("dialog", { name: "管理礼装" });
    expect(within(manageDialog).getByText("2/10")).toBeInTheDocument();
    expect(
      within(manageDialog).getByRole("button", { name: "删除礼装 Kaleidoscope" })
    ).toBeInTheDocument();
    expect(
      within(manageDialog).getByRole("button", { name: "添加礼装" })
    ).toBeInTheDocument();

    await user.click(
      within(manageDialog).getByRole("button", { name: "更改礼装 Black Grail" })
    );
    const picker = await screen.findByRole("dialog", { name: "选择礼装" });
    await user.click(within(picker).getByText("Imaginary Element"));
    const replaceCall = onSlotsChange.mock.calls[onSlotsChange.mock.calls.length - 1];
    const replaced = replaceCall[0] as SlotItem[];
    expect(replaced[2].craftEssences).toEqual([CES[0], thirdCe]);
  });


  it("hides the management add row after reaching the CE selection limit", async () => {
    const user = userEvent.setup();
    const selectedCraftEssences = Array.from({ length: 10 }, (_, index) => ({
      id: index + 1,
      rarity: 5,
      category: "normal" as const,
      name: `CE ${index + 1}`,
    }));
    const slots = buildSlots();
    slots[2] = {
      ...slots[2],
      craftEssence: selectedCraftEssences[0],
      craftEssences: selectedCraftEssences,
      craftEssenceMultiSelect: true,
    };
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={selectedCraftEssences}
        slots={slots}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    await user.click(screen.getByLabelText("礼装：CE 1等 10 张"));
    const manageDialog = await screen.findByRole("dialog", { name: "管理礼装" });

    expect(within(manageDialog).getByText("10/10")).toBeInTheDocument();
    expect(
      within(manageDialog).queryByRole("button", { name: "添加礼装" })
    ).not.toBeInTheDocument();
  });


  it("renders selected support CEs as a stack and confirms before clearing all", async () => {
    const user = userEvent.setup();
    const onSlotsChange = vi.fn();
    const slots = buildSlots();
    slots[2] = {
      ...slots[2],
      craftEssence: CES[0],
      craftEssences: CES,
      craftEssenceMultiSelect: true,
    };
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={onSlotsChange}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.getByLabelText("礼装：Kaleidoscope等 2 张")).toBeInTheDocument();
    expect(screen.getByText("2", { selector: ".ce-overlay-count" })).toBeInTheDocument();
    await user.click(screen.getByLabelText("清除全部礼装"));

    expect(onSlotsChange).not.toHaveBeenCalled();
    expect(screen.getByText("确认清空礼装")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "删除全部" }));

    const next = onSlotsChange.mock.calls[0][0] as SlotItem[];
    expect(next[2]).toMatchObject({
      craftEssence: null,
      craftEssences: [],
      craftEssenceMultiSelect: false,
    });
  });


  it("renders a placeholder card with the servant name when the resolver returns null", async () => {
    // Default mock from setup.ts already returns null for
    // `get_servant_portrait_path`, so a servant without an on-disk
    // portrait should fall back to the placeholder card.
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: ALTRIA_CASTER };

    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    // No <img> for this servant, but the placeholder shows the name.
    expect(screen.queryByAltText("阿尔托莉雅·卡斯特")).not.toBeInTheDocument();
    expect(screen.getByText("阿尔托莉雅·卡斯特")).toBeInTheDocument();
  });


  it.each([false, true])("unpins support through its dedicated action and keeps CE controls (grand=%s)", async (supportGrandMode) => {
    const user = userEvent.setup();
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH };
    slots[2] = { ...slots[2], craftEssence: CES[0] };
    const onClearSupportServant = vi.fn().mockResolvedValue(undefined);
    const onUpdateActiveProject = vi.fn();
    const onSlotsChange = vi.fn();
    const project: Project = {
      ...PROJECT, supportServantId: MASH.id, supportServantVariantKey: MASH.variantKey,
      supportGrandMode, supportGrandCraftEssenceIds: [1, 2, 1],
    };
    const props = { servants: SERVANTS, craftEssences: CES, slots, onSlotsChange, onUpdateActiveProject, onClearSupportServant };
    const view = renderWithTheme(<ContentGrid {...props} activeProject={project} />);
    let supportCard = view.container.querySelector(".slot-card.is-support") as HTMLElement;
    await user.click(within(supportCard).getByText("玛修"));
    await user.click(within(await screen.findByRole("dialog", { name: "选择从者" })).getByRole("button", { name: "从者不限" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "选择从者" })).not.toBeInTheDocument());
    expect(onClearSupportServant).toHaveBeenCalledWith(PROJECT.id);
    expect(onUpdateActiveProject).not.toHaveBeenCalled();
    expect(onSlotsChange).not.toHaveBeenCalled();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === "delete_slot_servant")).toBe(false);

    view.rerender(<ContentGrid {...props} activeProject={{ ...project, supportServantId: null, supportServantVariantKey: null }} />);
    supportCard = view.container.querySelector(".slot-card.is-support") as HTMLElement;
    expect(within(supportCard).getByText("从者不限")).toBeVisible();
    expect(screen.getByText("玛修")).toBeVisible();
    const ce = within(supportCard).getByRole("button", { name: supportGrandMode ? "冠位礼装 1：Kaleidoscope" : "礼装：Kaleidoscope" });
    await user.click(ce);
    const manageDialog = await screen.findByRole("dialog", { name: "管理礼装" });
    await user.click(within(manageDialog).getByRole("button", { name: "更改礼装 Kaleidoscope" }));
    expect(await screen.findByRole("dialog", { name: "选择礼装" })).toBeVisible();
  });


  it("renders and persists three grand support craft essence slots", async () => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportServantId: ALTRIA_CASTER.id,
          supportGrandMode: true,
          supportGrandCraftEssenceIds: [1, null, 2],
        }}
        onUpdateActiveProject={onUpdateActiveProject}
      />
    );

    expect(screen.getByLabelText("冠位礼装 1：Kaleidoscope")).toBeInTheDocument();
    expect(screen.getByLabelText("选择冠位礼装 2")).toBeInTheDocument();
    expect(screen.getByLabelText("冠位礼装 3：Black Grail")).toBeInTheDocument();

    await user.click(screen.getByLabelText("选择冠位礼装 2"));
    expect(useCraftEssencePickerData).toHaveBeenCalledWith(CES, true, ALTRIA_CASTER.id);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getAllByRole("option")).toHaveLength(1);
    await user.click(within(dialog).getByText("Black Grail"));
    expect(onUpdateActiveProject).toHaveBeenCalledWith(
      expect.objectContaining({
        supportGrandCraftEssenceIds: [1, 2, 2],
      })
    );

    await user.click(screen.getByRole("button", { name: "清除冠位礼装 1" }));
    expect(onUpdateActiveProject).toHaveBeenCalledWith(
      expect.objectContaining({
        supportGrandCraftEssenceIds: [null, null, 2],
      })
    );
  });


  it("supports managed multi-select for grand CE slots 1 and 3 but keeps slot 2 single-select", async () => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportGrandMode: true,
          supportGrandCraftEssenceIds: [1, 2, 2],
          supportGrandCraftEssenceIdLists: [[1, 2], [2], [2]],
        }}
        onUpdateActiveProject={onUpdateActiveProject}
      />
    );

    expect(
      screen.getByLabelText("冠位礼装 1：Kaleidoscope等 2 张")
    ).toBeInTheDocument();
    expect(screen.getByLabelText("新增冠位礼装 1")).toBeInTheDocument();
    expect(screen.queryByLabelText("新增冠位礼装 2")).not.toBeInTheDocument();
    expect(screen.getByLabelText("新增冠位礼装 3")).toBeInTheDocument();

    await user.click(screen.getByLabelText("冠位礼装 1：Kaleidoscope等 2 张"));
    expect(await screen.findByRole("dialog", { name: "管理礼装" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "完成" }));

    await user.click(screen.getByLabelText("冠位礼装 2：Black Grail"));
    expect(await screen.findByRole("dialog", { name: "选择礼装" })).toBeInTheDocument();
  });


  it("requires a pinned servant before offering a grand second-slot CE", async () => {
    const user = userEvent.setup();
    renderWithTheme(<ContentGrid servants={SERVANTS} craftEssences={CES} slots={buildSlots()}
      onSlotsChange={vi.fn()} activeProject={{ ...PROJECT, supportGrandMode: true }}
      onUpdateActiveProject={vi.fn()} />);
    await user.click(screen.getByLabelText("选择冠位礼装 2"));
    expect(screen.getByText("请先选择冠位从者")).toBeInTheDocument();
    expect(screen.queryByRole("option")).not.toBeInTheDocument();
  });


  it("stacks grand support craft essences and falls back when card art fails", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_craft_essence_card_path") {
        const { craftEssenceId } = (args ?? {}) as { craftEssenceId?: number };
        return craftEssenceId ? `/abs/ces/${craftEssenceId}/card_ce.png` : null;
      }
      return null;
    });

    const { container } = renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportGrandMode: true,
          supportGrandCraftEssenceIds: [1, null, 2],
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    const supportPortrait = container.querySelector(
      ".servant-portrait.support.grand-support",
    );
    expect(supportPortrait).toBeInTheDocument();
    expect(
      supportPortrait?.closest(".slot-card")?.querySelectorAll(".grand-ce-overlay .grand-ce-slot"),
    ).toHaveLength(3);

    const image = await screen.findByAltText("Kaleidoscope");
    fireEvent.error(image);

    expect(screen.getByText("Kaleidoscope")).toBeInTheDocument();
  });


  it("renders placeholder slots for unconfigured skills so configured chips keep their position", () => {
    // Only the 3rd owned skill and 2nd append skill are configured;
    // the rendered chip rows must still show all 3 owned + 5 append
    // slots (with `-` placeholders) so the user can tell which slot
    // each value belongs to.
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportSkillLevelMins: [null, null, 5],
          supportAppendSkillLevelMins: [null, 7, null, null, null],
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.getByLabelText("持有技能 1 任意等级")).toBeInTheDocument();
    expect(screen.getByLabelText("持有技能 2 任意等级")).toBeInTheDocument();
    expect(screen.getByLabelText("持有技能 3 至少 5 级")).toBeInTheDocument();
    // Scalar requirements do not add an empty stats row.
    expect(screen.queryByLabelText("宝具任意等级")).not.toBeInTheDocument();

    expect(screen.getByLabelText("追加技能 1 任意等级")).toBeInTheDocument();
    expect(screen.getByLabelText("追加技能 2 至少 7 级")).toBeInTheDocument();
    expect(screen.getByLabelText("追加技能 3 任意等级")).toBeInTheDocument();
    expect(screen.getByLabelText("追加技能 4 任意等级")).toBeInTheDocument();
    expect(screen.getByLabelText("追加技能 5 任意等级")).toBeInTheDocument();
  });


  it("does not apply level picker changes when cancelled", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportNoblePhantasmLevelMin: 3,
          supportSkillLevelMins: [5, null, null],
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    await user.click(screen.getByLabelText("编辑助战筛选设置"));
    const npButton = screen.getByRole("button", { name: "宝具等级" });
    await user.click(npButton);
    await user.click(await screen.findByRole("radio", { name: "4" }));
    await user.click(screen.getByRole("button", { name: "取消等级选择" }));
    expect(npButton).toHaveTextContent("3");

    const skillButton = screen.getByRole("button", { name: "持有技能 1" });
    await user.click(skillButton);
    await user.click(await screen.findByRole("radio", { name: "7" }));
    await user.click(screen.getByRole("button", { name: "取消等级选择" }));
    expect(skillButton).toHaveTextContent("5");
  });


  it("keeps unapplied support drafts while managing craft essences", async () => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();
    renderWithTheme(<ContentGrid servants={SERVANTS} craftEssences={CES} slots={buildSlots()}
      onSlotsChange={vi.fn()} activeProject={PROJECT} onUpdateActiveProject={onUpdateActiveProject} />);
    await user.click(screen.getByRole("button", { name: "助战筛选设置" }));
    await user.type(screen.getByRole("spinbutton", { name: "从者等级" }), "120");
    await user.click(screen.getByRole("button", { name: "配置助战礼装" }));
    expect(await screen.findByRole("dialog", { name: "管理礼装" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "完成" }));
    expect(screen.getByRole("dialog", { name: "助战筛选设置" })).toBeInTheDocument();
    expect(screen.getByRole("spinbutton", { name: "从者等级" })).toHaveValue(120);
    expect(onUpdateActiveProject).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "应用并关闭" }));
    expect(onUpdateActiveProject).toHaveBeenCalledWith(expect.objectContaining({ supportServantLevelMin: 120 }));
  });
});
