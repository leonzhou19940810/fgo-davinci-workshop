import { describe,expect,it } from "vitest";

import {
deriveLineupAfterAttackCards,
deriveLineupAfterPreparationActions,
deriveScenePartyLineups,
deriveScenePartyServants
} from "../partyServants";







import { ALTRIA } from "./helpers/partyServantsFixtures";

import { MERLIN } from "./helpers/partyServantsFixtures";

import { WAVER } from "./helpers/partyServantsFixtures";


import { MASH } from "./helpers/partyServantsFixtures";


import { CHEN_GONG } from "./helpers/partyServantsFixtures";

import { ARASH } from "./helpers/partyServantsFixtures";

import { makeScene } from "./helpers/partyServantsFixtures";

import { HABETROT } from "./helpers/partyServantsFixtures";

import { MATSUNAGA } from "./helpers/partyServantsFixtures";

import { CHLOE } from "./helpers/partyServantsFixtures";

import { MISS_CRANE } from "./helpers/partyServantsFixtures";

import { ULTIMATE_ELISABETH } from "./helpers/partyServantsFixtures";
describe("deriveScenePartyServants", () => {

  it("keeps end-of-turn skill exits out of same-turn preparation lineups", () => {
    const lineup = deriveLineupAfterPreparationActions(
      [HABETROT, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG],
      [
        {
          type: "servant",
          id: "sa_1",
          servant: "servant_1",
          skill: "skill_3",
          target: null,
        },
      ]
    );

    expect(lineup).toEqual([HABETROT, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG]);
  });


  it("replaces Arash with the first back-line servant after an NP scene", () => {
    const lineups = deriveScenePartyServants(
      [ARASH, MERLIN, WAVER, ALTRIA, MASH, null],
      [
        makeScene({ attackPriority: [{ id: "atk_0", card: "servant_1_np" }] }),
        makeScene({ id: "scene_2" }),
      ]
    );

    expect(lineups[0]).toEqual([ARASH, MERLIN, WAVER]);
    expect(lineups[1]).toEqual([ALTRIA, MERLIN, WAVER]);
  });


  it("brings in Matsunaga's substitute after a Noble Phantasm but keeps him after a normal card", () => {
    const lineup = [MATSUNAGA, MERLIN, WAVER, ALTRIA];
    const lineups = deriveScenePartyServants(lineup, [
      makeScene({ attackPriority: [{ id: "normal", card: "servant_1_buster" }] }),
      makeScene({ id: "scene_2", attackPriority: [{ id: "np", card: "servant_1_np" }] }),
      makeScene({ id: "scene_3" }),
    ]);

    expect(lineups).toEqual([
      [MATSUNAGA, MERLIN, WAVER],
      [MATSUNAGA, MERLIN, WAVER],
      [ALTRIA, MERLIN, WAVER],
    ]);
  });


  it("compacts the back line after a servant leaves and a substitute enters", () => {
    const lineups = deriveScenePartyLineups(
      [ARASH, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG],
      [
        makeScene({ attackPriority: [{ id: "atk_0", card: "servant_1_np" }] }),
        makeScene({ id: "scene_2" }),
      ]
    );

    expect(lineups[1]).toEqual([ALTRIA, MERLIN, WAVER, MASH, CHEN_GONG, null]);
  });


  it("sacrifices Chen Gong's first non-self front-line ally", () => {
    const lineups = deriveScenePartyServants(
      [CHEN_GONG, MERLIN, WAVER, ALTRIA, MASH, null],
      [
        makeScene({ attackPriority: [{ id: "atk_0", card: "servant_1_np" }] }),
        makeScene({ id: "scene_2" }),
      ]
    );

    expect(lineups[0]).toEqual([CHEN_GONG, MERLIN, WAVER]);
    expect(lineups[1]).toEqual([CHEN_GONG, ALTRIA, WAVER]);
  });


  it("moves Chloe to the reserve tail at turn end before a later order change", () => {
    const lineups = deriveScenePartyLineups(
      [CHLOE, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG],
      [
        makeScene({
          preparationActions: [
            {
              type: "servant",
              id: "sa_1",
              servant: "servant_1",
              skill: "skill_2",
              target: null,
            },
          ],
        }),
        makeScene({
          id: "scene_2",
          preparationActions: [
            {
              type: "equipment",
              id: "eq_1",
              skill: "skill_3",
              target: null,
              orderChange: {
                front: "servant_1",
                frontServantId: ALTRIA.id,
                back: "servant_4",
                backServantId: MASH.id,
              },
            },
          ],
        }),
        makeScene({ id: "scene_3" }),
      ]
    );

    expect(lineups[1]).toEqual([ALTRIA, MERLIN, WAVER, MASH, CHEN_GONG, CHLOE]);
    expect(lineups[2]).toEqual([MASH, MERLIN, WAVER, ALTRIA, CHEN_GONG, CHLOE]);
  });


  it.each([
    {
      name: "full reserves",
      initial: [MISS_CRANE, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG],
      expected: [ALTRIA, MERLIN, WAVER, MASH, CHEN_GONG, MISS_CRANE],
    },
    {
      name: "gaps in the reserve queue",
      initial: [MISS_CRANE, MERLIN, WAVER, null, ALTRIA, MASH],
      expected: [ALTRIA, MERLIN, WAVER, MASH, MISS_CRANE, null],
    },
    {
      name: "one reserve",
      initial: [MISS_CRANE, MERLIN, WAVER, null, null, MASH],
      expected: [MASH, MERLIN, WAVER, MISS_CRANE, null, null],
    },
    {
      name: "no reserves at the next turn boundary",
      initial: [MISS_CRANE, MERLIN, WAVER, null, null, null],
      expected: [MISS_CRANE, MERLIN, WAVER, null, null, null],
    },
    {
      name: "only one front-line ally",
      initial: [MISS_CRANE, null, null, ALTRIA, MASH, null],
      expected: [MISS_CRANE, null, null, ALTRIA, MASH, null],
    },
  ])("applies Miss Crane's NP retreat with $name", ({ initial, expected }) => {
    expect(deriveLineupAfterAttackCards(initial, [{ card: "servant_1_np" }])).toEqual(expected);
    expect(deriveLineupAfterAttackCards(initial, [{ card: "servant_1_a" }])).toEqual(initial);
  });


  it("keeps Miss Crane in the current scene and applies her NP retreat to the next scene", () => {
    const initial = [MISS_CRANE, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG];
    const lineups = deriveScenePartyLineups(initial, [
      makeScene({ attackPriority: [{ id: "crane-np", card: "servant_1_np" }] }),
      makeScene({ id: "scene_2" }),
    ]);
    expect(lineups).toEqual([initial, [ALTRIA, MERLIN, WAVER, MASH, CHEN_GONG, MISS_CRANE]]);
  });


  it("replaces Habetrot after using her third skill", () => {
    const lineups = deriveScenePartyLineups(
      [HABETROT, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG],
      [
        makeScene({
          preparationActions: [
            {
              type: "servant",
              id: "sa_1",
              servant: "servant_1",
              skill: "skill_3",
              target: null,
            },
          ],
        }),
        makeScene({ id: "scene_2" }),
      ]
    );

    expect(lineups[0]).toEqual([HABETROT, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG]);
    expect(lineups[1]).toEqual([ALTRIA, MERLIN, WAVER, MASH, CHEN_GONG, null]);
  });


  it("replaces Ultimate Elisabeth after using her third skill", () => {
    const lineups = deriveScenePartyLineups(
      [MERLIN, ULTIMATE_ELISABETH, WAVER, ALTRIA, MASH, CHEN_GONG],
      [
        makeScene({
          preparationActions: [
            {
              type: "servant",
              id: "sa_1",
              servant: "servant_2",
              skill: "skill_3",
              target: null,
            },
          ],
        }),
        makeScene({ id: "scene_2" }),
      ]
    );

    expect(lineups[0]).toEqual([
      MERLIN,
      ULTIMATE_ELISABETH,
      WAVER,
      ALTRIA,
      MASH,
      CHEN_GONG,
    ]);
    expect(lineups[1]).toEqual([MERLIN, ALTRIA, WAVER, MASH, CHEN_GONG, null]);
  });


  it("applies configured Order Change to later scene lineups", () => {
    const lineups = deriveScenePartyLineups(
      [ARASH, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG],
      [
        makeScene({
          preparationActions: [
            {
              type: "equipment",
              id: "eq_1",
              skill: "skill_3",
              target: null,
              orderChange: {
                front: "servant_2",
                back: "servant_5",
              },
            },
          ],
        }),
        makeScene({ id: "scene_2" }),
      ]
    );

    expect(lineups[0]).toEqual([ARASH, MERLIN, WAVER, ALTRIA, MASH, CHEN_GONG]);
    expect(lineups[1]).toEqual([ARASH, MASH, WAVER, ALTRIA, MERLIN, CHEN_GONG]);
  });
});
