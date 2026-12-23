import { useState } from "react";
import { Theme } from "@radix-ui/themes";
import { screen, type RenderOptions } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { SupportRequirementSummary, SupportSettingsDialog } from "../SupportSettingsDialog";
import type { Project } from "../../../types/project";

const PROJECT: Project = {
  id: "support-drawer",
  name: "测试队伍",
  supportServantId: null,
  slots: [],
  repeatMission: false,
  supportServantLevelMin: 100,
  supportStarMapScoreMin: 40,
  supportNoblePhantasmLevelMin: 3,
  supportSkillLevelMins: [5, null, 10],
  supportAppendSkillLevelMins: [null, 10, null, null, null],
};

function mount(project = PROJECT, options?: RenderOptions) {
  const onConfirm = vi.fn();
  const onCraftEssenceOpen = vi.fn();
  function Harness() {
    const [open, setOpen] = useState(true);
    return <>
      <button onClick={() => setOpen(true)}>重新打开设置</button>
      {open && <SupportSettingsDialog open={open} project={project} servant={null} portraitSrc={null} slotNumber={3}
        craftEssenceGroups={[{ count: 1, images: [] }, { count: 1, images: [] }, { count: 0, images: [] }, { count: 2, images: [] }]}
        onCraftEssenceOpen={onCraftEssenceOpen} onOpenChange={setOpen} onConfirm={onConfirm} />}
    </>;
  }
  renderWithTheme(<Harness />, options);
  return { onConfirm, onCraftEssenceOpen, user: userEvent.setup() };
}

