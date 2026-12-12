import { describe,expect,it,vi } from "vitest";

import { fireEvent,screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { renderWithTheme } from "../../../test/renderWithTheme";





import type { CraftEssence } from "../../../types/craftEssence";

import type { Project } from "../../../types/project";


import { ContentGrid } from "./helpers/ContentGridHarness";

import { SERVANTS } from "./helpers/ContentGridFixtures";

import { CES } from "./helpers/ContentGridFixtures";

import { buildSlots } from "./helpers/ContentGridFixtures";

import { PROJECT } from "./helpers/ContentGridFixtures";

import { MASH } from "./helpers/ContentGridFixtures";

import { MASH_VARIANT } from "./helpers/ContentGridFixtures";

import { ALTRIA_CASTER } from "./helpers/ContentGridFixtures";

import { GRAND_SERVANTS } from "./helpers/ContentGridFixtures";





vi.mock("../useCraftEssencePickerData", () => ({
  useCraftEssencePickerData: vi.fn((catalog: CraftEssence[], grandBondOnly: boolean, servantId: number | null) => ({
    craftEssences: grandBondOnly ? servantId == null ? [] : catalog.slice(1, 2) : catalog,
    recommendedIds: catalog.map((ce) => ce.id),
    bonusDetails: {}, emptyReason: grandBondOnly && servantId == null ? "请先选择冠位从者" : null,
    loading: false, error: null,
  })),
}));
describe("ContentGrid", () => {


  // --- Portrait rendering -------------------------------------------

  it("renders an <img> with the resolved portrait when the resolver returns a path", async () => {
    // Override the default "no portrait" stub for `get_servant_portrait_path`
    // so the Mash slot resolves to a real on-disk path. `convertFileSrc`
    // (mocked to return `asset://...`) wraps it for use as `<img src>`.
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_servant_portrait_path") {
        const { servantId, faceId } = (args ?? {}) as {
          servantId?: number;
          faceId?: number | null;
        };
        expect(faceId).toBeNull();
        return servantId === 1
          ? "/abs/src-tauri/assets/servants/1/narrow_servant_4.png"
          : null;
      }
      return null;
    });

    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH };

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

    // The portrait <img> uses the servant's Chinese name as alt text.
    const img = await screen.findByAltText("玛修");
    expect(img).toBeInTheDocument();
    expect(img.tagName).toBe("IMG");
    expect(img.getAttribute("src")).toBe(
      "asset:///abs/src-tauri/assets/servants/1/narrow_servant_4.png"
    );
  });


  it("requests variant portraits by the variant asset id", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_servant_portrait_path") {
        const { servantId, faceId } = (args ?? {}) as {
          servantId?: number;
          faceId?: number | null;
        };
        return servantId === 1 && faceId === 800170
          ? "/abs/src-tauri/assets/servants/1/narrow_servant_800170.png"
          : null;
      }
      return null;
    });

    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH_VARIANT };

    renderWithTheme(
      <ContentGrid
        servants={[MASH_VARIANT, ALTRIA_CASTER]}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    const img = await screen.findByAltText("玛修");
    expect(img.getAttribute("src")).toBe(
      "asset:///abs/src-tauri/assets/servants/1/narrow_servant_800170.png"
    );
    expect(invoke).toHaveBeenCalledWith("get_servant_portrait_path", {
      servantId: 1,
      faceId: 800170,
      variantKey: "1:1",
    });
  });


  it("always confirms before deleting a configured servant", async () => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH, craftEssence: CES[0] };
    const savedProject: Project = {
      ...PROJECT,
      slots: PROJECT.slots.map((slot) =>
        slot.id === "slot-0"
          ? {
              ...slot,
              servantId: null,
              servantVariantKey: null,
              craftEssenceId: null,
            }
          : slot
      ),
    };
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "delete_slot_servant") return { project: savedProject };
      return null;
    });

    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={onUpdateActiveProject}
      />
    );

    fireEvent.contextMenu(screen.getByText("玛修"));
    await user.click(await screen.findByRole("menuitem", { name: "删除" }));

    expect(screen.getByText("确认删除从者")).toBeInTheDocument();
    expect(
      vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === "delete_slot_servant")
    ).toBe(false);

    await user.click(screen.getByRole("button", { name: "确认" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("delete_slot_servant", {
        projectId: PROJECT.id,
        slotId: "slot-0",
      });
      expect(onUpdateActiveProject).toHaveBeenCalledWith(savedProject);
    });
  });


  it("defaults servant selection filter to Saber in default grand battle projects", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <ContentGrid
        servants={GRAND_SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{ ...PROJECT, advancedMode: true }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    await user.click(screen.getAllByText("选择从者")[0]);

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "剑阶" })).toHaveAttribute(
      "aria-pressed",
      "true"
    );
    expect(within(dialog).getByText("阿尔托莉雅")).toBeInTheDocument();
    expect(within(dialog).queryByText("赫拉克勒斯")).not.toBeInTheDocument();
    expect(within(dialog).queryByText("阿尔托莉雅·卡斯特")).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "全部职阶" }));

    expect(within(dialog).getByText("阿尔托莉雅")).toBeInTheDocument();
    expect(within(dialog).getByText("赫拉克勒斯")).toBeInTheDocument();
    expect(within(dialog).getByText("阿尔托莉雅·卡斯特")).toBeInTheDocument();
  });


  // --- Rarity frame --------------------------------------------------

  it("tags the portrait frame class by servant rarity", () => {
    // 1-2 ★ → brass, 3 ★ → silver, 4-5 ★ → gold. Slot 0 holds Mash
    // (4 ★ → gold), slot 1 holds Altria Caster (5 ★ → also gold);
    // the support row is empty so it stays default-framed.
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH };
    slots[1] = { ...slots[1], servant: ALTRIA_CASTER };

    const { container } = renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={vi.fn()}
      />
    );

    const portraits = container.querySelectorAll(".servant-portrait");
    expect(portraits).toHaveLength(6);
    // Filled slots get a rarity class (gold for both fixtures).
    expect(portraits[0].className).toMatch(/\brarity-gold\b/);
    expect(portraits[1].className).toMatch(/\brarity-gold\b/);
    // Empty slots get no rarity class — only the default frame applies.
    for (let i = 2; i < portraits.length; i++) {
      expect(portraits[i].className).not.toMatch(/\brarity-/);
    }
  });
});
