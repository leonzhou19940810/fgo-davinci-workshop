import { describe,expect,it } from "vitest";

import {
relocateAdvancedBattleSceneMembers,
relocateBattleSceneMembers,
relocatePreparationActionMembers
} from "../partyServants";



import type { BattleScene } from "../../../types/command";





import { MERLIN } from "./helpers/partyServantsFixtures";



import { MASH } from "./helpers/partyServantsFixtures";



import { ARASH } from "./helpers/partyServantsFixtures";

import { makeScene } from "./helpers/partyServantsFixtures";



import { CHLOE } from "./helpers/partyServantsFixtures";


import { ULTIMATE_ELISABETH } from "./helpers/partyServantsFixtures";
describe("deriveScenePartyServants", () => {


  it("relocates legacy startup actions to the same member after team reorder", () => {
    const previousMembers = [
      { memberId: "slot-a", servant: ARASH, isSupport: false },
      { memberId: "slot-b", servant: MERLIN, isSupport: false },
    ];
    const nextMembers = [
      { memberId: "slot-b", servant: MERLIN, isSupport: false },
      { memberId: "slot-a", servant: ARASH, isSupport: false },
    ];
    const scene = {
      id: "advanced_scene_1",
      startupActions: [
        {
          type: "servant" as const,
          id: "sa_1",
          servant: "servant_1",
          skill: "skill_1",
          target: null,
        },
      ],
      rules: [],
    };

    const relocated = relocateAdvancedBattleSceneMembers(scene, previousMembers, nextMembers);

    expect(relocated.startupActions?.[0]).toMatchObject({
      servant: "servant_2",
      servantMemberId: "slot-a",
      servantId: ARASH.id,
      servantIsSupport: false,
    });
  });


  it("refreshes action servant ids when a configured slot replaces its servant", () => {
    const previousMembers = [
      { memberId: "slot-1", servant: ARASH, isSupport: false },
      { memberId: "slot-2", servant: MERLIN, isSupport: false },
      { memberId: "slot-3", servant: ULTIMATE_ELISABETH, isSupport: false },
    ];
    const nextMembers = [
      { memberId: "slot-1", servant: ARASH, isSupport: false },
      { memberId: "slot-2", servant: MERLIN, isSupport: false },
      { memberId: "slot-3", servant: CHLOE, isSupport: false },
    ];
    const action = {
      type: "servant" as const,
      id: "sa_replace",
      servant: "servant_2",
      servantMemberId: "slot-2",
      servantId: MERLIN.id,
      servantIsSupport: false,
      skill: "skill_1",
      target: "servant_3",
      targetMemberId: "slot-3",
      targetServantId: ULTIMATE_ELISABETH.id,
      targetIsSupport: false,
    };

    const relocated = relocatePreparationActionMembers(action, previousMembers, nextMembers);

    expect(relocated).toMatchObject({
      servant: "servant_2",
      servantId: MERLIN.id,
      target: "servant_3",
      targetMemberId: "slot-3",
      targetServantId: CHLOE.id,
    });
  });


  it("relocates normal battle attack cards to the same member after team reorder", () => {
    const previousMembers = [
      { memberId: "slot-a", servant: ARASH, isSupport: false },
      { memberId: "slot-b", servant: MERLIN, isSupport: false },
      { memberId: "slot-c", servant: MASH, isSupport: true },
    ];
    const nextMembers = [
      { memberId: "slot-b", servant: MERLIN, isSupport: false },
      { memberId: "slot-c", servant: MASH, isSupport: true },
      { memberId: "slot-a", servant: ARASH, isSupport: false },
    ];
    const scene: BattleScene = makeScene({
      attackPriority: [
        { id: "atk_1", card: "servant_1_np" },
        { id: "atk_2", card: "servant_3_buster" },
      ],
    });

    const relocated = relocateBattleSceneMembers(scene, previousMembers, nextMembers);

    expect(relocated.turns[0].attackPriority).toMatchObject([
      {
        card: "servant_3_np",
        memberId: "slot-a",
        servantId: ARASH.id,
        isSupport: false,
      },
      {
        card: "servant_2_buster",
        memberId: "slot-c",
        servantId: MASH.id,
        isSupport: true,
      },
    ]);
  });


  it.each([
    { priority: [], expected: [] },
    { priority: [0], expected: [2, 0, 1] },
    { priority: [2], expected: [4, 0, 1, 2] },
  ])("relocates critical priority $priority without adding reserves", ({ priority, expected }) => {
    const previous = [ARASH, MERLIN, MASH, CHLOE, ULTIMATE_ELISABETH, MERLIN].map(
      (servant, index) => ({ memberId: `slot-${index}`, servant, isSupport: index === 5 })
    );
    const next = [1, 4, 0, 3, 2, 5].map((index) => previous[index]);
    const scene = makeScene({
      criticalStrategy: {
        memberPriority: priority.map((slotIndex) => ({
          memberId: previous[slotIndex].memberId,
          slotIndex,
          servantId: previous[slotIndex].servant.id,
          isSupport: previous[slotIndex].isSupport,
        })),
        chainPriority: ["mighty", "buster", "arts", "quick"],
      },
    });

    const relocated = relocateBattleSceneMembers(scene, previous, next);

    expect(relocated.turns[0].criticalStrategy?.memberPriority).toEqual(
      expected.map((slotIndex) => ({
        memberId: next[slotIndex].memberId,
        slotIndex,
        servantId: next[slotIndex].servant.id,
        isSupport: next[slotIndex].isSupport,
      }))
    );
  });

  it("relocates per-turn critical priorities and advanced rules by member identity", () => {
    const previousMembers = [
      { memberId: "slot-a", servant: ARASH, isSupport: false },
      { memberId: "slot-b", servant: MERLIN, isSupport: false },
      { memberId: "slot-c", servant: MASH, isSupport: true },
    ];
    const nextMembers = [
      { memberId: "slot-b", servant: MERLIN, isSupport: false },
      { memberId: "slot-c", servant: MASH, isSupport: true },
      { memberId: "slot-a", servant: ARASH, isSupport: false },
    ];
    const scene = makeScene({
      attackMode: "critical",
      criticalStrategy: {
        memberPriority: [
          { memberId: "slot-a", slotIndex: 0, servantId: ARASH.id, isSupport: false },
          { memberId: "slot-c", slotIndex: 2, servantId: MASH.id, isSupport: true },
        ],
        chainPriority: ["mighty", "buster", "arts", "quick"],
      },
      advancedCardStrategy: {
        avoidAdjacentSameServant: true,
        customRules: [{
          id: "rule-1",
          name: "成员规则",
          slots: [
            { memberId: "slot-a", slotIndex: 0, servantId: ARASH.id, isSupport: false, kind: "command", color: "buster" },
            { memberId: "slot-c", slotIndex: 2, servantId: MASH.id, isSupport: true, kind: "command", color: "arts" },
            { memberId: null, slotIndex: null, servantId: null, isSupport: false, kind: "any", color: "any" },
          ],
        }],
      },
    });

    const relocated = relocateBattleSceneMembers(scene, previousMembers, nextMembers);

    expect(relocated.turns[0].criticalStrategy?.memberPriority).toMatchObject([
      { memberId: "slot-a", slotIndex: 2, servantId: ARASH.id, isSupport: false },
      { memberId: "slot-c", slotIndex: 1, servantId: MASH.id, isSupport: true },
      { memberId: "slot-b", slotIndex: 0, servantId: MERLIN.id, isSupport: false },
    ]);
    expect(JSON.parse(JSON.stringify(relocated)).turns[0].advancedCardStrategy.avoidAdjacentSameServant).toBe(true);
    expect(relocated.turns[0].advancedCardStrategy?.customRules[0].slots).toMatchObject([
      { memberId: "slot-a", slotIndex: 2, servantId: ARASH.id, isSupport: false },
      { memberId: "slot-c", slotIndex: 1, servantId: MASH.id, isSupport: true },
      { memberId: null, slotIndex: null, servantId: null },
    ]);
  });


  it("relocates advanced output, conditions, and rule attacks to the same member after team reorder", () => {
    const previousMembers = [
      { memberId: "slot-a", servant: ARASH, isSupport: false },
      { memberId: "slot-b", servant: MERLIN, isSupport: false },
      { memberId: "slot-c", servant: MASH, isSupport: true },
    ];
    const nextMembers = [
      { memberId: "slot-b", servant: MERLIN, isSupport: false },
      { memberId: "slot-c", servant: MASH, isSupport: true },
      { memberId: "slot-a", servant: ARASH, isSupport: false },
    ];

    const relocated = relocateAdvancedBattleSceneMembers(
      {
        id: "advanced_scene_1",
        mainOutput: {
          servant: "servant_1",
          outputType: "np",
          npCard: "auto",
        },
        commandConditions: [
          {
            slot: 0,
            servant: "servant_3",
            suit: "buster",
            minCritChance: null,
          },
        ],
        startupActions: [],
        rules: [
          {
            id: "rule_1",
            npConditionGroups: [
              {
                id: "np_1",
                slots: [{ servant: "servant_1", ready: true }],
              },
            ],
            commandConditionGroups: [
              {
                id: "cmd_1",
                cards: [
                  {
                    slot: 0,
                    servant: "servant_3",
                    suit: "arts",
                    minCritChance: null,
                  },
                ],
              },
            ],
            actions: [{ type: "attack", id: "atk_1", card: "servant_3_np" }],
          },
        ],
      },
      previousMembers,
      nextMembers
    );

    expect(relocated.mainOutput).toMatchObject({
      servant: "servant_3",
      memberId: "slot-a",
      servantId: ARASH.id,
      isSupport: false,
    });
    expect(relocated.commandConditions?.[0]).toMatchObject({
      servant: "servant_2",
      memberId: "slot-c",
      servantId: MASH.id,
      isSupport: true,
    });
    expect(relocated.rules[0].npConditionGroups[0].slots[0]).toMatchObject({
      servant: "servant_3",
      memberId: "slot-a",
      servantId: ARASH.id,
      isSupport: false,
    });
    expect(relocated.rules[0].commandConditionGroups[0].cards[0]).toMatchObject({
      servant: "servant_2",
      memberId: "slot-c",
      servantId: MASH.id,
      isSupport: true,
    });
    expect(relocated.rules[0].actions[0]).toMatchObject({
      card: "servant_2_np",
      memberId: "slot-c",
      servantId: MASH.id,
      isSupport: true,
    });
  });
});
