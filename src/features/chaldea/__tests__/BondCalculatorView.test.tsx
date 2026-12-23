import { Theme } from "@radix-ui/themes";
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { BondCalculatorView } from "../BondCalculatorView";
import { ChaldeaAccountView } from "../ChaldeaAccountView";
import { snapshot } from "./fixtures";

const original = vi.mocked(invoke).getMockImplementation()!;
const target = { level: 9, remaining: 9000, runs: 2, sq: 3 };
const row = {
  atlasId: 100100, collectionNo: 2, name: "阿尔托莉雅", slot: null, level: 8, points: 1261000,
  cap: 10, perRunBond: 5887, ceBonusBps: 1000, guidanceBps: 2500, positionPct: 124,
  next: target, nextSq: target, nine: target, ten: target, currentCap: target, fifteen: target,
  sqToCap: 3, sqToFifteen: 153, target, nearDreamfire: true,
};
let synced = false;
const saved = { id: "team", name: "周回队", slots: [], bondRotation: { enabled: false, targetBondLevel: 9, slots: [{ slotId: "slot-5", candidates: [2] }] } };
beforeEach(() => {
  synced = false;
  vi.mocked(invoke).mockReset().mockImplementation(async (cmd, args) => {
    switch (cmd) {
      case "list_projects": return [saved];
      case "get_bond_calculator_presets": return {
        presets: [{ id: "grand-7", label: "冠位钻研战 Ⅶ", baseBond: 4748 }],
        quests: [{ questId: 93000001, label: "冬木", baseBond: 25 }],
        servants: [{ atlasId: 100100, collectionNo: 2, rarity: 5, name: row.name }],
      };
      case "calculate_bond_plan": return { rows: [{ ...row, capped: synced }], startingSupport: synced, hasSnapshot: synced, warnings: [] };
      case "get_battle_maintenance_settings": return { rotationOptions: { slots: [
        { slotId: "slot-3", slotIndex: 2, name: "助战", lockedReason: "助战不参与轮换" },
        { slotId: "slot-5", slotIndex: 4, name: "后排", lockedReason: null },
      ] } };
      case "suggest_bond_rotation_candidates": return [row, { ...row, name: "候补乙", atlasId: 100200, collectionNo: 3 }];
      case "apply_suggested_bond_rotation_candidates": return saved;
      default: throw new Error(`Unexpected command ${cmd} ${String(args)}`);
    }
  });
});
afterEach(() => { vi.mocked(invoke).mockReset().mockImplementation(original); });

