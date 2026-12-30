

import { describe,expect,it,vi } from "vitest";

import { screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { renderWithTheme } from "../../../test/renderWithTheme";


import type { AdvancedBattleScene,BattleScene } from "../../../types/command";

import type { MysticCode } from "../../../types/mysticCode";



import maleCommandSpellIcon from "../../../../src-tauri/resources/images/commandspell/commandspell_male.png";

import femaleCommandSpellIcon from "../../../../src-tauri/resources/images/commandspell/commandspell_female.png";

import { CommandEditor } from "./helpers/CommandEditorHarness";

import { mockInvoke } from "./helpers/CommandEditorFixtures";

import { makeServant } from "./helpers/CommandEditorFixtures";

import { makeScene } from "./helpers/CommandEditorFixtures";

import { selectPreparation } from "./helpers/CommandEditorFixtures";
describe("CommandEditor pagination", () => {

  it.each([false, true])("does not lock navigation without a project (advanced=%s)", async advancedMode => {
    const onBusyChange = vi.fn();
    renderWithTheme(<CommandEditor projectId={null} advancedMode={advancedMode} partyLineup={[]} onBusyChange={onBusyChange} />);
    expect(await screen.findByText("请先选择队伍")).toBeInTheDocument();
    expect(onBusyChange).toHaveBeenLastCalledWith(false);
    expect(invoke).not.toHaveBeenCalledWith("load_command_editor", expect.anything());
  });


  it.each([false, true])("unlocks navigation after document loading fails (advanced=%s)", async advancedMode => {
    vi.mocked(invoke).mockImplementation(async command => {
      if (command === "load_command_editor") throw new Error("读取指令失败");
      return [];
    });
    const onBusyChange = vi.fn();
    renderWithTheme(<CommandEditor projectId="broken-project" advancedMode={advancedMode} partyLineup={[]} onBusyChange={onBusyChange} />);
    expect(await screen.findByText("Error: 读取指令失败")).toBeInTheDocument();
    await waitFor(() => expect(onBusyChange).toHaveBeenLastCalledWith(false));
  });


  it.each([false, true])("persists a quick-entry action through the existing document mutation (advanced=%s)", async advancedMode => {
    const user = userEvent.setup();
    const added = { type: "servant", servant: "servant_1", servantMemberId: null, servantId: 1, servantIsSupport: false, skill: "skill_2", skillSelection: null, target: null, targetMemberId: null, targetServantId: null, targetIsSupport: false };
    mockInvoke(async command => {
      if (command === "load_battle_scenes") return [makeScene("normal", "skill_1")];
      if (command === "load_advanced_battle_scenes") return [{ id: "grand", turns: [{id:"turn",actions:[]}], rules:[] }];
      return [];
    });
    renderWithTheme(<CommandEditor projectId="quick-team" advancedMode={advancedMode} partyLineup={[makeServant(1,"甲"),makeServant(2,"乙"),makeServant(3,"丙")]} skillEditorLayout="simple" />);
    if (advancedMode) await selectPreparation();
    const column = await screen.findByRole("group", { name: "前排 1 技能" });
    const list = screen.getByRole("region", { name: "已配置行动" });
    Object.defineProperty(list, "scrollHeight", { configurable: true, value: 600 });
    list.scrollTop = 40;
    await waitFor(() => expect(within(column).getByRole("button", { name: "技能 2" })).toBeEnabled());
    await user.click(within(column).getByRole("button", { name: "技能 2" }));
    const save = advancedMode ? "save_advanced_battle_scenes" : "save_battle_scenes";
    await waitFor(() => expect(vi.mocked(invoke).mock.calls.some(([command]) => command === save)).toBe(true));
    const args = [...vi.mocked(invoke).mock.calls].reverse().find(([command]) => command === save)![1] as { scenes: (BattleScene | AdvancedBattleScene)[] };
    const turn = args.scenes[0].turns![0];
    const actions = "actions" in turn ? turn.actions : turn.preparationActions;
    expect(actions[actions.length - 1]).toEqual(expect.objectContaining(added));
    await waitFor(() => expect(list.scrollTop).toBe(600));
    expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "prepare_simple_skill")).toBe(false);
    if (!advancedMode) expect(actions[0]).toEqual(expect.objectContaining({id:"normal_eq",skill:"skill_1"}));
    const usedSkill = () => within(screen.getByRole("group", { name: "前排 1 技能" })).getByRole("button", { name: "技能 2" });
    await waitFor(() => expect(usedSkill()).toHaveClass("is-used"));
    expect(usedSkill()).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "添加 Turn" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "第 2/2 回合" })).toBeInTheDocument());
    expect(usedSkill()).toHaveClass("is-used");
    if (!advancedMode) {
      await user.click(screen.getByRole("button", { name: "添加 Battle" }));
      await waitFor(() => expect(screen.getByRole("group", { name: "第 2/2 面" })).toBeInTheDocument());
      expect(usedSkill()).toHaveClass("is-used");
    }
    await waitFor(() => expect(usedSkill()).toBeEnabled());
    await user.click(usedSkill());
    await screen.findByRole("button", { name: "编辑行动 1" });
    expect(usedSkill()).toHaveClass("is-used");
  });


  it("uses the inline control picker with only servants and mystic code, preserving saved actions on cancel", async () => {
    const user = userEvent.setup();
    mockInvoke(async () => []);
    const mysticCode: MysticCode = {
      id: 20, name: "御主礼装", itemMalePath: null, itemFemalePath: null,
      masterFigureMalePath: null, masterFigureFemalePath: null,
      masterFaceMalePath: null, masterFaceFemalePath: null,
      skills: [
        { id: 1, slot: 1, name: "强化技能", iconPath: null, targetingMode: "noTarget" },
        { id: 2, slot: 2, name: "恢复技能", iconPath: null, targetingMode: "noTarget" },
      ],
    };
    const { container } = renderWithTheme(<CommandEditor projectId="project_1" advancedMode mysticCode={mysticCode}
      partyLineup={[makeServant(1, "甲"), makeServant(2, "乙"), makeServant(3, "丙"), makeServant(4, "丁")]} />);
    await user.click(await screen.findByRole("button", { name: /^04 控制行动/ }));
    const content = within(container.querySelector(".advanced-strategy-editor")!);
    expect(content.getAllByRole("button")).toHaveLength(1);
    await user.click(content.getByRole("button", { name: "添加控制指令" }));
    for (const name of ["甲", "乙", "丙", "御主礼装"]) expect(content.getByRole("button", { name })).toBeInTheDocument();
    for (const name of ["丁", "令咒", "使用令咒", "敌方目标", "选择敌方目标"]) expect(content.queryByRole("button", { name })).not.toBeInTheDocument();
    await user.click(content.getByRole("button", { name: "甲" }));
    expect(content.getByRole("button", { name: "甲" })).toHaveAttribute("aria-pressed", "true");
    await user.click(content.getByRole("button", { name: "甲" }));
    expect(content.queryByRole("button", { name: "技能 1" })).not.toBeInTheDocument();
    await user.click(content.getByRole("button", { name: "御主礼装" }));
    await user.click(content.getByRole("button", { name: "强化技能" }));
    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith("save_advanced_battle_scenes", expect.objectContaining({
      scenes: [expect.objectContaining({ controlActions: [expect.objectContaining({ type: "equipment", skill: "skill_1" })],
        turns: [expect.objectContaining({ actions: [] })] })],
    })));
    expect(content.getByRole("button", { name: "添加控制指令" })).toBeInTheDocument();
    await user.click(content.getByRole("button", { name: "编辑行动 1" }));
    await user.click(content.getByRole("button", { name: "乙" }));
    expect(content.getByRole("button", { name: "乙" })).toHaveAttribute("aria-pressed", "true");
    vi.mocked(invoke).mockClear();
    await user.click(content.getByRole("button", { name: "撤销添加行动" }));
    expect(content.queryByRole("button", { name: "技能 1" })).not.toBeInTheDocument();
    expect(content.getByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "mutate_command_editor" || command === "save_advanced_battle_scenes")).toBe(false);
  });


  it.each([false, true])("keeps a diamond entry and uses the configured master gender for command-spell source and summary in advanced mode %s", async advancedMode => {
    const action = { id: "spell", type: "commandSpell" as const, spell: "np_release" as const, target: null };
    const scene = makeScene("scene", "skill_1");
    scene.turns[0].preparationActions = [action];
    const advancedScene: AdvancedBattleScene = {
      id: "advanced_scene", startupActions: [],
      turns: [{ id: "advanced_turn", actions: [action] }], rules: [],
    };
    mockInvoke(async command => {
      if (command === "load_battle_scenes") return [scene];
      if (command === "load_advanced_battle_scenes") return [advancedScene];
      return [];
    });
    const props = { projectId: "project_1", advancedMode, partyLineup: [] };
    const view = renderWithTheme(<CommandEditor {...props} mysticCodeGender="female" />);
    if (advancedMode) await selectPreparation();
    const entry = await screen.findByRole("button", { name: "使用令咒" });
    expect(entry.querySelector(".command-diamond")).toBeInTheDocument();
    expect(entry.querySelector("img")).not.toBeInTheDocument();
    expect(document.querySelector(".command-row-source .command-spell-icon")).toHaveAttribute("src", femaleCommandSpellIcon);
    view.rerender(<CommandEditor {...props} mysticCodeGender="male" />);
    expect(entry.querySelector(".command-diamond")).toBeInTheDocument();
    expect(entry.querySelector("img")).not.toBeInTheDocument();
    expect(document.querySelector(".command-row-source .command-spell-icon")).toHaveAttribute("src", maleCommandSpellIcon);
    await userEvent.setup().click(entry);
    const source = screen.getByRole("button", { name: "令咒" });
    expect(source).toHaveAttribute("aria-pressed", "true");
    expect(within(source).getByRole("img", { name: "令咒" })).toHaveAttribute("src", maleCommandSpellIcon);
  });


  it("keeps the saved document visible when a backend mutation fails", async () => {
    vi.mocked(invoke).mockImplementation(async command => {
      if(command === "load_command_editor") return {scenes:[makeScene("stable","skill_1")],wave:0,turn:0};
      if(command === "mutate_command_editor") throw new Error("无法写入配置");
      return [];
    });
    renderWithTheme(<CommandEditor projectId="project_1" partyLineup={[]} />);
    await userEvent.click(await screen.findByRole("button",{name:"添加 Turn"}));
    expect(await screen.findByRole("alert")).toHaveTextContent("无法写入配置");
    expect(screen.getByRole("group", { name: "第 1/1 回合" })).toHaveTextContent("01/ 01");
    expect(screen.getByRole("button",{name:"添加 Turn"})).toBeEnabled();
  });


  it("asks before deleting a turn or wave whose only setting is a card combo", async () => {
    const scene = makeScene("scene", "skill_1");
    scene.turns = ["first", "second"].map(id => ({ ...scene.turns[0], id, preparationActions: [], attackPriority: [], cardCombo: "sameColor" as const }));
    mockInvoke(async command => command === "load_battle_scenes" ? [scene, { ...scene, id: "other" }] : []);
    renderWithTheme(<CommandEditor projectId="project_1" partyLineup={[]} />);
    await userEvent.click(await screen.findByRole("button", { name: "删除当前 Turn" }));
    expect(screen.getByRole("button", { name: "确认删除" })).toBeInTheDocument();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith("save_battle_scenes", expect.anything());
  });

  it("confirms deleting a configured turn without offering undo", async () => {
    const scene=makeScene("scene","skill_1");scene.turns.push({...scene.turns[0],id:"second",preparationActions:[]});
    mockInvoke(async command => command === "load_battle_scenes" ? [scene] : []);
    renderWithTheme(<CommandEditor projectId="project_1" partyLineup={[]} />);
    await userEvent.click(await screen.findByRole("button",{name:"删除当前 Turn"}));
    await userEvent.click(screen.getByRole("button",{name:"取消"}));
    expect(screen.getByRole("group", { name: "第 1/2 回合" })).toHaveTextContent("01/ 02");
    await userEvent.click(screen.getByRole("button",{name:"删除当前 Turn"}));
    await userEvent.click(screen.getByRole("button",{name:"确认删除"}));
    expect(await screen.findByRole("group", { name: "第 1/1 回合" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "撤销上次修改" })).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).not.toBeInTheDocument();
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("save_battle_scenes", expect.objectContaining({
      scenes: [expect.objectContaining({ turns: [expect.objectContaining({ id: "second" })] })],
    }));
  });


  it.each([false, true])("does not offer undo after adding a turn in advanced mode %s", async advancedMode => {
    mockInvoke(async () => []);
    renderWithTheme(<CommandEditor projectId="project_1" advancedMode={advancedMode} partyLineup={[]} />);
    await userEvent.click(await screen.findByRole("button", { name: "添加 Turn" }));
    expect(await screen.findByRole("group", { name: "第 2/2 回合" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "撤销上次修改" })).not.toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.some(([command, args]) => command === "mutate_command_editor" &&
      (args as { mutation: { type: string } }).mutation.type === "undo")).toBe(false);
  });


  it("shows one Battle at a time and keeps the editor body in a scroll region", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_battle_scenes") {
        return [makeScene("scene_1", "skill_1"), makeScene("scene_2", "skill_3")];
      }
      return [];
    });

    const { container } = renderWithTheme(
      <CommandEditor
        projectId="project_1"
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    expect(await screen.findByLabelText("第 1/2 面")).toBeInTheDocument();
    expect(screen.getByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).toBeInTheDocument();
    expect(screen.queryByLabelText(/^御主礼装 (?:释放 )?技能 3(?: |$)/)).not.toBeInTheDocument();
    expect(container.querySelector(".command-scroll-region")).not.toBeNull();

    await user.click(screen.getByRole("button", { name: "下一场战斗" }));

    expect(screen.getByLabelText("第 2/2 面")).toBeInTheDocument();
    expect(screen.getByLabelText(/^御主礼装 (?:释放 )?技能 3(?: |$)/)).toBeInTheDocument();
    expect(screen.queryByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).not.toBeInTheDocument();
  });


  it("adds, switches, and protects battle turns", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_battle_scenes") {
        return [makeScene("scene_1", "skill_1")];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    expect(await screen.findByRole("group", { name: "第 1/1 回合" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Turn 帮助" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "删除当前 Turn" })).toBeDisabled();

    await user.click(screen.getByRole("button", { name: "添加 Turn" }));

    expect(screen.getByRole("group", { name: "第 2/2 回合" })).toHaveTextContent("02/ 02");
    expect(screen.getByRole("button", { name: "删除当前 Turn" })).toBeEnabled();
    expect(screen.queryByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).not.toBeInTheDocument();
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        "save_battle_scenes",
        expect.objectContaining({
          scenes: [
            expect.objectContaining({
              turns: expect.arrayContaining([
                expect.objectContaining({ id: "scene_1_turn_1" }),
                expect.objectContaining({ preparationActions: [] }),
              ]),
            }),
          ],
        })
      );
    });

    await user.click(screen.getByRole("button", { name: "上一回合" }));
    expect(screen.getByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).toBeInTheDocument();
  });


  it("uses the advanced scene commands in advanced mode", async () => {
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
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    expect(await screen.findByText("冠位配置")).toBeInTheDocument();
    expect(screen.getByText("启动条件")).toBeInTheDocument();
    expect(screen.getByRole("button", {name:/控制行动/})).toBeInTheDocument();
    expect(screen.queryByRole("button", {name: "添加技能指令"})).not.toBeInTheDocument();
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("load_advanced_battle_scenes", {
      projectId: "project_1",
    });
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith("load_battle_scenes", {
      projectId: "project_1",
    });
  });


  it("adds and switches Grand Battle turns beside the action control", async () => {
    const user = userEvent.setup();
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [{
          id: "advanced_scene_1",
          startupActions: [{
            type: "equipment",
            id: "legacy_action",
            skill: "skill_1",
            target: null,
          }],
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
    await selectPreparation();

    expect(await screen.findByRole("button", {name: "添加技能指令"})).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "添加技能指令" })).toBeInTheDocument();
    const firstTurn = screen.getByRole("group", { name: "第 1/1 回合" });
    expect(firstTurn).toBeInTheDocument();
    expect(
      firstTurn.compareDocumentPosition(screen.getByRole("button", { name: "添加技能指令" }))
    ).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(screen.getByRole("button", { name: "删除当前 Turn" })).toBeDisabled();
    expect(screen.getByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "添加 Turn" }));

    expect(screen.getByRole("group", { name: "第 2/2 回合" })).toHaveTextContent("02/ 02");
    expect(screen.getByRole("button", { name: "删除当前 Turn" })).toBeEnabled();
    expect(screen.queryByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).not.toBeInTheDocument();
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        "save_advanced_battle_scenes",
        expect.objectContaining({
          scenes: [
            expect.objectContaining({
              startupActions: [],
              turns: [
                expect.objectContaining({
                  actions: [expect.objectContaining({ id: "legacy_action" })],
                }),
                expect.objectContaining({ actions: [] }),
              ],
            }),
          ],
        })
      );
    });

    await user.click(screen.getByRole("button", { name: "上一回合" }));
    expect(screen.getByLabelText(/^御主礼装 (?:释放 )?技能 1(?: |$)/)).toBeInTheDocument();
  });


  it("marks the support servant avatar in advanced command settings", async () => {
    mockInvoke(async (cmd: string) => {
      if (cmd === "load_advanced_battle_scenes") {
        return [];
      }
      if (cmd === "get_servant_face_path") {
        return null;
      }
      return [];
    });

    const altria = makeServant(2, "乙");
    const partyLineup = [
      makeServant(1, "甲"),
      altria,
      makeServant(3, "丙"),
      altria,
      makeServant(5, "戊"),
      makeServant(6, "己"),
    ];
    renderWithTheme(
      <CommandEditor
        projectId="project_1"
        advancedMode
        partyLineup={partyLineup}
        partyMembers={partyLineup.map((servant, index) => ({
          servant,
          isSupport: index === 3,
        }))}
      />
    );

    await screen.findByText("冠位配置");
    await userEvent.click(screen.getByRole("button", {name:"选择主冠位"}));

    const altriaButtons = screen.getAllByRole("button", { name: "乙" });
    expect(altriaButtons).toHaveLength(2);
    expect(altriaButtons[0].querySelector(".battle-support-badge")).toBeNull();
    expect(altriaButtons[1].querySelector(".battle-support-badge")).not.toBeNull();
    expect(screen.getByRole("dialog", {name:"更换冠位从者"}).querySelectorAll(".battle-support-badge")).toHaveLength(1);
  });
});
