

import { describe,expect,it,vi } from "vitest";

import { screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { renderWithTheme } from "../../../test/renderWithTheme";


import type { AdvancedBattleScene,BattleScene,PreparationAction } from "../../../types/command";

import type { MysticCode } from "../../../types/mysticCode";





import { CommandEditor } from "./helpers/CommandEditorHarness";

import { mockInvoke } from "./helpers/CommandEditorFixtures";

import { makeServant } from "./helpers/CommandEditorFixtures";

import { makeScene } from "./helpers/CommandEditorFixtures";

import { selectPreparation } from "./helpers/CommandEditorFixtures";
describe("CommandEditor pagination", () => {


  it("opens and cancels a control-action editor beside its own row", async () => {
    const user = userEvent.setup();
    mockInvoke(async command => command === "load_advanced_battle_scenes" ? [{
      id: "advanced", turns: [{ id: "turn", actions: [] }], rules: [],
      controlActions: [
        { type: "equipment", id: "first", skill: "skill_1", target: null },
        { type: "equipment", id: "last", skill: "skill_2", target: null },
      ],
    }] : []);
    renderWithTheme(<CommandEditor projectId="control-position" advancedMode partyLineup={[makeServant(1, "甲")]} />);
    await user.click(await screen.findByRole("button", { name: /^\d+ 控制行动/ }));
    const row = screen.getByRole("button", { name: "编辑行动 1" }).closest(".battle-action-row")!;
    const next = screen.getByRole("button", { name: "编辑行动 2" }).closest(".battle-action-row")!;
    await user.click(within(row as HTMLElement).getByRole("button", { name: "编辑行动 1" }));
    const draft = screen.getByRole("button", { name: "撤销添加行动" }).closest(".command-inline-draft");
    expect(row.nextElementSibling).toBe(draft);
    expect(draft?.nextElementSibling).toBe(next);
    await user.keyboard("{Escape}");
    expect(row.nextElementSibling).toBe(next);
    expect(screen.queryByRole("button", { name: "撤销添加行动" })).not.toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "mutate_command_editor")).toBe(false);
  });


  describe.each([false, true])("inline edit placement (advanced=%s)", advancedMode => {
    it.each(["guided", "simple"] as const)("keeps the editor beside the selected row throughout the %s edit flow", async skillEditorLayout => {
      const user = userEvent.setup();
      const actions: PreparationAction[] = [
        { type: "equipment", id: "first", skill: "skill_1", target: null },
        { type: "servant", id: "middle", servant: "servant_1", skill: "skill_1", target: null },
        { type: "equipment", id: "last", skill: "skill_3", target: null },
      ];
      mockInvoke(async command => {
        if (command === "load_battle_scenes") {
          const scene = makeScene("normal", "skill_1"); scene.turns[0].preparationActions = actions; return [scene];
        }
        if (command === "load_advanced_battle_scenes") return [{ id: "advanced", turns: [{ id: "turn", actions }], rules: [] }];
        if (command === "get_servant_skill_targeting") return [{ servantCollectionNo: 1, skillNum: 2, skillId: 2000, targetingMode: "needsTarget", funcTargetTypes: ["ptOne"] }];
        return [];
      });
      const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
      renderWithTheme(<CommandEditor projectId="edit-position" advancedMode={advancedMode} partyLineup={[makeServant(1, "甲"), makeServant(2, "乙"), makeServant(3, "丙")]} skillEditorLayout={skillEditorLayout} />);
      if (advancedMode) await selectPreparation();
      const edit = await screen.findByRole("button", { name: "编辑行动 2" });
      const row = edit.closest(".battle-action-row")!;
      const lastRow = screen.getByRole("button", { name: "编辑行动 3" }).closest(".battle-action-row")!;
      const list = skillEditorLayout === "simple" ? screen.getByRole("region", { name: "已配置行动" }) : row.parentElement!;
      list.scrollTop = 120;
      await user.click(edit);
      const draft = screen.getByRole("button", { name: "撤销添加行动" }).closest(".command-inline-draft")!;
      const expectPosition = () => {
        expect(row.nextElementSibling).toBe(draft);
        expect(draft.nextElementSibling).toBe(lastRow);
        expect(list.scrollTop).toBe(120);
      };
      expectPosition();
      expect(scroll.mock.contexts).toContain(draft);
      await user.click(within(draft as HTMLElement).getByRole("button", { name: "甲" }));
      expectPosition();
      await user.click(within(draft as HTMLElement).getByRole("button", { name: "技能 2" }));
      expectPosition();
      await user.click(within(draft as HTMLElement).getByRole("button", { name: "乙" }));
      await waitFor(() => expect(screen.getByRole("button", { name: "编辑行动 2" })).toBeEnabled());
      expect(screen.queryByRole("button", { name: "撤销添加行动" })).not.toBeInTheDocument();
      expect(row.nextElementSibling).toBe(lastRow);
      expect(list.scrollTop).toBe(120);
      const save = advancedMode ? "save_advanced_battle_scenes" : "save_battle_scenes";
      const args = vi.mocked(invoke).mock.calls.find(([command]) => command === save)![1] as { scenes: (BattleScene | AdvancedBattleScene)[] };
      const turn = args.scenes[0].turns![0]; const saved = "actions" in turn ? turn.actions : turn.preparationActions;
      expect(saved.map(action => action.id)).toEqual(["first", "middle", "last"]);
      expect(saved[1]).toEqual(expect.objectContaining({ skill: "skill_2", target: "servant_2" }));
      scroll.mockRestore();
    });
  });


  it.each([false, true])("restores the selected Mash skill icons and names after saving (advanced=%s)", async advancedMode => {
    const user = userEvent.setup();
    const mash = { ...makeServant(1, "玛修"), variantKey: "1:3" };
    const normal = makeScene("normal", "skill_1"); normal.turns[0].preparationActions = [];
    let saved: (BattleScene | AdvancedBattleScene)[] = advancedMode
      ? [{ id: "grand", turns: [{ id: "turn", actions: [] }], rules: [] }] : [normal];
    mockInvoke(async (command, args) => {
      if (command === "load_battle_scenes" || command === "load_advanced_battle_scenes") return saved;
      if (command === "save_battle_scenes" || command === "save_advanced_battle_scenes") { saved = (args as { scenes: typeof saved }).scenes; return null; }
      if (command === "get_skill_icon_paths") return [
        { path: null, name: "技能一" }, { path: "/assets/icons/skill_00419.png", name: "时为朦胧的白垩之壁 A" }, { path: null, name: "技能三" },
      ];
      return [];
    });
    const editor = () => <CommandEditor projectId="mash-forms" advancedMode={advancedMode} partyLineup={[mash]} skillEditorLayout="simple" disableAutoSkillTargetRecognition />;
    const { unmount } = renderWithTheme(editor());
    if (advancedMode) await selectPreparation();
    for (const name of ["测定时间的紫弹之薪 B", "时为朦胧的白垩之壁 A"]) {
      const column = await screen.findByRole("group", { name: "前排 1 技能" });
      const skill = await within(column).findByRole("button", { name: "时为朦胧的白垩之壁 A" });
      await waitFor(() => expect(skill).toBeEnabled());
      await user.hover(skill);
      await user.click(within(screen.getByRole("dialog", { name: "选择玛修二技能形态" })).getByRole("button", { name }));
      await within(screen.getByRole("region", { name: "已配置行动" })).findByText(name);
    }
    const turn = saved[0].turns![0];
    const actions = "actions" in turn ? turn.actions : turn.preparationActions;
    expect(actions.map(action => action.type === "servant" ? [action.skillFormId, action.target] : null)).toEqual([[2477450, null], [2550, null]]);
    unmount();
    renderWithTheme(editor());
    if (advancedMode) await selectPreparation();
    const list = await screen.findByRole("region", { name: "已配置行动" });
    expect(await within(list).findByText("测定时间的紫弹之薪 B")).toBeInTheDocument();
    expect(await within(list).findByText("时为朦胧的白垩之壁 A")).toBeInTheDocument();
  });


  it("shows saved skill usage separately for owned and support copies of the same servant", async () => {
    mockInvoke(async command => {
      if (command === "load_battle_scenes") {
        const scene = makeScene("normal", "skill_1");
        scene.turns[0].preparationActions = [{ type: "servant", id: "used", servant: "servant_1", servantMemberId: "owned", servantId: 1, servantIsSupport: false, skill: "skill_2", target: null }];
        return [scene];
      }
      return [];
    });
    const owned = makeServant(1, "自有"); const support = makeServant(1, "助战");
    renderWithTheme(<CommandEditor projectId="usage-team" skillEditorLayout="simple" partyLineup={[owned, null, support]} partyMembers={[
      { memberId: "owned", servant: owned, isSupport: false }, { servant: null, isSupport: false }, { memberId: "support", servant: support, isSupport: true },
    ]} />);
    const ownedColumn = await screen.findByRole("group", { name: "前排 1 技能" });
    expect(within(ownedColumn).getByRole("button", { name: "技能 2" })).toHaveClass("is-used");
    expect(within(screen.getByRole("group", { name: "前排 3 技能" })).getByRole("button", { name: "技能 2" })).not.toHaveClass("is-used");
  });


  it.each([false, true])("shares saved commands when switching skill layout (advanced=%s)", async advancedMode => {
    const user = userEvent.setup();
    const action: PreparationAction = { type: "equipment", id: "same-action", skill: "skill_1", target: null };
    mockInvoke(async command => {
      if (command === "load_battle_scenes") return [{ ...makeScene("scene", "skill_1"), turns: [{ ...makeScene("scene", "skill_1").turns[0], preparationActions: [action] }] }];
      if (command === "load_advanced_battle_scenes") return [{ id: "advanced", turns: [{id:"turn",actions:[action]}], rules:[] }];
      return [];
    });
    const { rerender } = renderWithTheme(<CommandEditor projectId="layout-team" advancedMode={advancedMode} partyLineup={[]} skillEditorLayout="guided" />);
    if (advancedMode) await selectPreparation();
    await screen.findByRole("button", { name: "添加技能指令" });
    rerender(<CommandEditor projectId="layout-team" advancedMode={advancedMode} partyLineup={[]} skillEditorLayout="simple" />);
    expect(screen.getByRole("group", { name: "简易技能设置" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "添加技能指令" })).not.toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "编辑行动 1" })).toHaveLength(1);
    expect(screen.getByRole("button", { name: "令咒 / 敌方目标" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "编辑行动 1" }));
    await user.click(screen.getByRole("button", { name: "撤销添加行动" }));
    rerender(<CommandEditor projectId="layout-team" advancedMode={advancedMode} partyLineup={[]} skillEditorLayout="guided" />);
    expect(screen.getByRole("button", { name: "添加技能指令" })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "编辑行动 1" })).toHaveLength(1);
    expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "save_battle_scenes" || command === "save_advanced_battle_scenes")).toHaveLength(0);
  });


  it.each(["basic", "control"])("separates Grand settings and returns to preparation when leaving first-turn %s", async firstTurnStep => {
    const user = userEvent.setup();
    mockInvoke(async command => {
      if (command === "load_advanced_battle_scenes") return [{
        id: "advanced_scene",
        commandConditions: Array.from({ length: 5 }, (_, slot) => ({
          slot, servant: "any", suit: slot === 0 ? "buster" : "any", minCritChance: null,
        })),
        controlActions: [{ id: "control", type: "equipment", skill: "skill_3", target: null }],
        turns: [
          { id: "turn_1", actions: [{ id: "prep_1", type: "equipment", skill: "skill_1", target: null }] },
          { id: "turn_2", actions: [{ id: "prep_2", type: "equipment", skill: "skill_2", target: null }] },
        ],
        startupActions: [], rules: [],
      } satisfies AdvancedBattleScene];
      return [];
    });
    renderWithTheme(<CommandEditor projectId="project_1" advancedMode partyLineup={[]} />);

    expect(await screen.findByText("冠位配置")).toBeInTheDocument();
    expect(screen.getByText("启动条件")).toBeInTheDocument();
    for (const name of ["添加技能指令", "使用令咒", "选择敌方目标"]) {
      expect(screen.queryByRole("button", { name })).not.toBeInTheDocument();
    }
    await selectPreparation();
    expect(screen.queryByText("冠位配置")).not.toBeInTheDocument();
    expect(screen.queryByText("启动条件")).not.toBeInTheDocument();
    for (const name of ["添加技能指令", "使用令咒", "选择敌方目标"]) {
      expect(screen.getByRole("button", { name })).toBeInTheDocument();
    }
    expect(screen.getByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: firstTurnStep === "basic" ? /基础配置/ : /控制行动/ }));
    vi.mocked(invoke).mockClear();
    await user.click(screen.getByRole("button", { name: "下一回合" }));
    expect(screen.getByRole("button", { name: /^01 准备阶段/ })).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByRole("button", { name: /基础配置|控制行动/ })).not.toBeInTheDocument();
    expect(screen.queryByText("冠位配置")).not.toBeInTheDocument();
    expect(screen.queryByText("启动条件")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "添加控制指令" })).not.toBeInTheDocument();
    expect(screen.getByLabelText(/^御主礼装 (?:释放 )?技能 2(?: |$)/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "上一回合" }));
    expect(screen.getByRole("button", { name: /基础配置/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^04 控制行动/ })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /基础配置/ }));
    expect(screen.getByRole("button", { name: "设置指令卡 1，ANYB" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^04 控制行动/ }));
    expect(screen.getByLabelText(/^御主礼装 (?:释放 )?技能 3(?: |$)/)).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "mutate_command_editor")).toBe(false);
  });


  it.each([false, true])("renders skill names, spell skills and the correct master face in aligned action columns in advanced mode %s", async advancedMode => {
    const imageSpy = vi.spyOn(window, "Image").mockImplementation(function () {
      const image = document.createElement("img");
      Object.defineProperties(image, { complete: { value: true }, naturalWidth: { value: 100 } });
      return image;
    });
    try {
      const code = (id: number): MysticCode => ({
        id, name: `礼装 ${id}`, itemMalePath: null, itemFemalePath: null,
        masterFigureMalePath: null, masterFigureFemalePath: null,
        masterFaceMalePath: `/codes/${id}/master-face-male.png`,
        masterFaceFemalePath: `/codes/${id}/master-face-female.png`,
        skills: [{ id: 1, slot: 1, name: "御主礼装技能", iconPath: "/icons/master.png", targetingMode: "needsTarget" }],
      });
      const actions: PreparationAction[] = [
        { id: "servant", type: "servant", servant: "servant_1", skill: "skill_1", target: "servant_1" },
        { id: "equipment", type: "equipment", skill: "skill_1", target: "servant_1" },
        { id: "enemy", type: "enemyTarget", target: "enemy_3" },
        { id: "np", type: "commandSpell", spell: "np_release", target: "servant_1" },
        { id: "restore", type: "commandSpell", spell: "restore", target: "servant_1" },
      ];
      const scene = makeScene("scene", "skill_1");
      scene.turns[0].preparationActions = actions;
      const longSkillName = "这是一个需要固定宽度并截断的非常长的技能名称 A+++";
      mockInvoke(async command => {
        if (command === "load_battle_scenes") return [scene];
        if (command === "load_advanced_battle_scenes") return [{ id: "advanced_scene", startupActions: [], turns: [{ id: "advanced_turn", actions }], rules: [] }];
        if (command === "get_skill_icon_paths") return [{ path: "/icons/servant.png", name: longSkillName }, { path: null, name: "" }, { path: null, name: "" }];
        if (command === "get_command_spell_icon_paths") return [{ path: "/icons/skill_00601.png", name: "宝具解放" }, { path: "/icons/skill_00600.png", name: "灵基修复" }];
        return [];
      });
      const props = { projectId: "project_1", advancedMode, partyLineup: [makeServant(1, "甲")], homeMasterCode: code(470) };
      const view = renderWithTheme(<CommandEditor {...props} mysticCode={code(20)} mysticCodeGender="female" />);
    if (advancedMode) await selectPreparation();
      await waitFor(() => expect(view.container.querySelector(".command-row-skill-name")).toHaveTextContent(longSkillName));
      const rows = view.container.querySelectorAll(".battle-action-row.committed");
      expect(rows).toHaveLength(5);
      for (const row of rows) {
        expect(Array.from(row.querySelector(".battle-action-summary")!.children).map(child => child.className)).toEqual(["command-row-source", "command-row-skill", "command-row-outcome"]);
      }
      expect(rows[1].querySelector(".command-row-skill-name")).toHaveTextContent("御主礼装技能");
      expect(rows[2].querySelector(".command-row-source")).toHaveTextContent("御主");
      expect(rows[2].querySelector(".command-row-skill")).toHaveTextContent("选择敌方目标");
      expect(rows[2].querySelector(".command-row-outcome")).toHaveTextContent("03");
      expect(rows[2].querySelector(".command-row-outcome > :first-child")).toHaveClass("enemy-target-icon");
      for (const [index, name, filename] of [[3, "宝具解放", "skill_00601"], [4, "灵基修复", "skill_00600"]] as const) {
        expect(rows[index].querySelector(".command-row-skill")).toHaveTextContent(`释放${name}`);
        expect(rows[index].querySelector(".battle-inline-skill-icon img")).toHaveAttribute("src", `asset:///icons/${filename}.png`);
        expect(rows[index].querySelector(".command-row-outcome")).toHaveTextContent("甲");
        expect(rows[index].querySelector(".command-row-outcome .battle-action-to")).toBeNull();
      }
      for (const gender of ["female", "male"] as const) {
        for (const selected of [true, false]) {
          view.rerender(<CommandEditor {...props} mysticCode={selected ? code(20) : null} mysticCodeGender={gender} />);
          await waitFor(() => expect(rows[2].querySelector(".command-row-source img")).toHaveAttribute("src", `asset:///codes/${selected ? 20 : 470}/master-face-${gender}.png`));
        }
      }
    } finally {
      imageSpy.mockRestore();
    }
  });


  it.each([false, true])("inserts an enemy target action in preparation without changing steps in advanced mode %s", async advancedMode => {
    const user = userEvent.setup();
    const scene = makeScene("scene", "skill_1");
    const initialAction = scene.turns[0].preparationActions![0];
    scene.turns[0].enemyTarget = "enemy_5";
    const advancedScene: AdvancedBattleScene = {
      id: "advanced_scene",
      enemyTarget: "enemy_5",
      startupActions: [],
      turns: [{ id: "advanced_turn", actions: [initialAction] }],
      rules: [],
    };
    mockInvoke(async command => {
      if (command === "load_battle_scenes") return [scene];
      if (command === "load_advanced_battle_scenes") return [advancedScene];
      return [];
    });
    renderWithTheme(<CommandEditor projectId="project_1" advancedMode={advancedMode} partyLineup={[]} />);
    if (advancedMode) await selectPreparation();
    await user.click(await screen.findByRole("button", { name: "选择敌方目标" }));
    const preparation = screen.getByRole("button", { name: /^\d+ 准备阶段/ });
    expect(preparation).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: /^\d+ 敌方目标/ })).toHaveAttribute("aria-pressed", "false");
    await user.click(within(screen.getByRole("group", { name: "选择敌方目标" })).getByRole("button", { name: "敌人 3" }));
    const actions = [initialAction, expect.objectContaining({ type: "enemyTarget", target: "enemy_3" })];
    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith(
      advancedMode ? "save_advanced_battle_scenes" : "save_battle_scenes",
      expect.objectContaining({
        scenes: [expect.objectContaining(advancedMode
          ? { enemyTarget: "enemy_5", turns: [expect.objectContaining({ actions })] }
          : { turns: [expect.objectContaining({ enemyTarget: "enemy_5", preparationActions: actions })] })],
      })
    ));
    expect(preparation).toHaveAttribute("aria-pressed", "true");
  });


  describe.each([false, true])("preparation editing in advanced mode %s", advancedMode => {
    const cases = [
      { type: "commandSpell" as const, spell: "np_release" as const, nextSpell: "restore", option: "灵基修复" },
      { type: "commandSpell" as const, spell: "restore" as const, nextSpell: "np_release", option: "宝具解放" },
      { type: "enemyTarget" as const },
    ];

    function renderAction(action: PreparationAction) {
      const untouched: PreparationAction = { id: "untouched", type: "equipment", skill: "skill_1", target: null };
      const scene = makeScene("scene", "skill_1");
      scene.turns[0].preparationActions = [action, untouched];
      const advancedScene: AdvancedBattleScene = {
        id: "advanced_scene", startupActions: [],
        turns: [{ id: "advanced_turn", actions: [action, untouched] }], rules: [],
      };
      mockInvoke(async command => {
        if (command === "load_battle_scenes") return [scene];
        if (command === "load_advanced_battle_scenes") return [advancedScene];
        return [];
      });
      renderWithTheme(<CommandEditor projectId="project_1" advancedMode={advancedMode}
        partyLineup={[makeServant(1, "甲"), makeServant(2, "乙"), makeServant(3, "丙")]} />);
      return untouched;
    }

    it.each(cases)("edits $type $spell without converting or appending the action", async testCase => {
      const user = userEvent.setup();
      const action: PreparationAction = testCase.type === "enemyTarget"
        ? { id: "original", type: "enemyTarget", target: "enemy_3" }
        : { id: "original", type: "commandSpell", spell: testCase.spell, target: "servant_1" };
      const untouched = renderAction(action);
      if (advancedMode) await selectPreparation();
      await user.click(await screen.findByRole("button", { name: "编辑行动 1" }));
      expect(screen.getByText(testCase.type === "enemyTarget" ? "编辑敌方目标" : "编辑令咒")).toBeInTheDocument();
      expect(screen.queryByText("选择前排从者或御主礼装")).not.toBeInTheDocument();
      expect(screen.queryByText("编辑技能指令")).not.toBeInTheDocument();
      if (testCase.type === "enemyTarget") {
        await user.click(within(screen.getByRole("group", { name: "选择敌方目标" })).getByRole("button", { name: "敌人 6" }));
      } else {
        // Clicking the selected spell source must keep the editor in the spell flow.
        await user.click(screen.getByRole("button", { name: "令咒" }));
        expect(screen.getByText("编辑令咒")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: testCase.option }));
        expect(screen.getByText("编辑令咒")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "乙" }));
      }
      const updated = testCase.type === "enemyTarget"
        ? { id: "original", type: "enemyTarget", target: "enemy_6" }
        : expect.objectContaining({ id: "original", type: "commandSpell", spell: testCase.nextSpell, target: "servant_2", targetServantId: 2 });
      await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        advancedMode ? "save_advanced_battle_scenes" : "save_battle_scenes",
        expect.objectContaining({ scenes: [expect.objectContaining({ turns: [expect.objectContaining(
          advancedMode ? { actions: [updated, untouched] } : { preparationActions: [updated, untouched] }
        )] })] })
      ));
    });

    it.each(["commandSpell", "enemyTarget"] as const)("cancels editing %s without saving", async type => {
      const user = userEvent.setup();
      renderAction(type === "enemyTarget"
        ? { id: "original", type, target: "enemy_3" }
        : { id: "original", type, spell: "np_release", target: "servant_1" });
      if (advancedMode) await selectPreparation();
      await user.click(await screen.findByRole("button", { name: "编辑行动 1" }));
      if (type === "commandSpell") await user.click(screen.getByRole("button", { name: "灵基修复" }));
      await user.click(screen.getByRole("button", { name: "撤销添加行动" }));
      expect(screen.queryByRole("button", { name: "撤销添加行动" })).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "编辑行动 1" })).toBeEnabled();
      expect(vi.mocked(invoke).mock.calls.some(([command]) =>
        command === "mutate_command_editor" || command === "save_battle_scenes" || command === "save_advanced_battle_scenes"
      )).toBe(false);
    });
  });


  it.each([false, true])("keeps the selected skill source visible and allows reselecting it in advanced mode %s", async advancedMode => {
    const user = userEvent.setup();
    mockInvoke(async () => []);
    renderWithTheme(<CommandEditor projectId="project_1" advancedMode={advancedMode}
      partyLineup={[makeServant(1, "甲"), makeServant(2, "乙"), makeServant(3, "丙")]} />);
    if (advancedMode) await selectPreparation();
    await user.click(await screen.findByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: "甲" }));
    expect(screen.getByRole("button", { name: "甲" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "技能 2" })).toHaveTextContent("技能 2");
    await user.click(screen.getByRole("button", { name: "重选" }));
    expect(screen.queryByRole("button", { name: "技能 2" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "乙" }));
    expect(screen.getByRole("button", { name: "乙" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "技能 2" })).toHaveTextContent("技能 2");
  });


  it("saves and clears one enemy target for the advanced battle", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") return [];
      if (cmd === "get_servant_face_path") return null;
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    await user.click(await screen.findByRole("button", {name:/^\d+ 敌方目标/}));
    expect(screen.getByText("敌方目标选择")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /敌人/ })).toHaveLength(6);

    await user.click(screen.getByRole("button", { name: "敌人 5" }));
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        "save_advanced_battle_scenes",
        expect.objectContaining({
          projectId: "project_1",
          scenes: [expect.objectContaining({ enemyTarget: "enemy_5" })],
        })
      );
    });

    await user.click(screen.getByRole("button", { name: "敌人 5" }));
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenLastCalledWith(
        "save_advanced_battle_scenes",
        expect.objectContaining({
          projectId: "project_1",
          scenes: [expect.objectContaining({ enemyTarget: null })],
        })
      );
    });
  });


  it("restores the saved advanced enemy target", async () => {
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [{
          id: "advanced_scene_1",
          enemyTarget: "enemy_3",
          rules: [],
        } satisfies AdvancedBattleScene];
      }
      if (cmd === "get_servant_face_path") return null;
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    await userEvent.click(await screen.findByRole("button", {name:/^\d+ 敌方目标/}));
    expect(screen.getByRole("button", { name: "敌人 3" })).toHaveClass("selected");
  });


  it("cancels the advanced preparation picker without saving a partial skill", async () => {
    const user = userEvent.setup();
    mockInvoke(async () => []);
    renderWithTheme(<CommandEditor projectId="project_1" advancedMode partyLineup={[makeServant(1, "甲"), makeServant(2, "乙"), makeServant(3, "丙")]} />);
    await selectPreparation();
    await user.click(await screen.findByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: "御主礼装" }));
    expect(screen.getByRole("button", { name: "技能 1" })).toBeInTheDocument();
    vi.mocked(invoke).mockClear();
    const cancel = screen.getByRole("button", { name: "撤销添加行动" });
    expect(cancel).toHaveTextContent("取消");
    await user.click(cancel);
    expect(screen.getByRole("button", { name: "添加技能指令" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "技能 1" })).not.toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "mutate_command_editor" || command === "save_advanced_battle_scenes")).toBe(false);
  });


  it("shows advanced startup targets when the selected servant skill targets one ally", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string, args) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      const servantId =
        args && !Array.isArray(args) && typeof args === "object" && "servantId" in args
          ? args.servantId
          : null;
      if (cmd === "get_servant_skill_targeting" && servantId === 1) {
        return [
          {
            servantCollectionNo: 1,
            skillId: 101,
            skillNum: 1,
            funcTargetTypes: ["ptOne"],
          },
        ];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );
    await selectPreparation();

    await screen.findByRole("button", { name: "添加技能指令" });
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith("get_servant_skill_targeting", {
        servantId: 1,
        variantKey: "1",
      });
    });
    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    const sourceButtons = screen.getAllByRole("button", { name: "甲" });
    await user.click(sourceButtons[sourceButtons.length - 1]);
    await user.click(screen.getByRole("button", { name: "技能 1" }));

    await waitFor(() => {
      expect(screen.queryByRole("button", { name: "无目标" })).not.toBeInTheDocument();
    });
    expect(screen.getAllByRole("button", { name: "甲" }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole("button", { name: "乙" }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole("button", { name: "丙" }).length).toBeGreaterThan(0);
  });


  it("shows both target choices and a hint for an advanced mixed-targeting skill", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string, args) => {
      if (cmd === "load_advanced_battle_scenes") return [];
      const servantId =
        args && !Array.isArray(args) && typeof args === "object" && "servantId" in args
          ? args.servantId
          : null;
      if (cmd === "get_servant_skill_targeting" && servantId === 1) {
        return [
          {
            servantCollectionNo: 1,
            skillId: 2477450,
            skillNum: 2,
            funcTargetTypes: ["ptOne", "ptOneOther"],
            targetingMode: "mixed",
          },
        ];
      }
      if (cmd === "get_servant_face_path") return null;
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );
    await selectPreparation();

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith("get_servant_skill_targeting", {
        servantId: 1,
        variantKey: "1",
      });
    });
    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    const sourceButtons = screen.getAllByRole("button", { name: "甲" });
    await user.click(sourceButtons[sourceButtons.length - 1]);
    await user.click(screen.getByRole("button", { name: "技能 2" }));

    expect(screen.getByRole("button", { name: "无目标" })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "乙" }).length).toBeGreaterThan(0);
    expect(screen.getByText("该技能存在可选择目标与无需选择目标两种形态")).toHaveClass(
      "battle-targeting-mode-hint"
    );
  });


  it("saves advanced startup servant skills without targets when targeting is not required", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_skill_targeting") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );
    await selectPreparation();

    await screen.findByRole("button", { name: "添加技能指令" });
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith("get_servant_skill_targeting", {
        servantId: 1,
        variantKey: "1",
      });
    });
    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    const sourceButtons = screen.getAllByRole("button", { name: "甲" });
    await user.click(sourceButtons[sourceButtons.length - 1]);
    await user.click(screen.getByRole("button", { name: "技能 1" }));

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        "save_advanced_battle_scenes",
        expect.objectContaining({
          projectId: "project_1",
          scenes: [
            expect.objectContaining({
              turns: [
                expect.objectContaining({
                  actions: [
                    expect.objectContaining({
                      type: "servant",
                      servant: "servant_1",
                      skill: "skill_1",
                      target: null,
                    }),
                  ],
                }),
              ],
            }),
          ],
        })
      );
    });
    expect(screen.queryByRole("button", { name: "无目标" })).not.toBeInTheDocument();
  });


  it("keeps showing advanced startup targets when automatic skill target recognition is disabled", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_skill_targeting") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        disableAutoSkillTargetRecognition
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );
    await selectPreparation();

    await user.click(await screen.findByRole("button", { name: "添加技能指令" }));
    const sourceButtons = screen.getAllByRole("button", { name: "甲" });
    await user.click(sourceButtons[sourceButtons.length - 1]);
    await user.click(screen.getByRole("button", { name: "技能 1" }));

    expect(await screen.findByRole("button", { name: "无目标" })).toBeInTheDocument();
  });


  it.each(["normal", "advanced", "control"])("orders manual skill targets and preserves actions in %s", async mode => {
    const user = userEvent.setup();
    mockInvoke(async () => []);
    const mysticCode: MysticCode = {
      id: 20, name: "御主礼装", itemMalePath: null, itemFemalePath: null,
      masterFigureMalePath: null, masterFigureFemalePath: null,
      masterFaceMalePath: null, masterFaceFemalePath: null,
      skills: [{ id: 1, slot: 1, name: "强化技能", iconPath: null, targetingMode: "noTarget" }],
    };
    renderWithTheme(<CommandEditor projectId="project_1" advancedMode={mode !== "normal"}
      disableAutoSkillTargetRecognition mysticCode={mysticCode}
      partyLineup={[makeServant(1, "甲"), makeServant(2, "乙"), makeServant(3, "丙"), makeServant(4, "丁")]} />);
    if (mode === "control") {
      await user.click(await screen.findByRole("button", { name: /控制行动/ }));
    } else {
      await selectPreparation();
    }
    const trigger = mode === "control" ? "添加控制指令" : "添加技能指令";
    await user.click(await screen.findByRole("button", { name: trigger }));
    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", { name: "技能 1" }));
    const targets = within(screen.getByRole("group", { name: "技能目标" }));
    expect(targets.getAllByRole("button").map(button => button.getAttribute("aria-label")))
      .toEqual(["无目标", "甲", "乙", "丙"]);
    expect(targets.getByText("不指定技能目标")).toBeInTheDocument();
    await user.click(targets.getByRole("button", { name: "无目标" }));
    expect(await screen.findByLabelText(/^甲 (?:释放 )?技能 1$/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: trigger }));
    await user.click(screen.getByRole("button", { name: "御主礼装" }));
    await user.click(screen.getByRole("button", { name: "强化技能" }));
    const equipmentTargets = within(screen.getByRole("group", { name: "技能目标" }));
    expect(equipmentTargets.getAllByRole("button").map(button => button.getAttribute("aria-label")))
      .toEqual(["无目标", "甲", "乙", "丙", "换人技能"]);
    expect(equipmentTargets.getByRole("button", { name: "换人技能" }).querySelector("img"))
      .toHaveAttribute("src", expect.stringContaining("icon_order_change"));
    await user.click(equipmentTargets.getByRole("button", { name: "换人技能" }));
    await user.click(screen.getByRole("button", { name: "乙" }));
    await user.click(screen.getByRole("button", { name: "丁" }));
    const summary = await screen.findByLabelText(/御主礼装 (?:释放 )?技能 1 Order Change 乙 ↔ 丁/);
    const outcome = summary.querySelector(".command-row-outcome") as HTMLElement;
    expect(outcome.querySelectorAll(".battle-inline-face")).toHaveLength(2);
    expect(within(outcome).getByText("↔")).toBeInTheDocument();
    expect(within(outcome).queryByText("乙", { exact: true })).not.toBeInTheDocument();
    expect(within(outcome).queryByText("丁", { exact: true })).not.toBeInTheDocument();
  });


  it("renders advanced equipment actions with the shared mystic code fallback", async () => {
    const scene: AdvancedBattleScene = {
      id: "advanced_1",
      startupActions: [
        {
          type: "equipment",
          id: "eq_1",
          skill: "skill_1",
          target: null,
        },
      ],
      rules: [],
    };
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [scene];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    const { container } = renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );
    await selectPreparation();

    expect(await screen.findByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).toBeInTheDocument();
    const summary = container.querySelector(".battle-action-summary");
    const icon = summary?.querySelector(".command-row-source > .battle-inline-square");
    expect(icon).toHaveClass("battle-inline-square");
    expect(icon).toHaveAccessibleName("御主礼装");
    expect(await within(icon as HTMLElement).findByText("礼", { exact: true })).toBeInTheDocument();
    expect(icon).toHaveClass("battle-mystic-code-icon");
    expect(icon?.querySelector(".battle-support-badge")).toBeNull();
  });


  it("uses post-Order Change lineup in advanced startup actions", async () => {
    const user = userEvent.setup();
    const advancedScene: AdvancedBattleScene = {
      id: "advanced_scene_1",
      mainOutput: { servant: null, outputType: null },
      commandConditions: [
        { slot: 0, servant: "any", suit: "any", minCritChance: null },
        { slot: 1, servant: "any", suit: "any", minCritChance: null },
        { slot: 2, servant: "any", suit: "any", minCritChance: null },
        { slot: 3, servant: "any", suit: "any", minCritChance: null },
        { slot: 4, servant: "any", suit: "any", minCritChance: null },
      ],
      startupActions: [
        {
          type: "equipment",
          id: "eq_1",
          skill: "skill_3",
          target: null,
          orderChange: {
            front: "servant_1",
            back: "servant_4",
          },
        },
      ],
      rules: [],
    };
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [advancedScene];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
          makeServant(4, "丁"),
          makeServant(5, "戊"),
          makeServant(6, "己"),
        ]}
      />
    );
    await selectPreparation();

    await screen.findByRole("button", {name: "添加技能指令"});
    expect(screen.queryByText("Order Change")).not.toBeInTheDocument();
    expect(screen.getByLabelText("甲", { selector: ".battle-inline-face" })).toBeInTheDocument();
    expect(screen.getByLabelText("丁", { selector: ".battle-inline-face" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "添加技能指令" }));

    expect(screen.getAllByRole("button", { name: "丁" }).length).toBeGreaterThan(0);
  });


  it("saves advanced startup servant skills with skill selections", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd, args) => {
      if (cmd === "load_advanced_battle_scenes") return [];
      if (cmd === "get_servant_face_path") return null;
      if (cmd === "get_skill_icon_paths") {
        return [
          { path: null, name: "技能 1" },
          { path: null, name: "技能 2" },
          { path: null, name: "技能 3" },
        ];
      }
      if (cmd === "get_servant_skill_selection") {
        const invokeArgs = args as { servantId?: number } | undefined;
        if (invokeArgs?.servantId !== 1) return [];
        return [
          {
            servantCollectionNo: 1,
            skillId: 101,
            skillNum: 1,
            selectionType: "SelectAddInfo",
            supplementaryTypes: [],
            options: [
              { index: 0, label: "攻击" },
              { index: 1, label: "防御" },
            ],
          },
        ];
      }
      if (cmd === "get_servant_skill_targeting") return [];
      if (cmd === "save_advanced_battle_scenes") return null;
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );
    await selectPreparation();

    await waitFor(() =>
      expect(vi.mocked(invoke)).toHaveBeenCalledWith("get_servant_skill_selection", {
        servantId: 1,
        variantKey: "1",
      })
    );
    await user.click(await screen.findByRole("button", { name: "添加技能指令" }));
    const sourceButtons = screen.getAllByRole("button", { name: "甲" });
    await user.click(sourceButtons[sourceButtons.length - 1]);
    await user.click(screen.getByRole("button", { name: "技能 1" }));
    await user.click(screen.getByRole("button", { name: "防御" }));

    await waitFor(() =>
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        "save_advanced_battle_scenes",
        expect.objectContaining({
          projectId: "project_1",
          scenes: [
            expect.objectContaining({
              turns: [
                expect.objectContaining({
                  actions: [
                    expect.objectContaining({
                      type: "servant",
                      skill: "skill_1",
                      skillSelection: {
                        type: "SelectAddInfo",
                        index: 1,
                        optionCount: 2,
                        label: "防御",
                      },
                    }),
                  ],
                }),
              ],
            }),
          ],
        })
      )
    );
    expect(screen.getByLabelText(/并选择 防御/)).toBeInTheDocument();
  });


  it("shows startup action targets for backline grand servants", async () => {
    const advancedScene: AdvancedBattleScene = {
      id: "advanced_scene_1",
      mainOutput: { servant: null, outputType: null },
      grandAutoOrderChange: true,
      commandConditions: [
        { slot: 0, servant: "any", suit: "any", minCritChance: null },
        { slot: 1, servant: "any", suit: "any", minCritChance: null },
        { slot: 2, servant: "any", suit: "any", minCritChance: null },
        { slot: 3, servant: "any", suit: "any", minCritChance: null },
        { slot: 4, servant: "any", suit: "any", minCritChance: null },
      ],
      startupActions: [
        {
          type: "equipment",
          id: "eq_1",
          skill: "skill_1",
          target: "servant_4",
          orderChange: null,
        },
      ],
      rules: [],
    };
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [advancedScene];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        grandServants={[{ slotIndex: 3, npCard: "auto", priority: "damage" }]}
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
          makeServant(4, "丁"),
          makeServant(5, "戊"),
          makeServant(6, "己"),
        ]}
      />
    );
    await selectPreparation();

    expect(await screen.findByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).toBeInTheDocument();
    expect(screen.queryByText("给")).not.toBeInTheDocument();
    expect(screen.getAllByText("丁").length).toBeGreaterThan(0);
  });


  it("falls back to numbered skill icons in advanced startup summaries when no icon file exists", async () => {
    const advancedScene: AdvancedBattleScene = {
      id: "advanced_scene_1",
      mainOutput: { servant: null, outputType: null },
      commandConditions: [
        { slot: 0, servant: "any", suit: "any", minCritChance: null },
        { slot: 1, servant: "any", suit: "any", minCritChance: null },
        { slot: 2, servant: "any", suit: "any", minCritChance: null },
        { slot: 3, servant: "any", suit: "any", minCritChance: null },
        { slot: 4, servant: "any", suit: "any", minCritChance: null },
      ],
      startupActions: [
        {
          type: "servant",
          id: "sa_1",
          servant: "servant_1",
          skill: "skill_2",
          target: null,
        },
      ],
      rules: [],
    };
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [advancedScene];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      if (cmd === "get_skill_icon_paths") {
        return [
          { path: null, name: "" },
          { path: null, name: "" },
          { path: null, name: "" },
        ];
      }
      return [];
    });

    const { container } = renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );
    await selectPreparation();

    await screen.findByRole("button", {name: "添加技能指令"});
    const summary = container.querySelector(".battle-action-summary");
    expect(summary).toHaveAccessibleName("甲 技能 2");
    const skillIcon = summary?.querySelector(".battle-inline-skill-icon");
    expect(skillIcon).toHaveAttribute("title", "技能 2");
    expect(skillIcon).toHaveTextContent("2");
  });


  it("shows grand auto order change choice inside startup conditions", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        grandServants={[{ slotIndex: 4, npCard: "auto", priority: "damage" }]}
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
          makeServant(4, "丁"),
          makeServant(5, "戊"),
          makeServant(6, "己"),
        ]}
      />
    );

    expect(
      await screen.findByText("主冠位从者配置在后排，是否自动换位至前排？")
    ).toBeInTheDocument();
    expect(screen.getByRole("button", {name:/控制行动/})).toBeInTheDocument();
    expect(screen.queryByRole("button", {name: "添加技能指令"})).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "是" }));

    expect(
      screen.getByText(/第一回合会自动将 戊 和前排指令卡最多的从者交换。/)
    ).toBeInTheDocument();
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        "save_advanced_battle_scenes",
        expect.objectContaining({
          scenes: expect.arrayContaining([
            expect.objectContaining({ grandAutoOrderChange: true }),
          ]),
        })
      );
    });
  });


  it("keeps manual startup card conditions when grand auto order change is declined", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        grandServants={[{ slotIndex: 3, npCard: "auto", priority: "damage" }]}
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
          makeServant(4, "丁"),
          makeServant(5, "戊"),
          makeServant(6, "己"),
        ]}
      />
    );

    await user.click(await screen.findByRole("button", { name: "否" }));

    expect(screen.getByRole("button", { name: "设置指令卡 1，ANYANY" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "改为自动换位" }).closest(".battle-section-heading")).toHaveTextContent("启动条件");
    expect(screen.getByRole("button", {name:/控制行动/})).toBeInTheDocument();
    expect(screen.queryByRole("button", {name: "添加技能指令"})).not.toBeInTheDocument();
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        "save_advanced_battle_scenes",
        expect.objectContaining({
          scenes: expect.arrayContaining([
            expect.objectContaining({ grandAutoOrderChange: false }),
          ]),
        })
      );
    });

    await user.click(screen.getByRole("button", { name: "改为自动换位" }));

    expect(screen.getByRole("button", { name: "改为配置指令卡" }).closest(".battle-section-heading")).toHaveTextContent("启动条件");

    expect(
      screen.getByText(/第一回合会自动将 丁 和前排指令卡最多的从者交换。/)
    ).toBeInTheDocument();
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        "save_advanced_battle_scenes",
        expect.objectContaining({
          scenes: expect.arrayContaining([
            expect.objectContaining({ grandAutoOrderChange: true }),
          ]),
        })
      );
    });
  });
});
