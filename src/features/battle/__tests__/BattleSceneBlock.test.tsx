import { afterEach,describe,expect,it,vi } from "vitest";

import { screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { BattleSceneBlock } from "../BattleSceneBlock";

import type { BattleTurn } from "../../../types/command";



import { makeScene } from "./helpers/BattleSceneBlockFixtures";

import { PARTY } from "./helpers/BattleSceneBlockFixtures";







describe("BattleSceneBlock staged action editor", () => {

  afterEach(() => {
    vi.mocked(invoke).mockClear();
  });


  it("shows enemy target selection as unset by default", () => {
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={vi.fn()} />
    );

    expect(screen.getByText("敌方目标选择")).toBeInTheDocument();
    expect(
      screen.getByRole("group", { name: "敌方目标选择" })
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "未选择" })).toBeNull();
    expect(screen.getAllByRole("button", { name: /敌人/ })).toHaveLength(6);
  });


  it("edits an existing skill without appending it or changing its identity", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    const original = {type:"servant" as const,id:"existing",servant:"servant_1",skill:"skill_1",target:null};
    renderWithTheme(<BattleSceneBlock scene={makeScene({preparationActions:[original]})} partyServants={PARTY} onChange={onChange} />);
    expect(screen.queryByText("技能指令")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button",{name:"编辑行动 1"}));
    await user.click(screen.getByRole("button",{name:"乙"}));
    await user.click(screen.getByRole("button",{name:"技能 2"}));
    await user.click(screen.getByRole("button",{name:"无目标"}));
    expect(onChange.mock.calls[0][0].preparationActions).toEqual([expect.objectContaining({id:"existing",servant:"servant_2",skill:"skill_2"})]);
  });


  it("cancels skill editing and disables invalid reorder directions", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    renderWithTheme(<BattleSceneBlock scene={makeScene({preparationActions:[{type:"equipment",id:"original",skill:"skill_1",target:null}]})} partyServants={PARTY} onChange={onChange} />);
    expect(screen.getByRole("button",{name:"上移行动 1"})).toBeDisabled();
    expect(screen.getByRole("button",{name:"下移行动 1"})).toBeDisabled();
    await user.click(screen.getByRole("button",{name:"编辑行动 1"}));
    expect(screen.getByRole("button",{name:"删除行动"})).toBeDisabled();
    await user.click(screen.getByRole("button",{name:"撤销添加行动"}));
    expect(onChange).not.toHaveBeenCalled();
  });


  it("uses the shared mystic code fallback in saved equipment actions", async () => {
    renderWithTheme(<BattleSceneBlock
      scene={makeScene({ preparationActions: [{ type: "equipment", id: "equipment", skill: "skill_1", target: null }] })}
      partyServants={PARTY}
      onChange={vi.fn()}
    />);
    const summary = screen.getByLabelText("御主礼装 释放 技能 1");
    const icon = summary.querySelector(".battle-mystic-code-icon") as HTMLElement;
    expect(await within(icon).findByText("礼", { exact: true })).toBeInTheDocument();
    expect(within(summary).queryByText("御主", { exact: true })).not.toBeInTheDocument();
  });


  it("cancels an inline edit with Escape without changing the saved action", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    renderWithTheme(<BattleSceneBlock scene={makeScene({preparationActions:[{type:"equipment",id:"original",skill:"skill_1",target:null}]})} partyServants={PARTY} onChange={onChange} />);
    await user.click(screen.getByRole("button",{name:"编辑行动 1"}));
    await user.click(screen.getByRole("button",{name:"甲"}));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("button",{name:"撤销添加行动"})).not.toBeInTheDocument();
    expect(screen.getByRole("button",{name:"删除行动"})).toBeEnabled();
    expect(onChange).not.toHaveBeenCalled();
  });


  it("updates and toggles off the enemy target", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const { rerender } = renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={onChange} />
    );

    await user.click(screen.getByRole("button", { name: "敌人 5" }));

    expect(onChange).toHaveBeenCalledTimes(1);
    expect((onChange.mock.calls[0][0] as BattleTurn).enemyTarget).toBe(
      "enemy_5"
    );

    rerender(
      <BattleSceneBlock
        scene={makeScene({ enemyTarget: "enemy_5" })}
        partyServants={PARTY}
        onChange={onChange}
      />
    );
    await user.click(screen.getByRole("button", { name: "敌人 5" }));

    expect((onChange.mock.calls[1][0] as BattleTurn).enemyTarget).toBeNull();
  });


  it("shows the preparation source picker when the add row is clicked", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={vi.fn()} />
    );

    await user.click(screen.getByRole("button", { name: "添加技能指令" }));

    expect(screen.getByRole("button", { name: "甲" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "乙" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "丙" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /御主/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "令咒" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /敌方/ })).not.toBeInTheDocument();
  });


  it("appends an enemy target preparation action", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={onChange} />
    );

    await user.click(screen.getByRole("button", { name: "选择敌方目标" }));
    await user.click(within(screen.getByRole("group", { name: "选择敌方目标" })).getByRole("button", { name: "敌人 3" }));

    expect(onChange).toHaveBeenCalledTimes(1);
    expect((onChange.mock.calls[0][0] as BattleTurn).preparationActions[0]).toMatchObject({
      type: "enemyTarget",
      target: "enemy_3",
    });
  });


  it("appends an ordered servant preparation action after source, skill, and target are selected", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={onChange} />
    );

    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", { name: "技能 3" }));
    await user.click(screen.getByRole("button", { name: "乙" }));

    expect(onChange).toHaveBeenCalledTimes(1);
    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.preparationActions).toHaveLength(1);
    expect(next.preparationActions[0]).toMatchObject({
      type: "servant",
      servant: "servant_1",
      skill: "skill_3",
      target: "servant_2",
    });
    expect(next.servantActions).toEqual([]);
  });


  it("offers both a servant target and no target for a mixed-targeting skill", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_servant_skill_targeting") {
        const invokeArgs = args as { servantId?: number } | undefined;
        if (invokeArgs?.servantId !== 1) return [];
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
      if (cmd === "get_skill_icon_paths") {
        return [
          { path: null, name: "技能 1" },
          { path: null, name: "技能 2" },
          { path: null, name: "技能 3" },
        ];
      }
      if (cmd === "get_servant_skill_selection") return [];
      return null;
    });
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={onChange} />
    );

    await waitFor(() =>
      expect(vi.mocked(invoke)).toHaveBeenCalledWith("get_servant_skill_targeting", {
        servantId: 1,
        variantKey: "1",
      })
    );
    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", { name: "技能 2" }));

    expect(screen.getByRole("button", { name: "无目标" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "乙" })).toBeInTheDocument();
    expect(screen.getByText("该技能存在可选择目标与无需选择目标两种形态")).toHaveClass(
      "battle-targeting-mode-hint"
    );

    await user.click(screen.getByRole("button", { name: "无目标" }));
    expect((onChange.mock.calls[0][0] as BattleTurn).preparationActions[0]).toMatchObject({
      servant: "servant_1",
      skill: "skill_2",
      target: null,
    });
  });


  it("asks for a servant skill selection before saving the action", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_servant_skill_selection") {
        const invokeArgs = args as { servantId?: number } | undefined;
        if (invokeArgs?.servantId !== 1) return [];
        return [
          {
            servantCollectionNo: 1,
            skillId: 101,
            skillNum: 1,
            selectionType: "selectTreasureDeviceInfo",
            supplementaryTypes: ["commandTypeSelfTreasureDevice"],
            options: [
              { index: 0, label: "攻击" },
              { index: 1, label: "防御" },
            ],
          },
        ];
      }
      if (cmd === "get_servant_skill_targeting") return [];
      if (cmd === "get_skill_icon_paths") {
        return [
          { path: null, name: "技能 1" },
          { path: null, name: "技能 2" },
          { path: null, name: "技能 3" },
        ];
      }
      return null;
    });
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={onChange} />
    );

    await waitFor(() =>
      expect(vi.mocked(invoke)).toHaveBeenCalledWith("get_servant_skill_selection", {
        servantId: 1,
        variantKey: "1",
      })
    );
    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", { name: "技能 1" }));

    expect(screen.getByRole("button", { name: "攻击" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "防御" }));

    await waitFor(() => expect(onChange).toHaveBeenCalledTimes(1));
    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.preparationActions[0]).toMatchObject({
      type: "servant",
      skill: "skill_1",
      skillSelection: {
        type: "selectTreasureDeviceInfo",
        index: 1,
        optionCount: 2,
        label: "防御",
      },
      target: null,
    });
  });


  it("adds an equipment Order Change action from one front slot and one back slot", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={onChange} />
    );

    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: /御主/ }));
    await user.click(screen.getByRole("button", { name: "技能 2" }));
    await user.click(screen.getByRole("button", { name: "换人技能" }));

    expect(screen.getByRole("button", { name: "丁" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "乙" }));
    await user.click(screen.getByRole("button", { name: "戊" }));

    expect(onChange).toHaveBeenCalledTimes(1);
    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.preparationActions[0]).toMatchObject({
      type: "equipment",
      skill: "skill_2",
      target: null,
      orderChange: {
        front: "servant_2",
        back: "servant_5",
      },
    });
  });


  it("marks the support servant avatar in the Order Change picker", async () => {
    const user = userEvent.setup();
    const lineupWithSupportInBackline = [
      PARTY[0],
      PARTY[1],
      PARTY[2],
      PARTY[0],
      PARTY[3],
      PARTY[4],
    ];
    const { container } = renderWithTheme(
      <BattleSceneBlock
        scene={makeScene()}
        partyServants={lineupWithSupportInBackline}
        partyMembers={lineupWithSupportInBackline.map((servant, index) => ({
          servant,
          isSupport: index === 3,
        }))}
        onChange={vi.fn()}
      />
    );

    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: /御主/ }));
    await user.click(screen.getByRole("button", { name: "技能 2" }));
    await user.click(screen.getByRole("button", { name: "换人技能" }));

    const altriaButtons = screen.getAllByRole("button", { name: "甲" });
    expect(altriaButtons).toHaveLength(2);
    expect(altriaButtons[0].querySelector(".battle-support-badge")).toBeNull();
    expect(altriaButtons[1].querySelector(".battle-support-badge")).not.toBeNull();
    expect(container.querySelectorAll(".battle-support-badge")).toHaveLength(1);
  });


  it("does not allow empty Order Change back slots to be selected", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene()}
        partyServants={[PARTY[0], PARTY[1], PARTY[2], PARTY[3], null, null]}
        onChange={onChange}
      />
    );

    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: /御主/ }));
    await user.click(screen.getByRole("button", { name: "技能 2" }));
    await user.click(screen.getByRole("button", { name: "换人技能" }));
    await user.click(screen.getByRole("button", { name: "甲" }));

    expect(screen.getByRole("button", { name: "位置 5 未配置从者" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "位置 5 未配置从者" }));

    expect(onChange).not.toHaveBeenCalled();
  });


  it("uses the post-Order Change front line when adding later actions in the same scene", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          preparationActions: [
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
        })}
        partyServants={PARTY}
        onChange={vi.fn()}
      />
    );

    await user.click(screen.getByRole("button", { name: "添加技能指令" }));

    expect(screen.getByRole("button", { name: "丁" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "乙" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "丙" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "甲" })).not.toBeInTheDocument();
  });


  it("removes an existing preparation row through its hover delete button", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          preparationActions: [
            {
              type: "equipment",
              id: "eq_1",
              skill: "skill_2",
              target: null,
            },
          ],
        })}
        partyServants={PARTY}
        onChange={onChange}
      />
    );

    await user.click(screen.getByRole("button", { name: "删除行动" }));

    expect(onChange).toHaveBeenCalledTimes(1);
    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.preparationActions).toEqual([]);
  });


  it("cancels an in-progress preparation action from the left-side delete control", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={vi.fn()} />
    );

    await user.click(screen.getByRole("button", { name: "添加技能指令" }));
    await user.click(screen.getByRole("button", { name: "撤销添加行动" }));

    expect(screen.queryByRole("button", { name: "甲" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "添加技能指令" })).toBeInTheDocument();
  });
});
