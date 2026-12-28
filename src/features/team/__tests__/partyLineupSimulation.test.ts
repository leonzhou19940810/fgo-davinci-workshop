import { expect, it } from "vitest";
import { deriveMembersAfterAttackCards, deriveTurnPartyMembers } from "../partyLineupSimulation";
import { toPartyMembers } from "../partyMembers";
import { ALTRIA, ARASH, makeScene, MASH, MERLIN } from "./helpers/partyServantsFixtures";

it.each(["normal", "critical", "advanced", undefined] as const)(
  "replays the saved NP after order change only for normal attacks (mode %s)",
  (attackMode) => {
    const members = toPartyMembers([ALTRIA, MERLIN, MASH, ARASH, null, null]);
    const scene = makeScene({
      preparationActions: [{
        id: "swap", type: "equipment", skill: "skill_3", target: null,
        orderChange: { front: "servant_1", back: "servant_4" },
      }],
      attackPriority: [{ id: "np", card: "servant_1_np" }],
      attackMode,
    });
    scene.turns.push(makeScene({ id: "next" }).turns[0]);

    const next = deriveTurnPartyMembers(members, [scene], 0, 1);
    const normal = (attackMode ?? "normal") === "normal";
    expect(next[0].servant).toEqual(normal ? ALTRIA : ARASH);
    expect(next[3].servant).toEqual(normal ? null : ALTRIA);
  }
);

it("lets the member named by an NP card act, wherever the member stands now", () => {
  const members = [MERLIN, ARASH, MASH, ALTRIA].map((servant, index) => (
    { memberId: `slot-${index}`, servant, isSupport: false }
  ));
  const after = (memberId: string) =>
    deriveMembersAfterAttackCards(members, [{ card: "servant_1_np", memberId }]).map(m => m.servant);
  expect(after("slot-1").slice(0, 3)).toEqual([MERLIN, ALTRIA, MASH]);
  // Off the front row the written position decides, as in the runner.
  expect(after("slot-3")).toEqual(members.map(m => m.servant));
});
