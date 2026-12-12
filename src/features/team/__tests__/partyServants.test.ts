import { describe,expect,it } from "vitest";

import {
deriveMembersAfterAttackCards,
deriveMembersAfterPreparationActions,
derivePartyLineup,
derivePartyMembers,
derivePartyServants,
deriveScenePartyMembers
} from "../partyServants";






import { makeSlots } from "./helpers/partyServantsFixtures";

import { ALTRIA } from "./helpers/partyServantsFixtures";

import { MERLIN } from "./helpers/partyServantsFixtures";

import { WAVER } from "./helpers/partyServantsFixtures";

import { makeProject } from "./helpers/partyServantsFixtures";

import { MASH } from "./helpers/partyServantsFixtures";

import { SERVANTS } from "./helpers/partyServantsFixtures";

import { CHEN_GONG } from "./helpers/partyServantsFixtures";

import { ARASH } from "./helpers/partyServantsFixtures";

import { makeScene } from "./helpers/partyServantsFixtures";




import { MISS_CRANE } from "./helpers/partyServantsFixtures";

describe("derivePartyServants", () => {

  it("uses the pinned support servant when support sits at position 3", () => {
    // Default layout: [servant, servant, support, servant, servant, servant]
    const slots = makeSlots([
      { type: "servant", servant: ALTRIA },
      { type: "servant", servant: MERLIN },
      { type: "support", servant: null },
      { type: "servant", servant: WAVER },
      { type: "servant", servant: null },
      { type: "servant", servant: null },
    ]);
    const project = makeProject(MASH.id);

    const party = derivePartyServants(slots, project, SERVANTS);

    // Position 3 should resolve to the pinned support (Mash), NOT to the
    // 4th slot's servant (Waver) — that was the regression.
    expect(party).toEqual([ALTRIA, MERLIN, MASH]);
  });


  it("returns null at the support position when no support is pinned", () => {
    const slots = makeSlots([
      { type: "servant", servant: ALTRIA },
      { type: "servant", servant: MERLIN },
      { type: "support", servant: null },
      { type: "servant", servant: WAVER },
    ]);
    const project = makeProject(null);

    expect(derivePartyServants(slots, project, SERVANTS)).toEqual([
      ALTRIA,
      MERLIN,
      null,
    ]);
  });


  it("honours support placed at position 1", () => {
    const slots = makeSlots([
      { type: "support", servant: null },
      { type: "servant", servant: ALTRIA },
      { type: "servant", servant: MERLIN },
      { type: "servant", servant: WAVER },
    ]);
    const project = makeProject(MASH.id);

    expect(derivePartyServants(slots, project, SERVANTS)).toEqual([
      MASH,
      ALTRIA,
      MERLIN,
    ]);
  });


  it("ignores the support servant when support sits beyond position 3", () => {
    // Support dragged to position 5 — front-line is just the first 3
    // party slots and the pinned support never enters the team.
    const slots = makeSlots([
      { type: "servant", servant: ALTRIA },
      { type: "servant", servant: MERLIN },
      { type: "servant", servant: WAVER },
      { type: "servant", servant: null },
      { type: "support", servant: null },
      { type: "servant", servant: null },
    ]);
    const project = makeProject(MASH.id);

    expect(derivePartyServants(slots, project, SERVANTS)).toEqual([
      ALTRIA,
      MERLIN,
      WAVER,
    ]);
  });


  it("returns nulls when no project is active", () => {
    const slots = makeSlots([
      { type: "servant", servant: null },
      { type: "servant", servant: null },
      { type: "support", servant: null },
    ]);

    expect(derivePartyServants(slots, null, SERVANTS)).toEqual([
      null,
      null,
      null,
    ]);
  });
});