it.each(["light", "dark"] as const)("calculates a manual row without sync and sends basis points in %s mode", async appearance => {
  const user = userEvent.setup();
  renderWithTheme(<Theme appearance={appearance}><BondCalculatorView /></Theme>);
  expect(await screen.findByText(/手动导入抓包或同步迦勒底/)).toBeVisible();
  expect(screen.getByRole("table", { name: "羁绊里程碑" })).toHaveTextContent("153 石");
  fireEvent.change(screen.getByLabelText("国服关卡检索"), { target: { value: "冬木" } });
  await user.click(await screen.findByRole("button", { name: /冬木/ }));
  expect(screen.getByLabelText("基础羁绊")).toHaveValue(25);
  for (const [name, value] of [["当前羁绊等级", "8"], ["累计羁绊点", "1261000"], ["礼装总加成 %", "12.5"], ["额外活动加成 %", "8"], ["梦火的引导数", "1"]]) {
    fireEvent.change(screen.getByLabelText(name), { target: { value } });
  }
  await user.click(screen.getByRole("switch", { name: "星见茶壶 ×2" }));
  await user.click(screen.getByRole("switch", { name: "前排助战 +4%" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("calculate_bond_plan", { request: {
    projectId: null, baseBond: 25,
    bonuses: { ceBonusBps: 1250, guidanceCount: 1, extraBonusBps: 800, teapot: true, startingSupport: true },
    manual: { atlasId: 100100, level: 8, points: 1261000, bondLimitExtensions: 0, frontline: true },
  } }));
  expect(screen.queryByText("高收益羁绊候补推荐")).toBeNull();
});

it("displays caps and saves exactly the requested candidates by slot ID", async () => {
  synced = true;
  const user = userEvent.setup(), onProjectSaved = vi.fn();
  renderWithTheme(<BondCalculatorView activeProjectId="team" onCommand={async (_id, _keys, run) => { const result = await run(saved); onProjectSaved(result); return result; }} />);
  expect(await screen.findByText("已满上限")).toBeVisible();
  expect(await screen.findByRole("table", { name: "羁绊候补" })).toHaveTextContent("下一级可开梦火");
  expect(invoke).toHaveBeenCalledWith("suggest_bond_rotation_candidates", expect.objectContaining({ projectId: "team", slotId: "slot-5", strategy: "fastestSq", targetBondLevel: null }));
  await user.click(screen.getByLabelText("推荐排序"));
  await user.click(await screen.findByRole("option", { name: "最高单场产石" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("suggest_bond_rotation_candidates", expect.objectContaining({ strategy: "efficiency" })));
  fireEvent.change(screen.getByLabelText("推荐人数"), { target: { value: "1" } });
  await user.click(screen.getByRole("button", { name: "加入候补" }));
  expect(invoke).toHaveBeenCalledWith("apply_suggested_bond_rotation_candidates", {
    projectId: "team", slotId: "slot-5", strategy: "efficiency", limit: 1,
    targetBondLevel: null, baseBond: 4748, bonuses: expect.any(Object),
  });
  expect(onProjectSaved).toHaveBeenCalledWith(saved);
  expect(await screen.findByRole("status")).toHaveTextContent("自动轮换未开启");
});

it("inherits the team's nine-bond threshold in all three recommendation modes", async () => {
  synced = true;
  const user = userEvent.setup();
  renderWithTheme(<BondCalculatorView activeProjectId={saved.id} onCommand={(_id, _keys, run) => run(saved)} />);
  expect(saved.bondRotation.targetBondLevel).toBe(9);
  for (const [strategy, label] of [
    ["fastestSq", "最快出石"], ["closest", "最快满绊/9绊"], ["efficiency", "最高单场产石"],
  ]) {
    if (strategy !== "fastestSq") {
      await user.click(screen.getByLabelText("推荐排序"));
      await user.click(await screen.findByRole("option", { name: label }));
    }
    const table = await screen.findByRole("table", { name: "羁绊候补" });
    expect(invoke).toHaveBeenCalledWith("suggest_bond_rotation_candidates", expect.objectContaining({
      strategy, projectId: saved.id, slotId: "slot-5", targetBondLevel: null,
    }));
    expect(table).toHaveTextContent("8 / 10 绊");
    expect(table).not.toHaveTextContent("9 / 10 绊");
  }
});

it("passes the same explicit ten-bond request to Rust for preview and saving on a nine-bond team", async () => {
  synced = true;
  const user = userEvent.setup();
  renderWithTheme(<BondCalculatorView activeProjectId={saved.id} onCommand={(_id, _keys, run) => run(saved)} />);
  await screen.findByRole("table", { name: "羁绊候补" });
  await user.click(screen.getByLabelText("推荐排序"));
  await user.click(await screen.findByRole("option", { name: "最快满绊/9绊" }));
  await user.click(screen.getByLabelText("推荐目标"));
  await user.click(await screen.findByRole("option", { name: "10 绊" }));
  const table = await screen.findByRole("table", { name: "羁绊候补" });
  expect(table).toHaveTextContent("9 绊");
  const args = { projectId: saved.id, slotId: "slot-5", strategy: "closest",
    targetBondLevel: 10, baseBond: 4748, bonuses: expect.any(Object) };
  expect(invoke).toHaveBeenCalledWith("suggest_bond_rotation_candidates", args);
  await user.click(screen.getByRole("button", { name: "加入候补" }));
  expect(invoke).toHaveBeenCalledWith("apply_suggested_bond_rotation_candidates", { ...args, limit: 3 });
});

it("opens directly on the bond calculator and can return to the overview", async () => {
  const user = userEvent.setup();
  renderWithTheme(<ChaldeaAccountView snapshot={snapshot} initialCalculator />);
  expect(screen.getByRole("tab", { name: "羁绊" })).toHaveAttribute("aria-selected", "true");
  expect(await screen.findByRole("table", { name: "羁绊里程碑" })).toBeVisible();
  await user.click(screen.getByRole("radio", { name: "羁绊总览" }));
  expect(within(screen.getByRole("region", { name: "羁绊" })).getByText("羁绊等级")).toBeVisible();
});
