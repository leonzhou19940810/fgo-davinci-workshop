import { afterEach,describe,expect,it,vi } from "vitest";

import { screen,waitFor,within } from "@testing-library/react";


import { invoke } from "@tauri-apps/api/core";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { BattleSceneBlock } from "../BattleSceneBlock";




import { makeScene } from "./helpers/BattleSceneBlockFixtures";

import { PARTY } from "./helpers/BattleSceneBlockFixtures";




import { WAVER } from "./helpers/BattleSceneBlockFixtures";

import { TYPHON_WAVER_MEMBERS } from "./helpers/BattleSceneBlockFixtures";

import { MERLIN } from "./helpers/BattleSceneBlockFixtures";

import { TYPHON } from "./helpers/BattleSceneBlockFixtures";
describe("BattleSceneBlock staged action editor", () => {

  afterEach(() => {
    vi.mocked(invoke).mockClear();
  });


  it("renders targeted servant actions with separate source, skill and target columns", () => {
    const { container } = renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          preparationActions: [
            {
              type: "servant",
              id: "sa_1",
              servant: "servant_1",
              skill: "skill_1",
              target: "servant_2",
            },
          ],
        })}
        partyServants={PARTY}
        onChange={vi.fn()}
      />
    );

    const summary = container.querySelector(".battle-action-summary");
    const children = Array.from(summary?.querySelectorAll(".command-row-source > *, .command-row-skill > *, .command-row-outcome > *") ?? []);
    expect(children[0]).toHaveClass("battle-inline-face");
    expect(summary).toHaveAccessibleName("甲 释放 技能 1 to 乙");
    expect(children[2]).toHaveTextContent("释放");
    expect(children[3]).toHaveClass("battle-inline-skill-icon");
    expect(children[4]).toHaveTextContent("技能 1");
    expect(children[5]).toHaveClass("battle-inline-face");
    expect(children[6]).toHaveTextContent("乙");
    expect(summary?.querySelector(".command-row-outcome .battle-action-to")).toBeNull();
  });


  it("shows localized skill names on servant action summary icons", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_skill_icon_paths") {
        return [
          { path: "/tmp/skill-1.png", name: "缓冲技能 A" },
          { path: null, name: "" },
          { path: null, name: "" },
        ];
      }
      return null;
    });

    const { container } = renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          preparationActions: [
            {
              type: "servant",
              id: "sa_1",
              servant: "servant_1",
              skill: "skill_1",
              target: "servant_2",
            },
          ],
        })}
        partyServants={PARTY}
        onChange={vi.fn()}
      />
    );

    const summary = container.querySelector(".battle-action-summary");
    const skillIcon = summary?.querySelector(".battle-inline-skill-icon");
    expect(summary).toHaveAccessibleName("甲 释放 技能 1 to 乙");
    await waitFor(() => {
      expect(skillIcon).toHaveAttribute("title", "缓冲技能 A");
      expect(summary?.querySelector(".command-row-skill-name")).toHaveTextContent("缓冲技能 A");
    });
  });


  it("does not display a back-line member action as the front support fallback", () => {
    const { container } = renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          preparationActions: [
            {
              type: "servant",
              id: "sa_waver_backline",
              servant: "servant_1",
              servantMemberId: "slot-waver",
              servantId: WAVER.id,
              servantIsSupport: false,
              skill: "skill_1",
              target: null,
            },
          ],
        })}
        partyServants={TYPHON_WAVER_MEMBERS.map((member) => member.servant)}
        partyMembers={TYPHON_WAVER_MEMBERS}
        onChange={vi.fn()}
      />
    );

    const summary = container.querySelector(".battle-action-summary");
    expect(summary).toHaveAccessibleName("从者 释放 技能 1");
    expect(summary).not.toHaveTextContent("堤丰·厄斐墨洛斯");
    expect(summary).not.toHaveTextContent("诸葛孔明〔埃尔梅罗Ⅱ世〕");
  });


  it("displays Waver member actions after Order Change brings him forward", () => {
    const { container } = renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          preparationActions: [
            {
              type: "equipment",
              id: "eq_order_change",
              skill: "skill_3",
              target: null,
              orderChange: {
                front: "servant_2",
                frontMemberId: "slot-merlin",
                frontServantId: MERLIN.id,
                frontIsSupport: false,
                back: "servant_4",
                backMemberId: "slot-waver",
                backServantId: WAVER.id,
                backIsSupport: false,
              },
            },
            {
              type: "servant",
              id: "sa_waver_1",
              servant: "servant_1",
              servantMemberId: "slot-waver",
              servantId: WAVER.id,
              servantIsSupport: false,
              skill: "skill_1",
              target: "servant_1",
              targetMemberId: "slot-typhon",
              targetServantId: TYPHON.id,
              targetIsSupport: true,
            },
            {
              type: "servant",
              id: "sa_waver_2",
              servant: "servant_1",
              servantMemberId: "slot-waver",
              servantId: WAVER.id,
              servantIsSupport: false,
              skill: "skill_2",
              target: null,
            },
            {
              type: "servant",
              id: "sa_waver_3",
              servant: "servant_1",
              servantMemberId: "slot-waver",
              servantId: WAVER.id,
              servantIsSupport: false,
              skill: "skill_3",
              target: null,
            },
          ],
        })}
        partyServants={TYPHON_WAVER_MEMBERS.map((member) => member.servant)}
        partyMembers={TYPHON_WAVER_MEMBERS}
        onChange={vi.fn()}
      />
    );

    const summaries = Array.from(container.querySelectorAll(".battle-action-summary"));
    expect(summaries[1]).toHaveTextContent("堤丰·厄斐墨洛斯");
    expect(summaries[1]).toHaveAccessibleName(
      "诸葛孔明〔埃尔梅罗Ⅱ世〕 释放 技能 1 to 堤丰·厄斐墨洛斯"
    );
    expect(summaries[2]).toHaveAccessibleName("诸葛孔明〔埃尔梅罗Ⅱ世〕 释放 技能 2");
    expect(summaries[3]).toHaveAccessibleName("诸葛孔明〔埃尔梅罗Ⅱ世〕 释放 技能 3");
  });


  it("renders Order Change actions with both servant faces", () => {
    const { container } = renderWithTheme(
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

    const summary = container.querySelector(".battle-action-summary");
    const children = Array.from(summary?.querySelectorAll(".command-row-source > *, .command-row-skill > *, .command-row-outcome > *") ?? []);
    expect(children[0]).toHaveClass("battle-inline-square");
    expect(children[1]).toHaveTextContent("御主礼装");
    expect(summary).toHaveAccessibleName("御主礼装 释放 技能 3 Order Change 甲 ↔ 丁");
    expect(summary?.querySelector(".battle-inline-skill-icon")).not.toBeNull();
    expect(screen.queryByText("Order Change")).not.toBeInTheDocument();
    expect(children[4]).toHaveTextContent("技能 3");
    expect(children[5]).toHaveClass("battle-inline-face");
    expect(children[6]).toHaveTextContent("↔");
    expect(children[7]).toHaveClass("battle-inline-face");
    const outcome = summary?.querySelector(".command-row-outcome") as HTMLElement;
    expect(outcome.querySelectorAll(".battle-inline-face")).toHaveLength(2);
    expect(within(outcome).queryByText("甲", { exact: true })).not.toBeInTheDocument();
    expect(within(outcome).queryByText("丁", { exact: true })).not.toBeInTheDocument();
  });


  it("renders command spell actions with a square actor icon", () => {
    const { container } = renderWithTheme(
      <BattleSceneBlock
        scene={makeScene({
          preparationActions: [
            {
              type: "commandSpell",
              id: "cs_1",
              spell: "restore",
              target: null,
            },
          ],
        })}
        partyServants={PARTY}
        onChange={vi.fn()}
      />
    );

    const summary = container.querySelector(".battle-action-summary");
    const children = Array.from(summary?.querySelectorAll(".command-row-source > *, .command-row-skill > *, .command-row-outcome > *") ?? []);
    expect(children[0]).toHaveClass("battle-inline-square");
    expect(children[0]).toHaveAccessibleName("令咒");
    expect(children[0].querySelector(".battle-support-badge")).toBeNull();
    expect(children[1]).toHaveTextContent("令咒");
    expect(children[2]).toHaveTextContent("释放");
    expect(children[3]).toHaveClass("battle-inline-skill-icon");
    expect(children[4]).toHaveTextContent("灵基修复");
  });
});
