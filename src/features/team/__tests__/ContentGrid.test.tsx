import { describe,expect,it,vi } from "vitest";

import { screen,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";


import { renderWithTheme } from "../../../test/renderWithTheme";



import { createInitialProjectSlots } from "../projectSlots";


import type { CraftEssence } from "../../../types/craftEssence";

import type { Project } from "../../../types/project";


import { useCraftEssencePickerData } from "../useCraftEssencePickerData";
import { ContentGrid } from "./helpers/ContentGridHarness";
import {
  ALTRIA_CASTER,
  ALTRIA_SABER,
  buildSlots,
  CES,
  GRAND_SERVANTS,
  MASH,
  PROJECT,
  SERVANTS,
} from "./helpers/ContentGridFixtures";





vi.mock("../useCraftEssencePickerData", () => ({
  useCraftEssencePickerData: vi.fn((catalog: CraftEssence[], grandBondOnly: boolean, servantId: number | null) => ({
    craftEssences: grandBondOnly ? servantId == null ? [] : catalog.slice(1, 2) : catalog,
    recommendedIds: catalog.map((ce) => ce.id),
    bonusDetails: {}, emptyReason: grandBondOnly && servantId == null ? "请先选择冠位从者" : null,
    loading: false, error: null,
  })),
}));
describe("createInitialProjectSlots", () => {

  it("returns six slots with the support pinned at index 2", () => {
    const slots = createInitialProjectSlots();
    expect(slots).toHaveLength(6);
    expect(slots.map((s) => s.id)).toEqual([
      "slot-0",
      "slot-1",
      "slot-2",
      "slot-3",
      "slot-4",
      "slot-5",
    ]);
    expect(slots[2].type).toBe("support");
    for (const s of slots) {
      expect(s.servantId).toBeNull();
      expect(s.servantVariantKey).toBeNull();
      expect(s.craftEssenceId).toBeNull();
      expect(s.craftEssenceIds).toEqual([]);
      expect(s.craftEssenceMultiSelect).toBe(false);
    }
  });
});

describe("ContentGrid", () => {


  it("shows six numbered slots and renders filter requirements only for support", () => {
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH, craftEssence: CES[0] };
    const { container } = renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={slots}
        onSlotsChange={vi.fn()}
        activeProject={{ ...PROJECT, supportSkillLevelMins: [10, 8, null], supportAppendSkillLevelMins: [null, 5, null, null, 10] }}
        onUpdateActiveProject={vi.fn()}
      />
    );
    expect(screen.getByText("前排 · FRONTLINE")).toBeInTheDocument();
    expect(screen.getByText("后排 · BACKLINE")).toBeInTheDocument();
    expect(Array.from(container.querySelectorAll(".formation-slot-number"), item => item.textContent)).toEqual(["01", "02", "03", "04", "05", "06"]);
    const owned = screen.getByText("玛修").closest(".slot-card") as HTMLElement;
    expect(owned.querySelector(".formation-levels")).toBeNull();
    expect(screen.queryByLabelText("从者等级未记录")).not.toBeInTheDocument();
    expect(owned.querySelector(".servant-portrait .ce-overlay")).toBeNull();
    expect(owned.querySelector(".formation-card-details .ce-overlay")).not.toBeNull();
    expect(screen.getByLabelText("持有技能 1 至少 10 级")).toBeInTheDocument();
    expect(screen.getByLabelText("追加技能 5 至少 10 级")).toBeInTheDocument();
    const support = screen.getByLabelText("编辑助战筛选设置");
    expect(support.querySelectorAll(".formation-levels-skills .skill")).toHaveLength(3);
    expect(support.querySelectorAll(".formation-levels-append .append")).toHaveLength(5);
    expect(screen.getAllByLabelText("编辑助战筛选设置")).toHaveLength(1);
    expect(screen.queryByRole("button", { name: "助战筛选设置" })).not.toBeInTheDocument();
  });


  it("defaults support selection filter to Berserker in berserker grand battle projects", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <ContentGrid
        servants={GRAND_SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{ ...PROJECT, advancedMode: true, grandClass: "berserker" }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    await user.click(screen.getByText("从者不限"));

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "狂阶" })).toHaveAttribute(
      "aria-pressed",
      "true"
    );
    expect(within(dialog).getByText("赫拉克勒斯")).toBeInTheDocument();
    expect(within(dialog).queryByText("阿尔托莉雅")).not.toBeInTheDocument();
    expect(within(dialog).queryByText("阿尔托莉雅·卡斯特")).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "全部职阶" }));

    expect(within(dialog).getByText("阿尔托莉雅")).toBeInTheDocument();
    expect(within(dialog).getByText("赫拉克勒斯")).toBeInTheDocument();
    expect(within(dialog).getByText("阿尔托莉雅·卡斯特")).toBeInTheDocument();
  });


  // --- Support badge -------------------------------------------------

  it("shows a support settings badge on an empty support slot", () => {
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

    // The support marker also opens the filter settings.
    const badges = screen.getAllByText("支援");
    expect(badges).toHaveLength(1);
  });


  it("keeps the support settings badge when the support slot has a pinned servant", () => {
    const projectWithSupport: Project = {
      ...PROJECT,
      supportServantId: MASH.id,
    };

    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={projectWithSupport}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.getAllByText("支援")).toHaveLength(1);
  });


  it("does not offer any servant for an owned slot", async () => {
    const user = userEvent.setup();
    renderWithTheme(<ContentGrid servants={SERVANTS} craftEssences={CES} slots={buildSlots()}
      onSlotsChange={vi.fn()} activeProject={PROJECT} onUpdateActiveProject={vi.fn()}
      onClearSupportServant={vi.fn().mockResolvedValue(undefined)} />);
    await user.click(screen.getAllByText("选择从者")[0]);
    const dialog = await screen.findByRole("dialog", { name: "选择从者" });
    expect(within(dialog).queryByRole("button", { name: "从者不限" })).not.toBeInTheDocument();
  });


  it("opens support skill settings and persists confirmed requirements", async () => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();

    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={onUpdateActiveProject}
      />
    );

    expect(document.querySelector(".support-requirement-summary")).toBeNull();
    await user.click(screen.getByRole("button", { name: "助战筛选设置" }));
    expect(await screen.findByRole("dialog")).toHaveTextContent("助战筛选设置");
    await user.type(screen.getByRole("spinbutton", { name: "从者等级" }), "120");
    expect(screen.getByRole("spinbutton", { name: "从者等级" })).toHaveValue(120);
    expect(screen.getByRole("spinbutton", { name: "星图分值" })).toBeInTheDocument();
    expect(screen.queryByRole("spinbutton", { name: "冠位星图分值" })).not.toBeInTheDocument();
    await user.type(screen.getByRole("spinbutton", { name: "星图分值" }), "40");

    await user.click(screen.getByRole("button", { name: "宝具等级" }));
    await user.click(await screen.findByRole("radio", { name: "2" }));
    await user.click(screen.getByRole("button", { name: "确认" }));
    await user.click(screen.getByRole("button", { name: "持有技能 1" }));
    await user.click(await screen.findByRole("radio", { name: "10" }));
    await user.click(screen.getByRole("button", { name: "确认" }));
    await user.click(screen.getByRole("button", { name: "应用并关闭" }));

    expect(onUpdateActiveProject).toHaveBeenCalledWith(
      expect.objectContaining({
        supportServantLevelMin: 120,
        supportStarMapScoreMin: 40,
        supportGrandStarMapScoreMin: null,
        supportNoblePhantasmLevelMin: 2,
        supportSkillLevelMins: [10, null, null],
        supportAppendSkillLevelMins: [null, null, null, null, null],
      })
    );
  });


  it("shows and persists both score thresholds for grand support", async () => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{ ...PROJECT, supportGrandMode: true }}
        onUpdateActiveProject={onUpdateActiveProject}
      />
    );

    await user.click(screen.getByRole("button", { name: "助战筛选设置" }));
    await user.type(screen.getByRole("spinbutton", { name: "星图分值" }), "62");
    await user.type(screen.getByRole("spinbutton", { name: "冠位星图分值" }), "16");
    await user.click(screen.getByRole("button", { name: "应用并关闭" }));

    expect(onUpdateActiveProject).toHaveBeenCalledWith(
      expect.objectContaining({
        supportStarMapScoreMin: 62,
        supportGrandStarMapScoreMin: 16,
      })
    );
  });


  it("renders configured support requirements and opens settings from the summary", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportNoblePhantasmLevelMin: 2,
          supportSkillLevelMins: [10, null, 9],
          supportAppendSkillLevelMins: [null, 10, null, null, null],
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.getByText("宝具 ≥2")).toBeInTheDocument();
    expect(screen.getByLabelText("持有技能 1 至少 10 级")).toBeInTheDocument();
    expect(screen.getByLabelText("追加技能 2 至少 10 级")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "助战筛选设置" })
    ).not.toBeInTheDocument();

    await user.click(screen.getByLabelText("编辑助战筛选设置"));
    expect(await screen.findByRole("dialog")).toHaveTextContent("助战筛选设置");
  });


  it("separates servant level from the score threshold row", () => {
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportGrandMode: true,
          supportServantLevelMin: 100,
          supportStarMapScoreMin: 62,
          supportGrandStarMapScoreMin: 16,
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    const scoreRow = document.querySelector(".support-requirement-score-row");
    expect(scoreRow).not.toBeNull();
    expect(document.querySelector(".formation-levels-stats")).toHaveTextContent("Lv.100");
    expect(scoreRow).not.toHaveTextContent("Lv.100");
    expect(scoreRow).toHaveTextContent("星图 62");
    expect(scoreRow).toHaveTextContent("冠位 16");
    expect(scoreRow?.querySelectorAll(".support-requirement-chip")).toHaveLength(2);
  });


  it.each([false, true])("shows grand score filters only while grand mode is %s", (grandMode) => {
    renderWithTheme(<ContentGrid servants={SERVANTS} craftEssences={CES} slots={buildSlots()}
      onSlotsChange={vi.fn()} activeProject={{ ...PROJECT, supportGrandMode: grandMode, supportGrandStarMapScoreMin: 16 }}
      onUpdateActiveProject={vi.fn()} />);
    if (grandMode) {
      expect(screen.getByLabelText("冠位至少 16")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "助战筛选设置" })).not.toBeInTheDocument();
    } else {
      expect(screen.queryByLabelText("冠位至少 16")).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "助战筛选设置" })).toBeInTheDocument();
      expect(document.querySelector(".support-requirement-summary")).toBeNull();
    }
  });


  it("toggles grand support mode from the support slot", async () => {
    const user = userEvent.setup();
    const onUpdateActiveProject = vi.fn();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={PROJECT}
        onUpdateActiveProject={onUpdateActiveProject}
      />
    );

    await user.click(screen.getByRole("button", { name: "开启冠位模式" }));

    expect(onUpdateActiveProject).toHaveBeenCalledWith(
      expect.objectContaining({
        supportGrandMode: true,
        supportGrandCraftEssenceIds: [null, null, null],
      })
    );
  });

  it("shows the owned Grand switch only on an occupied card and restores all three positions", async () => {
    const user = userEvent.setup();
    const onUpdateOwnedGrandSlot = vi.fn().mockResolvedValue(undefined);
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH, craftEssence: CES[0] };
    const grid = (enabled: boolean) => <ContentGrid
      servants={SERVANTS} craftEssences={CES} slots={slots}
      onSlotsChange={vi.fn()} onUpdateActiveProject={vi.fn()} onUpdateOwnedGrandSlot={onUpdateOwnedGrandSlot}
      activeProject={{ ...PROJECT, slots: PROJECT.slots.map((slot, index) => index === 0 ? {
        ...slot, servantId: MASH.id, ownedGrandMode: enabled,
        ownedGrandBondCraftEssenceId: 2, ownedGrandCraftEssenceId: 1,
      } : slot) }}
    />;
    const { container, rerender } = renderWithTheme(grid(false));
    const cards = container.querySelectorAll<HTMLElement>(".slot-card");
    const owned = within(cards[0]);
    expect(within(cards[1]).queryByRole("button", { name: /冠位模式/ })).not.toBeInTheDocument();
    await user.click(owned.getByRole("button", { name: "开启冠位模式" }));
    expect(onUpdateOwnedGrandSlot).toHaveBeenLastCalledWith("p1", "slot-0", MASH.id, { type: "mode", enabled: true });
    rerender(grid(true));
    expect(owned.getByLabelText("普通礼装：Kaleidoscope")).toBeInTheDocument();
    expect(owned.getByLabelText("羁绊礼装：Black Grail")).toBeInTheDocument();
    expect(owned.getByLabelText("冠位礼装：Kaleidoscope")).toBeInTheDocument();
    await user.click(owned.getByRole("button", { name: "关闭冠位模式" }));
    expect(onUpdateOwnedGrandSlot).toHaveBeenLastCalledWith("p1", "slot-0", MASH.id, { type: "mode", enabled: false });
    rerender(grid(false));
    expect(owned.queryByLabelText("羁绊礼装：Black Grail")).not.toBeInTheDocument();
    rerender(grid(true));
    expect(owned.getByLabelText("羁绊礼装：Black Grail")).toBeInTheDocument();
  });

  it("selects and clears owned Grand CEs independently without support filters or alternatives", async () => {
    const user = userEvent.setup();
    const onUpdateOwnedGrandSlot = vi.fn().mockResolvedValue(undefined);
    const onSlotsChange = vi.fn();
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: MASH, craftEssence: CES[0] };
    const { container } = renderWithTheme(<ContentGrid
      servants={SERVANTS} craftEssences={CES} slots={slots} onSlotsChange={onSlotsChange}
      onUpdateActiveProject={vi.fn()} onUpdateOwnedGrandSlot={onUpdateOwnedGrandSlot}
      activeProject={{ ...PROJECT, supportServantId: ALTRIA_CASTER.id, slots: PROJECT.slots.map((slot, index) =>
        index === 0 ? { ...slot, servantId: MASH.id, ownedGrandMode: true, ownedGrandCraftEssenceId: 1 } : slot,
      ) }}
    />);
    const owned = within(container.querySelector<HTMLElement>(".slot-card")!);
    expect(owned.queryByRole("button", { name: /^新增/ })).not.toBeInTheDocument();
    await user.click(owned.getByLabelText("选择羁绊礼装"));
    let dialog = screen.getByRole("dialog", { name: "选择礼装" });
    expect(useCraftEssencePickerData).toHaveBeenCalledWith(CES, true, MASH.id);
    expect(within(dialog).queryByText("满破礼装")).not.toBeInTheDocument();
    await user.click(within(dialog).getByText("Black Grail"));
    expect(onUpdateOwnedGrandSlot).toHaveBeenLastCalledWith("p1", "slot-0", MASH.id, {
      type: "bondCraftEssence", craftEssenceId: 2,
    });

    await user.click(owned.getByLabelText("冠位礼装：Kaleidoscope"));
    dialog = screen.getByRole("dialog", { name: "选择礼装" });
    await user.click(within(dialog).getByText("Black Grail"));
    expect(onUpdateOwnedGrandSlot).toHaveBeenLastCalledWith("p1", "slot-0", MASH.id, {
      type: "grandCraftEssence", craftEssenceId: 2,
    });
    await user.click(owned.getByRole("button", { name: "清除冠位礼装" }));
    expect(onUpdateOwnedGrandSlot).toHaveBeenLastCalledWith("p1", "slot-0", MASH.id, {
      type: "grandCraftEssence", craftEssenceId: null,
    });

    await user.click(owned.getByLabelText("普通礼装：Kaleidoscope"));
    dialog = screen.getByRole("dialog", { name: "选择礼装" });
    await user.click(within(dialog).getByText("Black Grail"));
    expect(onSlotsChange.mock.lastCall?.[0][0]).toMatchObject({ craftEssence: CES[1], craftEssences: [CES[1]] });
    expect(onUpdateOwnedGrandSlot).toHaveBeenCalledTimes(3);
  });

  it("can clear either owned Grand CE after switching to a catalog without it", async () => {
    const user = userEvent.setup();
    const onUpdateOwnedGrandSlot = vi.fn().mockResolvedValue(undefined);
    const slots = buildSlots();
    slots[0] = { ...slots[0], servant: ALTRIA_SABER };
    const project = {
      ...PROJECT,
      slots: PROJECT.slots.map((slot, index) => index === 0 ? {
        ...slot, servantId: ALTRIA_SABER.id, ownedGrandMode: true,
        ownedGrandBondCraftEssenceId: 2, ownedGrandCraftEssenceId: 2223,
      } : slot),
    };
    const regionalCatalog: CraftEssence[] = [
      ...CES, { id: 2223, rarity: 5, category: "normal", name: "固有时制御" },
    ];
    const grid = (catalog: CraftEssence[]) => <ContentGrid
      servants={[ALTRIA_SABER]} craftEssences={catalog} slots={slots}
      onSlotsChange={vi.fn()} onUpdateActiveProject={vi.fn()}
      onUpdateOwnedGrandSlot={onUpdateOwnedGrandSlot} activeProject={project}
    />;
    const { container, rerender } = renderWithTheme(grid(regionalCatalog));
    const owned = within(container.querySelector<HTMLElement>(".slot-card")!);
    expect(owned.getByRole("button", { name: "羁绊礼装：Black Grail" })).toBeVisible();
    expect(owned.getByRole("button", { name: "冠位礼装：固有时制御" })).toBeVisible();

    rerender(grid(CES.slice(0, 1)));
    expect(owned.getByRole("button", { name: "羁绊礼装：未识别 #2" })).toBeVisible();
    expect(owned.getByRole("button", { name: "冠位礼装：未识别 #2223" })).toBeVisible();
    await user.click(owned.getByRole("button", { name: "清除冠位礼装" }));
    await user.click(owned.getByRole("button", { name: "清除羁绊礼装" }));
    expect(onUpdateOwnedGrandSlot.mock.calls).toEqual([
      ["p1", "slot-0", ALTRIA_SABER.id, { type: "grandCraftEssence", craftEssenceId: null }],
      ["p1", "slot-0", ALTRIA_SABER.id, { type: "bondCraftEssence", craftEssenceId: null }],
    ]);
  });

  it("renders only the stats row when only NP is configured", () => {
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportNoblePhantasmLevelMin: 5,
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.getByLabelText("宝具至少 5 级")).toHaveTextContent(/^宝具 5$/);
    expect(screen.queryByLabelText("持有技能 1 任意等级")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("持有技能 2 任意等级")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("持有技能 3 任意等级")).not.toBeInTheDocument();
    expect(
      screen.queryByLabelText("追加技能 1 任意等级"),
    ).not.toBeInTheDocument();
  });


  it("hides the append row when unconfigured", () => {
    // NP / owned skills set, append untouched: the append row should
    // not render any placeholder chips since there's nothing real to
    // align against in that row.
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportNoblePhantasmLevelMin: 4,
          supportSkillLevelMins: [10, null, null],
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.getByLabelText("持有技能 1 至少 10 级")).toBeInTheDocument();
    expect(
      screen.queryByLabelText("追加技能 1 任意等级"),
    ).not.toBeInTheDocument();
  });


  it("styles skill level picker options by requirement threshold", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <ContentGrid
        servants={SERVANTS}
        craftEssences={CES}
        slots={buildSlots()}
        onSlotsChange={vi.fn()}
        activeProject={{
          ...PROJECT,
          supportSkillLevelMins: [5, null, null],
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    await user.click(screen.getByLabelText("编辑助战筛选设置"));
    await user.click(screen.getByRole("button", { name: "持有技能 1" }));

    const picker = await screen.findByRole("radiogroup", { name: "技能等级选择" });
    const pickerScope = within(picker);
    expect(pickerScope.getByRole("radio", { name: "4" })).toHaveClass("hint");
    expect(pickerScope.getByRole("radio", { name: "5" })).toHaveClass("current");
    expect(pickerScope.getByRole("radio", { name: "6" })).toHaveClass("meets");
  });


  it("uses threshold picker styling for noble phantasm levels", async () => {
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
        }}
        onUpdateActiveProject={vi.fn()}
      />
    );

    expect(screen.getByLabelText("宝具至少 3 级")).toHaveTextContent(/^宝具 ≥3$/);
    await user.click(screen.getByLabelText("编辑助战筛选设置"));
    const npButton = screen.getByRole("button", { name: "宝具等级" });
    expect(npButton).toHaveTextContent(/^≥ 3$/);
    await user.click(npButton);
    const npPicker = await screen.findByRole("radiogroup", {
      name: "宝具等级选择",
    });
    const pickerScope = within(npPicker);
    expect(pickerScope.queryByRole("radio", { name: "6" })).not.toBeInTheDocument();
    expect(pickerScope.getByRole("radio", { name: "2" })).toHaveClass("hint");
    expect(pickerScope.getByRole("radio", { name: "3" })).toHaveClass("current");
    expect(pickerScope.getByRole("radio", { name: "4" })).toHaveClass("meets");
  });
});