describe("SupportSettingsDialog", () => {
  describe.each(["light", "dark"] as const)("NP filter in %s mode", appearance => {
    const options: RenderOptions = {
      wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
    };
    it.each([
      [null, "任意", "宝具 -"],
      [1, "≥ 1", "宝具 ≥1"],
      [3, "≥ 3", "宝具 ≥3"],
      [4, "≥ 4", "宝具 ≥4"],
      [5, "5", "宝具 5"],
    ] as const)("shows and preserves NP minimum %s", async (level, button, chip) => {
      renderWithTheme(
        <SupportRequirementSummary grandMode={false} servantLevel={null} starMapScore={null}
          grandStarMapScore={null} npLevel={level} skillLevels={[5, null, null]}
          appendSkillLevels={[null, null, null, null, null]} onOpen={vi.fn()} />,
        options
      );
      expect(screen.getByText(chip)).toBeVisible();
      const { user, onConfirm } = mount({ ...PROJECT, supportNoblePhantasmLevelMin: level }, options);
      expect(screen.getByRole("button", { name: "宝具等级" }).textContent).toBe(button);
      await user.click(screen.getByRole("button", { name: "应用并关闭" }));
      expect(onConfirm).toHaveBeenCalledWith(expect.objectContaining({ npLevel: level }));
    });
  });

  it("names unpinned support as any servant", () => {
    mount();
    expect(screen.getByText("从者不限")).toBeVisible();
    expect(screen.queryByText("未选择支援从者")).not.toBeInTheDocument();
  });

  it.each(["close", "escape"])("discards unapplied drafts on %s", async (method) => {
    const { user, onConfirm } = mount();
    await user.clear(screen.getByRole("spinbutton", { name: "从者等级" }));
    await user.type(screen.getByRole("spinbutton", { name: "从者等级" }), "120");
    await user.click(screen.getByRole("switch", { name: "冠位从者" }));
    if (method === "close") await user.click(screen.getByRole("button", { name: "关闭助战筛选设置" }));
    else await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(onConfirm).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "重新打开设置" }));
    expect(screen.getByRole("spinbutton", { name: "从者等级" })).toHaveValue(100);
    expect(screen.getByRole("switch", { name: "冠位从者" })).not.toBeChecked();
  });

  it("applies grand mode and its conditional threshold together", async () => {
    const { user, onConfirm } = mount();
    expect(screen.queryByRole("spinbutton", { name: "冠位星图分值" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("switch", { name: "冠位从者" }));
    await user.type(screen.getByRole("spinbutton", { name: "冠位星图分值" }), "16");
    expect(onConfirm).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "应用并关闭" }));
    expect(onConfirm).toHaveBeenCalledWith(expect.objectContaining({ grandMode: true, grandStarMapScore: 16, skillLevels: [5, null, 10] }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("steps skill drafts between unrestricted and level 1 without exceeding level 10", async () => {
    const { user, onConfirm } = mount();
    expect(screen.getByRole("button", { name: "降低持有技能 2等级" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "提高持有技能 3等级" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "提高持有技能 2等级" }));
    expect(screen.getByRole("button", { name: "持有技能 2" })).toHaveTextContent("1");
    await user.click(screen.getByRole("button", { name: "降低持有技能 2等级" }));
    expect(screen.getByRole("button", { name: "持有技能 2" })).toHaveTextContent("—");
    await user.click(screen.getByRole("button", { name: "提高追加技能 1等级" }));
    await user.click(screen.getByRole("button", { name: "应用并关闭" }));
    expect(onConfirm).toHaveBeenCalledWith(expect.objectContaining({ skillLevels: [5, null, 10], appendSkillLevels: [1, 10, null, null, null] }));
  });

  it("clears filter drafts only when applied", async () => {
    const { user, onConfirm } = mount({ ...PROJECT, supportGrandMode: true, supportGrandStarMapScoreMin: 16, supportClassFilter: "caster" });
    await user.click(screen.getByRole("button", { name: "清空配置" }));
    expect(onConfirm).not.toHaveBeenCalled();
    expect(screen.getByRole("spinbutton", { name: "从者等级" })).toHaveValue(null);
    await user.click(screen.getByRole("button", { name: "应用并关闭" }));
    expect(onConfirm).toHaveBeenCalledWith({ grandMode: true, supportClassFilter: null, servantLevel: null, starMapScore: null, grandStarMapScore: null, npLevel: null, skillLevels: [null, null, null], appendSkillLevels: [null, null, null, null, null] });
  });

  it("shows and persists preferred support class filter for unpinned non-grand support", async () => {
    const { user, onConfirm } = mount({ ...PROJECT, supportClassFilter: "caster" });
    const trigger = screen.getByRole("combobox", { name: "筛选职阶" });
    expect(trigger).toHaveTextContent("术阶 (Caster)");
    await user.click(screen.getByRole("button", { name: "应用并关闭" }));
    expect(onConfirm).toHaveBeenCalledWith(expect.objectContaining({ supportClassFilter: "caster" }));
  });

  it("keeps the Grand list by default and saves an explicit mixed-list tab", async () => {
    const { user, onConfirm } = mount({ ...PROJECT, supportGrandMode: true });
    expect(screen.getByText(/终章柱子战等混搭助战/)).toBeVisible();
    const trigger = screen.getByRole("combobox", { name: "筛选职阶" });
    expect(trigger).toHaveTextContent("不切换");
    await user.click(trigger);
    await user.click(screen.getByRole("option", { name: /狂阶/ }));
    await user.click(screen.getByRole("button", { name: "应用并关闭" }));
    expect(onConfirm).toHaveBeenCalledWith(expect.objectContaining({ grandMode: true, supportClassFilter: "berserker" }));
  });

  it("opens the selected grand CE group from the combined summary", async () => {
    const { user, onCraftEssenceOpen, onConfirm } = mount({ ...PROJECT, supportGrandMode: true });
    expect(screen.getByRole("button", { name: "配置冠位助战礼装" })).toHaveTextContent("2/3 已配置");
    await user.click(screen.getByRole("button", { name: "配置冠位助战礼装" }));
    await user.click(screen.getByRole("menuitem", { name: "羁绊礼装" }));
    expect(onCraftEssenceOpen).toHaveBeenCalledWith(1, true);
    expect(onConfirm).not.toHaveBeenCalled();
  });
});
