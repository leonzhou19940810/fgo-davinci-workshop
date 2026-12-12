import { afterEach,describe,expect,it,vi } from "vitest";

import { cleanup,screen } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { BattleSceneBlock } from "../BattleSceneBlock";

import type { BattleTurn } from "../../../types/command";


import type { PartyMember } from "../../team/partyServants";

import { makeScene } from "./helpers/BattleSceneBlockFixtures";

import { PARTY } from "./helpers/BattleSceneBlockFixtures";

import { HABETROT } from "./helpers/BattleSceneBlockFixtures";

import { makeServant } from "./helpers/BattleSceneBlockFixtures";

import { ARASH } from "./helpers/BattleSceneBlockFixtures";




describe("BattleSceneBlock staged action editor", () => {

  afterEach(() => {
    vi.mocked(invoke).mockClear();
  });


  it("adds an advanced rule without opening its strategy editor", async () => {
    const onChange = vi.fn(); const user = userEvent.setup();
    renderWithTheme(<BattleSceneBlock scene={makeScene({attackMode:"advanced"})} partyServants={PARTY} turnAttackModesEnabled onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: "添加规则" }));
    expect(onChange).toHaveBeenCalledOnce();
    expect(onChange.mock.calls[0][0].advancedCardStrategy.customRules).toHaveLength(1);
    expect(screen.queryByRole("region", { name: "设置策略" })).not.toBeInTheDocument();
  });


  it("allows all six configured servants in advanced card rules and pads unavailable slots", async () => {
    const user = userEvent.setup(); const onChange = vi.fn();
    const rules = [{id:"rule",name:"自定义规则",slots:[0,1,2].map(()=>({memberId:null,slotIndex:null,servantId:null,isSupport:false,grandServant:false,kind:"any" as const,color:"any" as const}))}];
    renderWithTheme(<BattleSceneBlock scene={makeScene({attackMode:"advanced",advancedCardStrategy:{customRules:rules}})} partyServants={PARTY.slice(0,5)} turnAttackModesEnabled onChange={onChange} />);
    await user.click(screen.getByRole("button",{name:/第 1 张，任意从者/}));
    expect(screen.getByRole("button",{name:"位置 6 未配置从者"})).toBeDisabled();
    await user.click(screen.getByRole("button",{name:"戊"}));
    expect(onChange).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button",{name:"撤销添加行动"}));
    expect(onChange).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button",{name:/第 1 张，任意从者/}));
    await user.click(screen.getByRole("button",{name:"戊"}));
    await user.click(screen.getByRole("button",{name:"宝具"}));
    expect(onChange.mock.calls[0][0].advancedCardStrategy.customRules[0].slots[0]).toMatchObject({slotIndex:4,servantId:5});
  });


  it("uses the post-Order Change front line for attacks in the same scene", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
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
        onChange={onChange}
      />
    );

    await user.click(screen.getAllByRole("button", { name: "未设置攻击" })[0]);
    await user.click(screen.getByRole("button", { name: "丁" }));
    await user.click(screen.getByRole("button", { name: "红卡" }));

    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.attackPriority).toHaveLength(3);
    expect(next.attackPriority[0]).toMatchObject({
      card: "servant_1_buster",
    });
  });


  it("keeps end-of-turn skill exits available for attacks in the same scene", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          preparationActions: [
            {
              type: "servant",
              id: "sa_1",
              servant: "servant_1",
              skill: "skill_3",
              target: null,
            },
          ],
        })}
        partyServants={[HABETROT, PARTY[1], PARTY[2], PARTY[3], PARTY[4], PARTY[5]]}
        onChange={vi.fn()}
      />
    );

    await user.click(screen.getAllByRole("button", { name: "未设置攻击" })[0]);

    expect(screen.getByRole("button", { name: "哈贝特洛特" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "乙" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "丙" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "丁" })).not.toBeInTheDocument();
  });


  it("shows three fixed attack chain rows for an empty scene", () => {
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={vi.fn()} />
    );

    expect(screen.getByText("指令卡一")).toBeInTheDocument();
    expect(screen.getByText("指令卡二")).toBeInTheDocument();
    expect(screen.getByText("指令卡三")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "未设置攻击" })).toHaveLength(3);
    expect(screen.getAllByRole("button", { name: "请选择从者" })).toHaveLength(3);
    expect(screen.queryAllByRole("button", { name: "清除指令卡" })).toHaveLength(0);
    expect(screen.queryByRole("combobox", { name: "攻击模式" })).not.toBeInTheDocument();
  });


  it("preserves hidden strategies when switching attack modes", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const scene = makeScene({
      attackMode: "critical",
      criticalStrategy: {
        memberPriority: [{ memberId: "slot-1", slotIndex: 0, servantId: 1, isSupport: false }],
        chainPriority: ["quick", "mighty", "buster", "arts"],
      },
      advancedCardStrategy: { customRules: [] },
    });
    renderWithTheme(
      <BattleSceneBlock
        scene={scene}
        partyServants={PARTY}
        turnAttackModesEnabled
        onChange={onChange}
      />
    );

    await user.click(screen.getByRole("button", { name: "普通模式" }));

    expect(onChange).toHaveBeenCalledWith(expect.objectContaining({
      attackMode: "normal",
      criticalStrategy: scene.criticalStrategy,
      advancedCardStrategy: scene.advancedCardStrategy,
    }));
  });


  it("shows configured owned and support frontline members plus chain priorities", () => {
    const duplicate = makeServant(10, "同名从者");
    const members: PartyMember[] = [
      { memberId: "owned", servant: duplicate, isSupport: false },
      { memberId: "support", servant: duplicate, isSupport: true },
      { memberId: "empty", servant: null, isSupport: false },
      { memberId: "backline", servant: makeServant(11, "后排从者"), isSupport: false },
    ];
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({ attackMode: "critical" })}
        partyServants={members.map((member) => member.servant)}
        partyMembers={members}
        turnAttackModesEnabled
        onChange={vi.fn()}
      />
    );

    expect(screen.getAllByRole("button", { name: /同名从者，拖动调整优先级/ })).toHaveLength(2);
    expect(screen.getByLabelText("助战")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /从者 3，拖动调整优先级/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /后排从者，拖动调整优先级/ })).not.toBeInTheDocument();
    expect(screen.getByText("连携优先级")).toBeInTheDocument();
    for (const label of ["精湛连携", "力击连携", "技击连携", "迅击连携"]) {
      expect(screen.getByRole("button", { name: `${label}，拖动调整优先级` })).toBeInTheDocument();
    }
  });


  it("embeds the advanced card-rule editor without the Grand servant option", async () => {
    const user = userEvent.setup();
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          attackMode: "advanced",
          advancedCardStrategy: {
            customRules: [{
              id: "rule-1",
              name: "普通高级规则",
              slots: [0, 1, 2].map(() => ({
                memberId: null,
                slotIndex: null,
                servantId: null,
                isSupport: false,
                grandServant: false,
                kind: "any" as const,
                color: "any" as const,
              })),
            }],
          },
        })}
        partyServants={PARTY}
        turnAttackModesEnabled
        onChange={vi.fn()}
      />
    );

    expect(screen.queryByRole("button", { name: "指令卡策略" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "添加规则" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /第 1 张，任意从者/ }));

    expect(await screen.findByText("设置策略")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "任意从者" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "冠位从者" })).not.toBeInTheDocument();
  });


  it("updates a fixed attack chain row from servant and card choice", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={onChange} />
    );

    await user.click(screen.getAllByRole("button", { name: "未设置攻击" })[0]);
    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", { name: "红卡" }));

    expect(onChange).toHaveBeenCalledTimes(1);
    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.attackPriority).toHaveLength(3);
    expect(next.attackPriority[0]).toMatchObject({
      card: "servant_1_buster",
    });
    expect(next.attackPriority[1].card).toBeNull();
    expect(next.attackPriority[2].card).toBeNull();
  });


  it("supports setting a fixed attack chain row to any command card", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock scene={makeScene()} partyServants={PARTY} onChange={onChange} />
    );

    await user.click(screen.getAllByRole("button", { name: "未设置攻击" })[1]);

    expect(screen.getByRole("button", { name: "甲" })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /添加一项新的行动/ })).toHaveLength(1);

    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", { name: "任意" }));

    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.attackPriority[1]).toMatchObject({
      card: "servant_1_all",
    });
  });


  it("reselects a completed attack's servant in place and cancels without changing the saved attack", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const attackPriority = [
      { id: "attack-first", card: "servant_1_buster" },
      { id: "attack-second", card: "servant_2_arts" },
      { id: "attack-third", card: null },
    ];
    renderWithTheme(<BattleSceneBlock step="attack" scene={makeScene({ attackPriority })} partyServants={PARTY} onChange={onChange} />);
    await user.click(screen.getByRole("button", { name: "重新选择甲" }));
    expect(screen.getByText("选择前排从者")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "乙" }));
    expect(screen.getByRole("group", { name: "攻击类型" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "撤销添加行动" }));
    expect(onChange).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "重新选择甲" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "重新选择甲" }));
    await user.click(screen.getByRole("button", { name: "乙" }));
    await user.click(screen.getByRole("button", { name: "绿卡" }));
    expect(onChange).toHaveBeenCalledOnce();
    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.attackPriority).toEqual([
      expect.objectContaining({ id: "attack-first", card: "servant_2_quick", servantId: 2 }),
      attackPriority[1], attackPriority[2],
    ]);
  });


  it("uses the post-NP replacement lineup when setting later attack rows", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          attackPriority: [
            { id: "atk_1", card: "servant_1_np" },
            { id: "atk_2", card: null },
            { id: "atk_3", card: null },
          ],
        })}
        partyServants={[ARASH, PARTY[1], PARTY[2], PARTY[3], PARTY[4], PARTY[5]]}
        onChange={onChange}
      />
    );

    expect(screen.getByRole("button", { name: "阿拉什 宝具" })).toBeInTheDocument();

    await user.click(screen.getAllByRole("button", { name: "未设置攻击" })[0]);

    expect(screen.getByRole("button", { name: "丁" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "乙" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "丙" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "阿拉什" })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "丁" }));
    await user.click(screen.getByRole("button", { name: "红卡" }));

    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.attackPriority[1]).toMatchObject({
      card: "servant_1_buster",
      servantId: 4,
    });
  });


  it("clears a fixed attack chain row without removing it", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          attackPriority: [
            { id: "atk_1", card: "servant_1_buster", memberId: "slot-1", servantId: 444, isSupport: true },
            { id: "atk_2", card: null },
            { id: "atk_3", card: null },
          ],
        })}
        partyServants={PARTY}
        onChange={onChange}
      />
    );

    await user.click(screen.getAllByRole("button", { name: "清除指令卡" })[0]);

    const next = onChange.mock.calls[0][0] as BattleTurn;
    expect(next.attackPriority).toHaveLength(3);
    expect(next.attackPriority[0]).toEqual({
      id: "atk_1", card: null, memberId: null, servantId: null, isSupport: false,
    });
  });


  it("appends and removes fallback attack priority rows after the fixed chain", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          attackPriority: [
            { id: "atk_1", card: null },
            { id: "atk_2", card: null },
            { id: "atk_3", card: null },
          ],
        })}
        partyServants={PARTY}
        onChange={onChange}
      />
    );

    await user.click(screen.getByRole("button", { name: /添加一项新的行动/ }));
    await user.click(screen.getByRole("button", { name: "甲" }));
    await user.click(screen.getByRole("button", { name: "红卡" }));

    const appended = onChange.mock.calls[0][0] as BattleTurn;
    expect(appended.attackPriority).toHaveLength(4);
    expect(appended.attackPriority[3]).toMatchObject({
      card: "servant_1_buster",
    });

    onChange.mockClear();
    cleanup();
    renderWithTheme(
      <BattleSceneBlock scene={appended} partyServants={PARTY} onChange={onChange} />
    );
    await user.click(screen.getByRole("button", { name: "删除行动" }));

    const removed = onChange.mock.calls[0][0] as BattleTurn;
    expect(removed.attackPriority).toHaveLength(3);
  });


  it("pads legacy attack priority while preserving fallback rows", () => {
    renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          attackPriority: [
            { id: "atk_1", card: "servant_1_np" },
            { id: "atk_2", card: "servant_2_buster" },
            { id: "atk_3", card: "servant_3_arts" },
            { id: "atk_4", card: "servant_1_quick" },
          ],
        })}
        partyServants={PARTY}
        onChange={vi.fn()}
      />
    );

    expect(screen.getByText("指令卡一")).toBeInTheDocument();
    expect(screen.getByText("指令卡二")).toBeInTheDocument();
    expect(screen.getByText("指令卡三")).toBeInTheDocument();
    expect(screen.queryByText("备用 1")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "甲 绿卡攻击" })).toBeInTheDocument();
  });
});
