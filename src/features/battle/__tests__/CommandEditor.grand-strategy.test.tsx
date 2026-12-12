

import { describe,expect,it } from "vitest";

import { screen } from "@testing-library/react";

import userEvent from "@testing-library/user-event";


import { renderWithTheme } from "../../../test/renderWithTheme";


import type { AdvancedBattleScene } from "../../../types/command";


import type { GrandCardStrategy } from "../../../types/project";




import { CommandEditor } from "./helpers/CommandEditorHarness";

import { mockInvoke } from "./helpers/CommandEditorFixtures";

import { makeServant } from "./helpers/CommandEditorFixtures";


describe("CommandEditor pagination", () => {


  it("shows grand card rules in the attack step without redundant ordering controls", async () => {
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
        grandServants={[{ slotIndex: 0, npCard: "auto", priority: "damage" }]}
        grandCardPriorityEnabled
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    await user.click(await screen.findByRole("button", {name:/攻击阶段/}));
    expect(screen.getByRole("button", {name:"添加规则"})).toBeInTheDocument();
    expect(screen.queryByText("技能指令")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /上移/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /下移/ })).not.toBeInTheDocument();
    expect(screen.queryByText("连携")).not.toBeInTheDocument();
    expect(screen.queryByText("必须包含")).not.toBeInTheDocument();
    expect(screen.queryByText("排除")).not.toBeInTheDocument();
  });


  it("hides grand card strategy when the feature toggle is disabled", async () => {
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
        grandServants={[{ slotIndex: 0, npCard: "auto", priority: "damage" }]}
        grandCardPriorityEnabled={false}
        partyLineup={[
          makeServant(1, "甲"),
          makeServant(2, "乙"),
          makeServant(3, "丙"),
        ]}
      />
    );

    await userEvent.setup().click(await screen.findByRole("button", { name: /攻击阶段/ }));

    expect(screen.queryByRole("button", { name: /指令卡策略/ })).not.toBeInTheDocument();
  });


  it("saves grand card rules to the selected turn and restores them when reopening", async () => {
    const user = userEvent.setup();
    const legacyStrategy: GrandCardStrategy = {
      customRules: [{
        id: "legacy",
        name: "旧规则",
        slots: Array.from({ length: 3 }, () => ({ servantId: null, kind: "any", color: "any" })),
      }],
    };
    let saved: AdvancedBattleScene[] = [{
      id: "grand",
      rules: [],
      turns: [{ id: "first", actions: [] }],
    }];
    mockInvoke(async (command, args) => {
      if (command === "load_advanced_battle_scenes") return saved;
      if (command === "save_advanced_battle_scenes") {
        saved = (args as { scenes: AdvancedBattleScene[] }).scenes;
        return null;
      }
      return [];
    });
    const editor = () => (
      <CommandEditor
        projectId="grand-turn-rules"
        advancedMode
        grandCardPriorityEnabled
        grandCardStrategy={legacyStrategy}
        partyLineup={[makeServant(1, "甲", "buster"), makeServant(2, "乙"), makeServant(3, "丙")]}
      />
    );
    const { unmount } = renderWithTheme(editor());

    await user.click(await screen.findByRole("button", { name: /攻击阶段/ }));
    expect(screen.getByText("TURN 01")).toBeInTheDocument();
    expect(screen.queryByText(/WAVE/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "下一场战斗" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "删除旧规则" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "添加 Turn" }));
    expect(await screen.findByText("TURN 02")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "删除旧规则" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "添加规则" }));

    expect(screen.queryByRole("region", { name: "设置策略" })).not.toBeInTheDocument();
    await user.click(await screen.findByRole("button", { name: /第 1 张，任意从者/ }));
    expect(await screen.findByRole("region", { name: "设置策略" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "设置策略" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "冠位从者" }));
    expect(screen.getByRole("group", { name: "指令卡类型" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "重选" }));
    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", { name: "宝具" }));
    expect(screen.queryByRole("region", { name: "设置策略" })).not.toBeInTheDocument();

    const secondTurn = saved[0].turns?.[1];
    expect(saved[0].turns?.[0].grandCardStrategy).toBeUndefined();
    expect(secondTurn?.grandCardStrategy?.customRules).toHaveLength(1);
    expect(secondTurn?.grandCardStrategy?.customRules?.[0]).toMatchObject({
      slots: [
        expect.objectContaining({
          servantId: 1,
          grandServant: false,
          kind: "np",
          color: "buster",
        }),
        expect.objectContaining({ servantId: null }),
        expect.objectContaining({ servantId: null }),
      ],
    });

    expect(screen.getAllByRole("button", { name: /任意从者/ })).toHaveLength(2);
    unmount();
    renderWithTheme(editor());
    await user.click(await screen.findByRole("button", { name: /攻击阶段/ }));
    expect(screen.getByRole("button", { name: /第 1 张，任意从者/ })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "下一回合" }));
    expect(screen.getByRole("button", { name: /第 1 张，甲，宝具/ })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "删除自定义规则" }));
    expect(saved[0].turns?.[1].grandCardStrategy).toMatchObject({ customRules: [] });
    await user.click(screen.getByRole("button", { name: "上一回合" }));
    expect(screen.getByRole("button", { name: /第 1 张，任意从者/ })).toBeInTheDocument();
  });
});
