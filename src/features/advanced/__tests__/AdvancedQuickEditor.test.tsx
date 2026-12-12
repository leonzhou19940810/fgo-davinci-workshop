import { describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { commandEditorDevBridge } from "../../../commandEditorDevMock";
import { AdvancedCommandEditor } from "../AdvancedCommandEditor";
import type { AdvancedBattleScene } from "../../../types/command";
import type { Servant } from "../../../types/servant";
import type { GrandClassDefinition } from "../../../types/project";

const party: Servant[] = [10, 20, 30].map((id, index) => ({
  id, variantKey: String(id), name_cn: ["甲", "乙", "丙"][index],
  name_jp: "", name_en: "", class: "saber", rarity: 5,
}));

const casterDefinition: GrandClassDefinition = {
  id: "caster", label: "术阶冠位", servantClass: "Caster", cardPriorityEnabled: false,
  roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }],
  autoOrderChangeRoles: [], validationMessage: "术阶戴冠战需要选择主冠位，副冠位可选",
};

function configuredScene(): AdvancedBattleScene {
  return {
    id: "grand-scene", enemyTarget: "enemy_2", grandAutoOrderChange: false,
    mainOutput: { servant: "servant_1", servantId: 10, outputType: "np", npCard: "arts" },
    commandConditions: [{ slot: 0, servant: "servant_2", servantId: 20, suit: "arts", minCritChance: 70 }],
    controlActions: [{ type: "equipment", id: "control", skill: "skill_3", target: "servant_1" }],
    turns: [{
      id: "grand-turn-1",
      actions: [
        { type: "servant", id: "skill", servant: "servant_1", servantId: 10, skill: "skill_1", target: "servant_2", targetServantId: 20 },
        { type: "enemyTarget", id: "target", target: "enemy_3" },
      ],
      grandCardStrategy: { chainPriority: ["mainReadyNp", "fallback"], customRules: [] },
    }],
    rules: [{
      id: "legacy-rule", npConditionGroups: [{ id: "np-condition", slots: [{ servant: "servant_1", servantId: 10, ready: true }] }],
      commandConditionGroups: [],
      actions: [{ type: "attack", id: "legacy-np", card: "np_1", servantId: 10 }],
    }],
  };
}

function mockEditor(scene = configuredScene()) {
  let saved = [structuredClone(scene)];
  const bridge = commandEditorDevBridge(async (command, args) => {
    if (command === "load_advanced_battle_scenes") return structuredClone(saved);
    if (command === "save_advanced_battle_scenes") {
      saved = structuredClone(args.scenes as AdvancedBattleScene[]);
      return null;
    }
    if (command === "get_servant_skill_targeting") return [{ servantCollectionNo: 10, skillNum: 2, skillId: 2, targetingMode: "needsTarget", funcTargetTypes: ["ptOne"] }];
    return [];
  });
  vi.mocked(invoke).mockImplementation(((command: string, args?: Record<string, unknown>) => bridge(command, args ?? {})) as typeof invoke);
  return () => saved[0];
}

function mutations() {
  return vi.mocked(invoke).mock.calls.filter(([command]) => command === "mutate_command_editor");
}