describe("derivePartyMembers", () => {

  it("marks only the support slot when owned and support servants match", () => {
    const slots = makeSlots([
      { type: "servant", servant: ALTRIA },
      { type: "support", servant: null },
      { type: "servant", servant: MERLIN },
    ]);
    const members = derivePartyMembers(slots, makeProject(ALTRIA.id), SERVANTS);

    expect(members.map((member) => member.servant)).toEqual([ALTRIA, ALTRIA, MERLIN]);
    expect(members.map((member) => member.isSupport)).toEqual([false, true, false]);
  });


  it("moves the support slot marker with Order Change", () => {
    const members = [
      { servant: MERLIN, isSupport: false },
      { servant: WAVER, isSupport: false },
      { servant: MASH, isSupport: false },
      { servant: ALTRIA, isSupport: true },
      { servant: CHEN_GONG, isSupport: false },
      { servant: null, isSupport: false },
    ];

    const next = deriveMembersAfterPreparationActions(members, [
      {
        type: "equipment",
        id: "eq_1",
        skill: "skill_3",
        target: null,
        orderChange: {
          front: "servant_2",
          back: "servant_4",
        },
      },
    ]);

    expect(next.map((member) => member.servant)).toEqual([
      MERLIN,
      ALTRIA,
      MASH,
      WAVER,
      CHEN_GONG,
      null,
    ]);
    expect(next.map((member) => member.isSupport)).toEqual([
      false,
      true,
      false,
      false,
      false,
      false,
    ]);
  });


  it("keeps the support marker on the substitute after a front-line exit", () => {
    const members = [
      { servant: ARASH, isSupport: false },
      { servant: MERLIN, isSupport: false },
      { servant: WAVER, isSupport: false },
      { servant: ALTRIA, isSupport: true },
      { servant: MASH, isSupport: false },
      { servant: CHEN_GONG, isSupport: false },
    ];

    const next = deriveMembersAfterAttackCards(members, [
      { card: "servant_1_np" },
    ]);

    expect(next.map((member) => member.servant)).toEqual([
      ALTRIA,
      MERLIN,
      WAVER,
      MASH,
      CHEN_GONG,
      null,
    ]);
    expect(next.map((member) => member.isSupport)).toEqual([
      true,
      false,
      false,
      false,
      false,
      false,
    ]);
  });


  it("carries the support marker across battle scene transitions", () => {
    const lineups = deriveScenePartyMembers(
      [
        { servant: ARASH, isSupport: false },
        { servant: MERLIN, isSupport: false },
        { servant: WAVER, isSupport: false },
        { servant: ALTRIA, isSupport: true },
        { servant: MASH, isSupport: false },
        { servant: CHEN_GONG, isSupport: false },
      ],
      [
        makeScene({ attackPriority: [{ id: "atk_0", card: "servant_1_np" }] }),
        makeScene({ id: "scene_2" }),
      ]
    );

    expect(lineups[1].map((member) => member.servant)).toEqual([
      ALTRIA,
      MERLIN,
      WAVER,
      MASH,
      CHEN_GONG,
      null,
    ]);
    expect(lineups[1].map((member) => member.isSupport)).toEqual([
      true,
      false,
      false,
      false,
      false,
      false,
    ]);
  });
});

describe("deriveScenePartyServants", () => {


  it("preserves owned and support identities when Miss Crane retreats from slot two", () => {
    const members = [
      { memberId: "merlin", servant: MERLIN, isSupport: false },
      { memberId: "crane-support", servant: MISS_CRANE, isSupport: true },
      { memberId: "waver", servant: WAVER, isSupport: false },
      { memberId: "crane-owned", servant: MISS_CRANE, isSupport: false },
      { memberId: "mash", servant: MASH, isSupport: false },
      { memberId: "altria", servant: ALTRIA, isSupport: false },
    ];
    const result = deriveMembersAfterAttackCards(members, [{ card: "servant_2_np" }]);
    expect(result).toEqual([members[0], members[3], members[2], members[4], members[5], members[1]]);
    expect(members[1].memberId).toBe("crane-support");
  });


  it("derives the full lineup with a pinned support before scene simulation", () => {
    const slots = makeSlots([
      { type: "servant", servant: ARASH },
      { type: "servant", servant: MERLIN },
      { type: "support", servant: null },
      { type: "servant", servant: ALTRIA },
    ]);

    expect(derivePartyLineup(slots, makeProject(MASH.id), SERVANTS)).toEqual([
      ARASH,
      MERLIN,
      MASH,
      ALTRIA,
    ]);
  });
});
