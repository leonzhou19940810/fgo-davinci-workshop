import { describe,expect,it,vi } from "vitest";

import { act,fireEvent,screen,waitFor,within } from "@testing-library/react";
import { Theme } from "@radix-ui/themes";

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

const multiLabel = "多选礼装（最多 10 张）";
const supportHint = "勾选「多选礼装」可一次连选多张备选（命中任意一张即匹配）；单选后也可点击礼装或悬停 + 追加";
const grandHint = "勾选「多选礼装」可一次连选多张备选（命中任意一张即匹配，1/3 号位自动互换）；单选后也可点击礼装或悬停 + 追加";

function expectSingleOnly(dialog: HTMLElement) {
  const picker = within(dialog);
  expect(picker.queryByRole("checkbox", { name: /多选礼装/ })).toBeNull();
  expect(picker.queryByText(/命中任意一张即匹配/)).toBeNull();
  expect(picker.queryByRole("button", { name: "确认选择" })).toBeNull();
}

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


  it("explains alternatives on the empty support plate and still commits a single click", async () => {
    const user = userEvent.setup();
    const onSlotsChange = vi.fn();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={onSlotsChange}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    // Click the first empty CE plate (located via its aria-label).
    const placeholder = screen.getAllByLabelText("选择礼装")[0];
    await user.click(placeholder);

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("checkbox", { name: multiLabel })).not.toBeChecked();
    expect(within(dialog).getByText(supportHint)).toBeVisible();
    await user.click(within(dialog).getByRole("option", { name: "#1 Kaleidoscope" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(onSlotsChange).toHaveBeenCalledTimes(1);
    expect(onSlotsChange.mock.calls[0][0][2]).toMatchObject({
      craftEssence: CES[0], craftEssences: [CES[0]], craftEssenceMultiSelect: false,
    });
  });

  it.each(["light", "dark"] as const)("selects support alternatives after clearing the plate in %s mode", async appearance => {
    const user = userEvent.setup();
    const onSlotsChange = vi.fn();
    const slots = buildSlots();
    slots[2] = { ...slots[2], craftEssence: CES[0], craftEssences: CES, craftEssenceMultiSelect: true };
    const grid = (items: SlotItem[]) => (
      <ContentGrid servants={SERVANTS} craftEssences={CES} slots={items}
        onSlotsChange={onSlotsChange} activeProject={PROJECT} onUpdateActiveProject={vi.fn()} />
    );
    const { rerender } = renderWithTheme(grid(slots), {
      wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
    });
    await user.click(screen.getByLabelText("清除全部礼装"));
    await user.click(screen.getByRole("button", { name: "删除全部" }));
    rerender(grid(onSlotsChange.mock.calls[0][0]));
    onSlotsChange.mockClear();
    await user.click(screen.getByLabelText("选择礼装"));
    const picker = within(screen.getByRole("dialog", { name: "选择礼装" }));
    expect(picker.getByText(supportHint)).toBeVisible();
    await user.click(picker.getByRole("checkbox", { name: multiLabel }));
    expect(picker.getByText("点击列表可连选多张备选礼装（命中任意一张即匹配），选完点下方确认")).toBeVisible();
    expect(picker.getByRole("listbox")).toHaveAttribute("aria-multiselectable", "true");
    const confirm = picker.getByRole("button", { name: "确认选择" });
    expect(confirm).toBeDisabled();
    const [first, second] = picker.getAllByRole("option");
    expect(first).toHaveAttribute("aria-selected", "false");
    await user.click(second);
    expect(second).toHaveAttribute("aria-selected", "true");
    expect(second.querySelector("svg")).toBeVisible();
    await user.keyboard("{Enter}");
    expect(second).toHaveAttribute("aria-selected", "false");
    expect(confirm).toBeDisabled();
    await user.keyboard("{Enter}");
    await user.click(first);
    expect(picker.getByText("已选 2/10 张")).toBeVisible();
    expect(onSlotsChange).not.toHaveBeenCalled();
    await user.click(confirm);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(onSlotsChange).toHaveBeenCalledTimes(1);
    expect(onSlotsChange.mock.calls[0][0][2]).toMatchObject({
      craftEssence: CES[1], craftEssences: [CES[1], CES[0]], craftEssenceMultiSelect: true,
    });
  });

  it.each([1, 3])("saves alternatives in cleared Grand support position %i without changing other positions", async position => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();
    const onSlotsChange = vi.fn();
    const grid = (project: Project) => <ContentGrid servants={SERVANTS} craftEssences={CES}
      slots={buildSlots()} onSlotsChange={onSlotsChange} activeProject={project}
      onUpdateActiveProject={onUpdateActiveProject} />;
    const { rerender } = renderWithTheme(grid({
      ...PROJECT, supportGrandMode: true, supportGrandCraftEssenceIds: [1, 2, 1],
      supportGrandCraftEssenceIdLists: [[1], [2], [1]],
    }));
    await user.click(screen.getByLabelText(`清除冠位礼装 ${position}`));
    rerender(grid(onUpdateActiveProject.mock.calls[0][0]));
    onUpdateActiveProject.mockClear();
    await user.click(screen.getByLabelText(`选择冠位礼装 ${position}`));
    const picker = within(screen.getByRole("dialog", { name: "选择礼装" }));
    expect(picker.getByText(grandHint)).toBeVisible();
    const toggle = picker.getByRole("checkbox", { name: multiLabel });
    expect(toggle).not.toBeChecked();
    await user.click(toggle);
    expect(picker.getByText("点击列表可连选多张备选礼装（命中任意一张即匹配，1/3 号位自动互换），选完点下方确认")).toBeVisible();
    await user.click(picker.getByText("Black Grail"));
    await user.click(picker.getByText("Kaleidoscope"));
    expect(onUpdateActiveProject).not.toHaveBeenCalled();
    await user.click(picker.getByRole("button", { name: "确认选择" }));
    expect(onSlotsChange).not.toHaveBeenCalled();
    expect(onUpdateActiveProject).toHaveBeenCalledTimes(1);
    expect(onUpdateActiveProject.mock.calls[0][0]).toMatchObject({
      supportGrandCraftEssenceIds: position === 1 ? [2, 2, 1] : [1, 2, 2],
      supportGrandCraftEssenceIdLists: position === 1 ? [[2, 1], [2], [1]] : [[1], [2], [2, 1]],
    });
  });

  it.each([true, false])("keeps all owned CE positions single-select (Grand=%s)", async grand => {
    const user = userEvent.setup();
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH };
    const { container } = renderWithTheme(<ContentGrid servants={SERVANTS} craftEssences={CES}
      slots={slots} onSlotsChange={vi.fn()} onUpdateActiveProject={vi.fn()}
      activeProject={{ ...PROJECT, slots: PROJECT.slots.map((slot, i) =>
        i === 0 ? { ...slot, servantId: MASH.id, ownedGrandMode: grand } : slot) }} />);
    const owned = within(container.querySelector<HTMLElement>(".slot-card")!);
    for (const label of grand ? ["选择普通礼装", "选择羁绊礼装", "选择冠位礼装"] : ["选择礼装"]) {
      await user.click(owned.getByLabelText(label));
      expectSingleOnly(screen.getByRole("dialog", { name: "选择礼装" }));
      await user.keyboard("{Escape}");
    }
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


  it("keeps single-click append as the default on the external plus button", async () => {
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
    expect(within(dialog).getByRole("checkbox", { name: multiLabel })).not.toBeChecked();
    expect(within(dialog).getByText(supportHint)).toBeVisible();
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


  it.each(["plus", "manager"])("counts existing support CEs and caps additions at ten via %s", async entry => {
    const user = userEvent.setup();
    const catalog = Array.from({ length: 11 }, (_, index) => ({
      ...CES[0], id: index + 1, name: `CE ${index + 1}`,
    }));
    const existing = catalog.slice(0, entry === "plus" ? 8 : 9);
    const slots = buildSlots();
    slots[2] = { ...slots[2], craftEssence: existing[0], craftEssences: existing, craftEssenceMultiSelect: true };
    const onSlotsChange = vi.fn();
    renderWithTheme(<ContentGrid servants={SERVANTS} craftEssences={catalog} slots={slots}
      onSlotsChange={onSlotsChange} activeProject={PROJECT} onUpdateActiveProject={vi.fn()} />);
    if (entry === "plus") {
      await user.click(screen.getByLabelText("新增礼装"));
    } else {
      await user.click(screen.getByLabelText("礼装：CE 1等 9 张"));
      await user.click(screen.getByRole("button", { name: "添加礼装" }));
    }
    const picker = within(screen.getByRole("dialog", { name: "选择礼装" }));
    await user.click(picker.getByRole("checkbox", { name: multiLabel }));
    expect(picker.getByText(`已选 ${existing.length}/10 张`)).toBeVisible();
    expect(picker.getByRole("button", { name: "确认选择" })).toBeDisabled();
    const option = (id: number) => picker.getByRole("option", { name: `#${id} CE ${id}` });
    expect(option(1)).toBeDisabled();
    if (entry === "plus") await user.click(option(9));
    await user.click(option(10));
    expect(picker.getByText("已选 10/10 张")).toBeVisible();
    expect(option(11)).toBeDisabled();
    expect(option(10)).toBeEnabled();
    const search = picker.getByRole("textbox");
    await user.type(search, "CE 11{Enter}");
    expect(option(11)).toHaveAttribute("aria-selected", "false");
    await user.clear(search);
    await user.click(option(10));
    expect(option(11)).toBeEnabled();
    await user.click(option(11));
    expect(onSlotsChange).not.toHaveBeenCalled();
    await user.click(picker.getByRole("button", { name: "确认选择" }));
    expect(screen.queryByRole("dialog", { name: "选择礼装" })).toBeNull();
    expect(onSlotsChange).toHaveBeenCalledTimes(1);
    expect(onSlotsChange.mock.calls[0][0][2]).toMatchObject({
      craftEssence: catalog[0], craftEssences: [...catalog.slice(0, 9), catalog[10]], craftEssenceMultiSelect: true,
    });
  });

  it("appends Grand support alternatives across searches with Enter and preserves the first CE", async () => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();
    renderWithTheme(<ContentGrid servants={SERVANTS} slots={buildSlots()} onSlotsChange={vi.fn()}
      craftEssences={[...CES, { ...CES[0], id: 3, name: "Third" }]}
      activeProject={{ ...PROJECT, supportGrandMode: true, supportGrandCraftEssenceIds: [null, 2, 1] }}
      onUpdateActiveProject={onUpdateActiveProject} />);
    await user.click(screen.getByLabelText("新增冠位礼装 3"));
    const picker = within(screen.getByRole("dialog", { name: "选择礼装" }));
    expect(picker.getByText(grandHint)).toBeVisible();
    await user.click(picker.getByRole("checkbox", { name: multiLabel }));
    const search = picker.getByRole("textbox");
    await user.click(search);
    await user.keyboard("{Enter}");
    expect(picker.getByText("已选 1/10 张")).toBeVisible();
    await user.keyboard("{ArrowDown}{Enter}");
    expect(picker.getByText("已选 2/10 张")).toBeVisible();
    await user.keyboard("{Enter}");
    expect(picker.getByText("已选 1/10 张")).toBeVisible();
    await user.keyboard("{Enter}Third{Enter}");
    expect(picker.getByText("已选 3/10 张")).toBeVisible();
    expect(onUpdateActiveProject).not.toHaveBeenCalled();
    await user.click(picker.getByRole("button", { name: "确认选择" }));
    expect(onUpdateActiveProject).toHaveBeenCalledTimes(1);
    expect(onUpdateActiveProject.mock.calls[0][0]).toMatchObject({
      supportGrandCraftEssenceIds: [null, 2, 1],
      supportGrandCraftEssenceIdLists: [[], [2], [1, 2, 3]],
    });
  });

  it("drops unsaved alternatives on cancel, Escape and switching back to single selection", async () => {
    const user = userEvent.setup();
    const onSlotsChange = vi.fn();
    renderWithTheme(<ContentGrid servants={SERVANTS} slots={buildSlots()} craftEssences={CES}
      onSlotsChange={onSlotsChange} activeProject={PROJECT} onUpdateActiveProject={vi.fn()} />);
    for (const close of ["cancel", "escape", "uncheck"]) {
      await user.click(screen.getByLabelText("选择礼装"));
      const toggle = screen.getByRole("checkbox", { name: multiLabel });
      expect(toggle).not.toBeChecked();
      await user.click(toggle);
      expect(screen.getByText("已选 0/10 张")).toBeVisible();
      await user.click(screen.getByText("Black Grail"));
      expect(onSlotsChange).not.toHaveBeenCalled();
      if (close === "cancel") await user.click(screen.getByRole("button", { name: "取消" }));
      if (close === "escape") await user.keyboard("{Escape}");
      if (close === "uncheck") {
        await user.click(toggle);
        expect(screen.getByText(supportHint)).toBeVisible();
        expect(screen.queryByRole("button", { name: "确认选择" })).toBeNull();
        await user.click(toggle);
        expect(screen.getByText("已选 0/10 张")).toBeVisible();
        await user.click(toggle);
        await user.click(screen.getByText("Kaleidoscope"));
      }
      expect(screen.queryByRole("dialog")).toBeNull();
    }
    expect(onSlotsChange).toHaveBeenCalledTimes(1);
    expect(onSlotsChange.mock.calls[0][0][2].craftEssences).toEqual([CES[0]]);
  });

  describe("pending support CE changes", () => {
    function setup(grand: boolean, initial: Partial<Project> = {}) {
      const user = userEvent.setup();
      let finish!: () => void;
      const first = new Promise<void>(resolve => { finish = resolve; });
      const save = vi.fn().mockReturnValueOnce(first);
      const slots = buildSlots();
      const project: Project = { ...PROJECT, supportGrandMode: grand, ...initial };
      const grid = (activeProject: Project) => <ContentGrid servants={SERVANTS} slots={slots}
        craftEssences={[...CES, { ...CES[0], id: 3, name: "Third" }]} activeProject={activeProject}
        onSlotsChange={grand ? vi.fn() : save} onUpdateActiveProject={grand ? save : vi.fn()} />;
      const { rerender } = renderWithTheme(grid(project));
      return {
        user, save, finish: () => act(async () => { finish(); await first; }),
        switchProject: () => rerender(grid({ ...project, id: "other" })),
      };
    }

    describe.each([false, true])("raw support IDs (grand=%s)", grand => {
      const plate = grand ? "冠位礼装 3" : "礼装";
      function withIds(ids: number[]) {
        const initial: Partial<Project> = grand ? {
          supportGrandCraftEssenceIds: [null, null, ids[0]],
          supportGrandCraftEssenceIdLists: [[], [], ids],
        } : {
          slots: PROJECT.slots.map(slot => slot.type === "support" ? {
            ...slot, craftEssenceId: ids[0], craftEssenceIds: ids, craftEssenceMultiSelect: true,
          } : slot),
        };
        const grid = setup(grand, initial);
        const savedIds = (index: number) => {
          const saved = grid.save.mock.calls[index][0];
          return grand ? saved.supportGrandCraftEssenceIdLists[2] : saved[2].craftEssenceIds;
        };
        return { ...grid, savedIds };
      }

      it("queues removals by ID and retains an unlisted alternative", async () => {
        const { user, save, savedIds, finish } = withIds([1, 2262, 2, 3]);
        await user.click(screen.getByLabelText(`${plate}：Kaleidoscope等 4 张`));
        expect(screen.getByText("#2262")).toBeVisible();
        await user.click(screen.getByLabelText("删除礼装 Kaleidoscope"));
        await user.click(screen.getByLabelText("删除礼装 Black Grail"));
        expect(save).toHaveBeenCalledTimes(1);
        expect(savedIds(0)).toEqual([2262, 2, 3]);
        await finish();
        await waitFor(() => expect(save).toHaveBeenCalledTimes(2));
        expect(savedIds(1)).toEqual([2262, 3]);
      });

      it("replaces only the requested ID and allows clearing the whole list", async () => {
        const { user, save, savedIds, finish } = withIds([1, 2262]);
        await user.click(screen.getByLabelText(`${plate}：Kaleidoscope等 2 张`));
        await user.click(screen.getByLabelText("更改礼装 Kaleidoscope"));
        await user.click(screen.getByText("Black Grail"));
        expect(savedIds(0)).toEqual([2, 2262]);
        await user.click(screen.getByRole("button", { name: "完成" }));
        await user.click(screen.getByLabelText(grand ? "清除冠位礼装 3" : "清除全部礼装"));
        await user.click(screen.getByRole("button", { name: "删除全部" }));
        await finish();
        await waitFor(() => expect(save).toHaveBeenCalledTimes(2));
        expect(savedIds(1)).toEqual([]);
        const last = save.mock.calls[1][0];
        expect(grand ? last.supportGrandCraftEssenceIds[2] : last[2].craftEssence).toBeNull();
      });

      it("includes unlisted IDs in the picker limit and disabled options", async () => {
        const ids = [1, 2262, 11, 12, 13, 14, 15, 16, 17];
        const { user, savedIds, finish } = withIds(ids);
        await user.click(screen.getByLabelText(`新增${plate}`));
        await user.click(screen.getByRole("checkbox", { name: multiLabel }));
        expect(screen.getByText("已选 9/10 张")).toBeVisible();
        expect(screen.getByRole("option", { name: "#1 Kaleidoscope" })).toBeDisabled();
        await user.click(screen.getByText("Black Grail"));
        expect(screen.getByText("已选 10/10 张")).toBeVisible();
        expect(screen.getByRole("option", { name: "#3 Third" })).toBeDisabled();
        await user.click(screen.getByRole("button", { name: "确认选择" }));
        await finish();
        expect(savedIds(0)).toEqual([...ids, 2]);
      });
    });

    it.each(["选择礼装", "选择冠位礼装 1", "选择冠位礼装 3"])("queues confirmation before the MLB save returns via %s", async entry => {
      const { user, save, finish } = setup(entry !== "选择礼装");
      await user.click(screen.getByLabelText(entry));
      await user.click(screen.getByRole("checkbox", { name: "满破礼装" }));
      await user.click(screen.getByRole("checkbox", { name: multiLabel }));
      await user.click(screen.getByText("Black Grail"));
      await user.click(screen.getByText("Kaleidoscope"));
      await user.click(screen.getByRole("button", { name: "确认选择" }));
      expect(save).toHaveBeenCalledTimes(1);
      await finish();
      await waitFor(() => expect(save).toHaveBeenCalledTimes(2));
      const saved = save.mock.calls[1][0];
      if (entry === "选择礼装") {
        expect(saved[2]).toMatchObject({ craftEssences: [CES[1], CES[0]], craftEssenceMlbRequired: false });
      } else {
        const index = entry === "选择冠位礼装 1" ? 0 : 2;
        expect(saved.supportGrandCraftEssenceIdLists[index]).toEqual([2, 1]);
        expect(saved.supportGrandCraftEssenceMlbRequired[index]).toBe(false);
      }
    });

    it("merges grand positions without waiting for a props refresh", async () => {
      const { user, save, finish } = setup(true);
      await user.click(screen.getByLabelText("选择冠位礼装 1"));
      await user.click(screen.getByRole("checkbox", { name: multiLabel }));
      await user.click(screen.getByRole("checkbox", { name: "满破礼装" }));
      await user.click(screen.getByText("Kaleidoscope"));
      await user.click(screen.getByText("Black Grail"));
      await user.click(screen.getByRole("button", { name: "确认选择" }));
      await user.click(screen.getByLabelText("选择冠位礼装 3"));
      await user.click(screen.getByRole("checkbox", { name: multiLabel }));
      await user.click(screen.getByText("Third"));
      await user.click(screen.getByRole("button", { name: "确认选择" }));
      expect(save).toHaveBeenCalledTimes(1);
      await finish();
      await waitFor(() => expect(save).toHaveBeenCalledTimes(2));
      expect(save.mock.calls[1][0]).toMatchObject({
        supportGrandCraftEssenceIds: [1, null, 3],
        supportGrandCraftEssenceIdLists: [[1, 2], [], [3]],
        supportGrandCraftEssenceMlbRequired: [false, true, true],
      });
    });

    it("discards an open draft on project change and accepts edits independently", async () => {
      const { user, save, finish, switchProject } = setup(true);
      await user.click(screen.getByLabelText("选择冠位礼装 1"));
      await user.click(screen.getByRole("checkbox", { name: "满破礼装" }));
      await user.click(screen.getByRole("checkbox", { name: multiLabel }));
      await user.click(screen.getByText("Black Grail"));
      switchProject();
      expect(screen.queryByRole("dialog")).toBeNull();
      await user.click(screen.getByLabelText("选择冠位礼装 3"));
      await user.click(screen.getByText("Third"));
      await finish();
      expect(save).toHaveBeenCalledTimes(2);
      expect(save.mock.calls[1][0]).toMatchObject({
        id: "other", supportGrandCraftEssenceIdLists: [[], [], [3]],
        supportGrandCraftEssenceMlbRequired: [true, true, true],
      });
    });

    it("appends to the latest list when the same slot is edited twice before refresh", async () => {
      const { user, save, finish } = setup(true, { supportGrandCraftEssenceIds: [1, null, null] });
      for (const name of ["Black Grail", "Third"]) {
        await user.click(screen.getByLabelText("新增冠位礼装 1"));
        await user.click(screen.getByRole("checkbox", { name: multiLabel }));
        await user.click(screen.getByText(name));
        await user.click(screen.getByRole("button", { name: "确认选择" }));
      }
      expect(save).toHaveBeenCalledTimes(1);
      await finish();
      await waitFor(() => expect(save).toHaveBeenCalledTimes(2));
      expect(save.mock.calls[1][0].supportGrandCraftEssenceIdLists).toEqual([[1, 2, 3], [], []]);
    });
  });

  describe.each([
    { entry: "选择礼装", grandPosition: null, initialMlb: true },
    { entry: "选择冠位礼装 1", grandPosition: 1, initialMlb: true },
    { entry: "新增冠位礼装 3", grandPosition: 3, initialMlb: false },
  ])("MLB draft via $entry", ({ entry, grandPosition, initialMlb }) => {
    const grand = grandPosition !== null;
    const expectedGrandMlb = grandPosition === 1 ? [false, false, false] : [true, false, true];

    function setup() {
      const user = userEvent.setup();
      const onSlotsChange = vi.fn();
      const onUpdateActiveProject = vi.fn();
      const project: Project = {
        ...PROJECT,
        supportGrandMode: grand,
        supportGrandCraftEssenceIds: [null, 2, 3],
        supportGrandCraftEssenceIdLists: [[], [2], [3]],
        supportGrandCraftEssenceMlbRequired: [true, false, false],
      };
      renderWithTheme(<ContentGrid servants={SERVANTS} slots={buildSlots()} activeProject={project}
        craftEssences={[...CES, { ...CES[0], id: 3, name: "Third" }]}
        onSlotsChange={onSlotsChange} onUpdateActiveProject={onUpdateActiveProject} />);
      const open = async () => {
        await user.click(screen.getByLabelText(entry));
        const picker = within(screen.getByRole("dialog", { name: "选择礼装" }));
        const mlb = picker.getByRole("checkbox", { name: "满破礼装" });
        expect(mlb).toHaveAttribute("aria-checked", String(initialMlb));
        return { picker, mlb, toggle: picker.getByRole("checkbox", { name: multiLabel }) };
      };
      const editBatch = async () => {
        const { picker, mlb, toggle } = await open();
        await user.click(toggle);
        expect(mlb).toHaveAttribute("aria-checked", String(initialMlb));
        await user.click(picker.getByText("Black Grail"));
        await user.click(mlb);
        expect(onSlotsChange).not.toHaveBeenCalled();
        expect(onUpdateActiveProject).not.toHaveBeenCalled();
        expect(mlb).toHaveAttribute("aria-checked", String(!initialMlb));
        return { picker, mlb, toggle };
      };
      return { user, open, editBatch, onSlotsChange, onUpdateActiveProject };
    }

    it.each(["cancel", "Escape", "uncheck"])("discards the MLB change without saving on %s", async exit => {
      const { user, open, editBatch, onSlotsChange, onUpdateActiveProject } = setup();
      const { picker, mlb, toggle } = await editBatch();
      if (exit === "uncheck") {
        await user.click(toggle);
        expect(mlb).toHaveAttribute("aria-checked", String(initialMlb));
        await user.click(toggle);
        expect(mlb).toHaveAttribute("aria-checked", String(initialMlb));
        expect(picker.getByRole("button", { name: "确认选择" })).toBeDisabled();
      } else {
        if (exit === "cancel") await user.click(picker.getByRole("button", { name: "取消" }));
        else await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
        expect((await open()).toggle).not.toBeChecked();
      }
      expect(onSlotsChange).not.toHaveBeenCalled();
      expect(onUpdateActiveProject).not.toHaveBeenCalled();
    });

    it("submits one combined CE and MLB update even when saving is delayed", async () => {
      const { user, editBatch, onSlotsChange, onUpdateActiveProject } = setup();
      let finishSave!: () => void;
      const pendingSave = new Promise<void>(resolve => { finishSave = resolve; });
      const save = grand ? onUpdateActiveProject : onSlotsChange;
      save.mockReturnValue(pendingSave);
      const { picker } = await editBatch();
      await user.click(picker.getByText("Kaleidoscope"));
      await user.click(picker.getByRole("button", { name: "确认选择" }));
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(save).toHaveBeenCalledTimes(1);
      if (grand) {
        expect(onUpdateActiveProject.mock.calls[0][0]).toMatchObject({
          supportGrandCraftEssenceIds: grandPosition === 1 ? [2, 2, 3] : [null, 2, 3],
          supportGrandCraftEssenceIdLists: grandPosition === 1 ? [[2, 1], [2], [3]] : [[], [2], [3, 2, 1]],
          supportGrandCraftEssenceMlbRequired: expectedGrandMlb,
        });
      } else {
        expect(onSlotsChange.mock.calls[0][0][2]).toMatchObject({
          craftEssence: CES[1], craftEssences: [CES[1], CES[0]],
          craftEssenceMultiSelect: true, craftEssenceMlbRequired: false,
        });
      }
      finishSave();
      await pendingSave;
      expect(onSlotsChange).toHaveBeenCalledTimes(grand ? 0 : 1);
      expect(onUpdateActiveProject).toHaveBeenCalledTimes(grand ? 1 : 0);
    });

    it("still saves MLB immediately in single-select mode", async () => {
      const { user, open, onSlotsChange, onUpdateActiveProject } = setup();
      const { mlb } = await open();
      await user.click(mlb);
      if (grand) {
        expect(onUpdateActiveProject.mock.calls[0][0].supportGrandCraftEssenceMlbRequired).toEqual(expectedGrandMlb);
      } else {
        expect(onSlotsChange.mock.calls[0][0][2].craftEssenceMlbRequired).toBe(false);
      }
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
    expectSingleOnly(picker);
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
    expectSingleOnly(await screen.findByRole("dialog", { name: "选择礼装" }));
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
    expectSingleOnly(dialog);
    expect(within(dialog).getAllByRole("option")).toHaveLength(1);
    await user.click(within(dialog).getByText("Black Grail"));
    expect(onUpdateActiveProject).toHaveBeenCalledWith(
      expect.objectContaining({
        supportGrandCraftEssenceIds: [1, 2, 2],
      })
    );

    await user.click(screen.getByRole("button", { name: "清除冠位礼装 1" }));
    expect(onUpdateActiveProject).toHaveBeenLastCalledWith(
      expect.objectContaining({
        supportGrandCraftEssenceIds: [null, 2, 2],
        supportGrandCraftEssenceIdLists: [[], [2], [2]],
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
    expect(npButton).toHaveTextContent(/^≥ 3$/);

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