describe("AdvancedCommandEditor quick mode", () => {
  it("shows the bound caster crown role without requiring a second selection in quick mode", async () => {
    mockEditor();
    const onGrandServantsChange = vi.fn();
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={party}
      grandServants={[{ slotIndex: 0, servantId: 10, isSupport: false, role: "main", npCard: "auto", priority: "damage", formationLinked: true }]}
      grandClassDefinition={casterDefinition} onGrandServantsChange={onGrandServantsChange} />);
    await screen.findByRole("group", { name: "快捷宝具" });
    const roles = screen.getByRole("group", { name: "冠位输出角色" });
    expect(roles).toHaveTextContent("主冠位");
    expect(roles).toHaveTextContent("甲");
    expect(roles).toHaveTextContent("自有 · 随编队");
    expect(screen.queryByRole("button", { name: "选择主冠位" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "选择副冠位" })).not.toBeInTheDocument();
    expect(onGrandServantsChange).not.toHaveBeenCalled();
    expect(mutations()).toHaveLength(0);
  });

  it("keeps team-shared owned/support roles visible across turns without changing skills, NPs or role bindings", async () => {
    const user = userEvent.setup();
    const original = configuredScene();
    original.turns!.push({ id: "second", actions: [], grandCardStrategy: { customRules: [] } });
    const saved = mockEditor(original);
    const members = [
      { memberId: "own", servant: party[0], isSupport: false },
      { memberId: "support", servant: party[0], isSupport: true },
      { memberId: "third", servant: party[2], isSupport: false },
    ];
    const onGrandServantsChange = vi.fn();
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={members.map(member => member.servant)} partyMembers={members}
      grandClassDefinition={casterDefinition} grandServants={[
        { memberId: "own", slotIndex: 0, servantId: 10, isSupport: false, role: "main", npCard: "auto", priority: "damage", formationLinked: true },
        { memberId: "support", slotIndex: 1, servantId: 10, isSupport: true, role: "deputy", npCard: "arts", priority: "damage" },
      ]} onGrandServantsChange={onGrandServantsChange} />);
    await screen.findByRole("group", { name: "快捷宝具" });
    let summary = screen.getByRole("group", { name: "冠位输出角色" });
    expect(within(summary).getAllByText("甲")).toHaveLength(2);
    expect(summary).toHaveTextContent("主冠位甲自有 · 随编队");
    expect(summary).toHaveTextContent("副冠位甲助战");
    await user.click(screen.getByRole("button", { name: "冠位战 · 2T" }));
    summary = screen.getByRole("group", { name: "冠位输出角色" });
    expect(summary).toHaveTextContent("主冠位甲自有 · 随编队");
    expect(summary).toHaveTextContent("副冠位甲助战");
    expect(saved()).toEqual(original);
    expect(onGrandServantsChange).not.toHaveBeenCalled();
    expect(mutations()).toHaveLength(0);
  });

  it("keeps the inherited binding visible after an advanced override fails to save", async () => {
    const user = userEvent.setup();
    const original = configuredScene();
    const saved = mockEditor(original);
    const onGrandServantsChange = vi.fn().mockRejectedValue(new Error("模拟保存失败"));
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={party} grandClassDefinition={casterDefinition}
      grandServants={[{ slotIndex: 0, servantId: 10, isSupport: false, role: "main", npCard: "auto", priority: "damage", formationLinked: true }]}
      onGrandServantsChange={onGrandServantsChange} />);
    await user.click(await screen.findByRole("button", { name: "冠位高级设置" }));
    await user.click(screen.getByRole("combobox", { name: "主冠位宝具颜色" }));
    await user.click(screen.getByRole("option", { name: "蓝卡" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("模拟保存失败");
    expect(onGrandServantsChange).toHaveBeenCalledWith([expect.objectContaining({ role: "main", npCard: "arts", slotIndex: 0 })]);
    expect(onGrandServantsChange.mock.calls[0][0][0]).not.toHaveProperty("formationLinked");
    await user.click(screen.getByRole("button", { name: "快捷编排" }));
    expect(screen.getByRole("group", { name: "冠位输出角色" })).toHaveTextContent("随编队");
    expect(screen.getByRole("alert")).toHaveTextContent("模拟保存失败");
    expect(saved()).toEqual(original);
    expect(mutations()).toHaveLength(0);
  });

  it("opens the skill palette and turn timeline by default while summarizing existing special rules", async () => {
    const scene = configuredScene();
    scene.turns!.push({ id: "turn-2", actions: [{ type: "equipment", id: "second-action", skill: "skill_2", target: null }] });
    mockEditor(scene);
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={party} grandCardPriorityEnabled />);
    expect(await screen.findByRole("group", { name: "简易技能设置" })).toBeInTheDocument();
    const timeline = screen.getByRole("complementary", { name: "战斗时间线" });
    expect(within(timeline).getByRole("button", { name: "冠位战 · 1T" })).toHaveTextContent("甲 技能 1 → 乙");
    expect(within(timeline).getByRole("button", { name: "冠位战 · 2T" })).toHaveTextContent("御主礼装 技能 2");
    expect(screen.getByLabelText("已配置特殊规则")).toHaveTextContent("1 项控制行动 · 1 项启动条件 · 保留 1 条旧版规则 · 已配置主输出 · 固定敌方目标 2");
    expect(screen.getByRole("button", { name: "宝具与出卡策略" })).toBeInTheDocument();
    expect(screen.queryByText("STEPS")).not.toBeInTheDocument();
    expect(mutations()).toHaveLength(0);
  });

  it("copies 1T to 2T with one backend mutation and preserves targets, strategies and special scene data after reopening", async () => {
    const user = userEvent.setup();
    const original = configuredScene();
    const saved = mockEditor(original);
    const mounted = renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={party} grandCardPriorityEnabled />);
    await user.click(await screen.findByRole("button", { name: "复制当前回合" }));
    expect(await screen.findByRole("button", { name: "冠位战 · 2T" })).toHaveAttribute("aria-pressed", "true");
    expect(mutations()).toHaveLength(1);
    expect(mutations()[0][1]).toMatchObject({ advanced: true, wave: 0, turn: 0, mutation: { type: "copyTurn" } });
    const result = saved();
    expect(result.turns).toHaveLength(2);
    expect(result.turns![1].id).not.toBe(result.turns![0].id);
    expect(result.turns![1].actions[0]).toMatchObject({ servantId: 10, skill: "skill_1", target: "servant_2", targetServantId: 20 });
    expect(result.turns![1].grandCardStrategy).toEqual(original.turns![0].grandCardStrategy);
    for (const key of ["rules", "mainOutput", "controlActions", "enemyTarget", "grandAutoOrderChange"] as const) expect(result[key]).toEqual(original[key]);
    expect(result.commandConditions![0]).toEqual(original.commandConditions![0]);
    mounted.unmount();
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={party} grandCardPriorityEnabled />);
    await user.click(await screen.findByRole("button", { name: "冠位战 · 2T" }));
    expect(screen.getByRole("region", { name: "已配置行动" })).toHaveTextContent("甲");
    expect(screen.getByLabelText("已配置特殊规则")).toHaveTextContent("保留 1 条旧版规则");
    expect(mutations()).toHaveLength(1);
  });

  it("navigates advanced settings and returns to quick mode without saving or converting anything", async () => {
    const user = userEvent.setup();
    const original = configuredScene();
    original.turns!.push({ id: "turn-2", actions: [] });
    const saved = mockEditor(original);
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={party} grandCardPriorityEnabled />);
    await user.click(await screen.findByRole("button", { name: "冠位战 · 2T" }));
    await user.click(screen.getByRole("button", { name: "冠位高级设置" }));
    expect(screen.getByText("STEPS")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "基础配置" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "快捷编排" }));
    expect(screen.getByRole("button", { name: "冠位战 · 1T" })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "宝具与出卡策略" }));
    expect(screen.getByRole("heading", { name: "攻击阶段" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "快捷编排" }));
    expect(screen.getByRole("group", { name: "简易技能设置" })).toBeInTheDocument();
    expect(mutations()).toHaveLength(0);
    expect(saved()).toEqual(original);
  });

  it("adds an inline skill target without a popup and retains the turn strategy and scene rules", async () => {
    const user = userEvent.setup();
    const original = configuredScene();
    const saved = mockEditor(original);
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={party} />);
    const source = await screen.findByRole("group", { name: "前排 1 技能" });
    await waitFor(() => expect(within(source).getByRole("button", { name: "技能 2" })).toBeEnabled());
    await user.click(within(source).getByRole("button", { name: "技能 2" }));
    const target = screen.getByRole("group", { name: "选择技能目标" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    await user.click(within(target).getByRole("button", { name: "乙" }));
    await waitFor(() => expect(saved().turns![0].actions).toHaveLength(3));
    expect(saved().turns![0].actions[2]).toMatchObject({ type: "servant", servantId: 10, skill: "skill_2", targetServantId: 20 });
    expect(saved().turns![0].grandCardStrategy).toEqual(original.turns![0].grandCardStrategy);
    expect(saved().rules).toEqual(original.rules);
    expect(saved().controlActions).toEqual(original.controlActions);
    expect(saved().mainOutput).toEqual(original.mainOutput);
    expect(screen.getByRole("button", { name: "宝具与出卡策略" })).toBeInTheDocument();
  });

  it("selects duplicate owned/support NPs directly and retains every other field across copy, reorder and reopen", async () => {
    const user = userEvent.setup();
    const original = configuredScene();
    const complexRule = { id: "complex", name: "指定色卡", slots: [0, 1, 2].map(slotIndex => ({ slotIndex, servantId: party[slotIndex].id, kind: "command" as const, color: "arts" as const })) };
    original.turns![0].grandCardStrategy!.customRules = [complexRule];
    const members = [
      { memberId: "owned", isSupport: false, servant: party[0] },
      { memberId: "support", isSupport: true, servant: party[0] },
      { memberId: "third", isSupport: false, servant: party[2] },
    ];
    const saved = mockEditor(original);
    const props = { projectId: "grand", partyLineup: members.map(member => member.servant), partyMembers: members };
    const mounted = renderWithTheme(<AdvancedCommandEditor {...props} />);
    const palette = await screen.findByRole("group", { name: "快捷宝具" });
    expect(screen.getByText("已有复杂出卡规则；点选宝具会优先于这些规则")).toBeInTheDocument();
    const choices = within(palette).getAllByRole("button", { name: "添加甲宝具" });
    await user.click(choices[1]);
    await waitFor(() => expect(saved().turns![0].grandCardStrategy!.customRules).toHaveLength(2));
    expect(saved().turns![0].grandCardStrategy!.customRules![0].slots[0]).toMatchObject({ memberId: "support", servantId: 10, isSupport: true, kind: "np" });
    await user.click(within(palette).getByRole("button", { name: "添加甲宝具" }));
    await waitFor(() => expect(saved().turns![0].grandCardStrategy!.customRules![0].slots[1].memberId).toBe("owned"));
    expect(screen.getByLabelText("保留出卡规则")).toHaveTextContent("保留 1 条出卡规则");
    await user.click(screen.getByRole("button", { name: "前移宝具 2" }));
    await waitFor(() => expect(saved().turns![0].grandCardStrategy!.customRules![0].slots.map(slot => slot.memberId ?? null)).toEqual(["owned", "support", null]));
    const firstTurn = structuredClone(saved().turns![0]);
    await user.click(screen.getByRole("button", { name: "复制当前回合" }));
    await screen.findByRole("button", { name: "冠位战 · 2T" });
    expect(within(screen.getByRole("group", { name: "快捷宝具" })).getAllByRole("button", { name: "取消甲宝具" })).toHaveLength(2);
    await user.click(screen.getByRole("button", { name: "取消宝具 1" }));
    await waitFor(() => expect(saved().turns![1].grandCardStrategy!.customRules![0].slots[0].memberId).toBe("support"));
    expect(saved().turns![0]).toEqual(firstTurn);
    expect(saved().turns![1].grandCardStrategy!.chainPriority).toEqual(original.turns![0].grandCardStrategy!.chainPriority);
    // Copy renews rule IDs, but never changes their conditions or slot metadata.
    expect(saved().turns![1].grandCardStrategy!.customRules![1].slots).toEqual(complexRule.slots);
    for (const key of ["rules", "mainOutput", "controlActions", "enemyTarget", "grandAutoOrderChange"] as const) expect(saved()[key]).toEqual(original[key]);
    expect(saved().commandConditions![0]).toEqual(original.commandConditions![0]);
    const beforeReopen = structuredClone(saved());
    mounted.unmount();
    renderWithTheme(<AdvancedCommandEditor {...props} />);
    await user.click(await screen.findByRole("button", { name: "冠位战 · 2T" }));
    const reopened = screen.getByRole("group", { name: "快捷宝具" });
    expect(within(reopened).getByRole("button", { name: "取消甲宝具" })).toHaveAttribute("aria-pressed", "true");
    expect(within(reopened).getByRole("button", { name: "添加甲宝具" })).toHaveAttribute("aria-pressed", "false");
    expect(saved()).toEqual(beforeReopen);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    for (const [, args] of mutations()) expect(args).toMatchObject({ advanced: true });
  });

  it("creates a turn override from inherited strategy, follows order change and never overwrites project rules", async () => {
    const user = userEvent.setup();
    const original = configuredScene();
    original.turns![0].grandCardStrategy = undefined;
    original.turns![0].actions = [{ type: "equipment", id: "swap", skill: "skill_3", target: null, orderChange: { front: "servant_1", back: "servant_4" } }];
    const members = [...party, { ...party[0], id: 40, variantKey: "40", name_cn: "丁" }].map((servant, index) => ({ memberId: `m${index}`, servant, isSupport: false }));
    const inherited = { chainPriority: ["fallback" as const], customRules: [{ id: "legacy-ambiguous", name: "任意冠位宝具", slots: [0, 1, 2].map(() => ({ grandServant: true, servantId: null, kind: "np" as const, color: "any" as const })) }] };
    const before = structuredClone(inherited);
    const saved = mockEditor(original);
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={members.map(m => m.servant)} partyMembers={members} grandCardStrategy={inherited} />);
    await user.click(await screen.findByRole("button", { name: "添加丁宝具" }));
    await waitFor(() => expect(saved().turns![0].grandCardStrategy!.customRules).toHaveLength(2));
    expect(saved().turns![0].grandCardStrategy!.customRules![0].slots[0]).toMatchObject({ memberId: "m3", slotIndex: 0, servantId: 40 });
    expect(saved().turns![0].grandCardStrategy!.customRules![1]).toEqual(inherited.customRules[0]);
    expect(inherited).toEqual(before);
    await user.click(screen.getByRole("button", { name: "取消丁宝具" }));
    await waitFor(() => expect(saved().turns![0].grandCardStrategy).toEqual(inherited));
    expect(screen.getByText("已有复杂出卡规则；点选宝具会优先于这些规则")).toBeInTheDocument();
  });

  it("does not mistake an ambiguous legacy NP rule for an unambiguous owned or support choice", async () => {
    const original = configuredScene();
    original.turns![0].grandCardStrategy = { customRules: [{ id: "ambiguous", name: "任意甲", slots: [
      { servantId: 10, kind: "np", color: "any" },
      { servantId: null, kind: "any", color: "any" },
      { servantId: null, kind: "any", color: "any" },
    ] }] };
    const saved = mockEditor(original);
    const members = [{ memberId: "own", servant: party[0], isSupport: false }, { memberId: "sup", servant: party[0], isSupport: true }, { memberId: "other", servant: party[2], isSupport: false }];
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={members.map(m => m.servant)} partyMembers={members} />);
    await screen.findByText("已有复杂出卡规则；点选宝具会优先于这些规则");
    expect(screen.queryByRole("list", { name: "当前回合宝具顺序" })).not.toBeInTheDocument();
    expect(saved()).toEqual(original);
    expect(mutations()).toHaveLength(0);
  });

  it("still supports opening the detailed editor explicitly", async () => {
    mockEditor();
    renderWithTheme(<AdvancedCommandEditor projectId="grand" partyLineup={party} initialEditorMode="detailed" />);
    expect(await screen.findByRole("heading", { name: "基础配置" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "快捷编排" })).toHaveAttribute("aria-pressed", "false");
    expect(mutations()).toHaveLength(0);
  });
});
