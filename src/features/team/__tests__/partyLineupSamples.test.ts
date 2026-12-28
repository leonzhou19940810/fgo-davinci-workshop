import { expect, it } from "vitest";
import type { BattleScene } from "../../../types/command";
import type { Servant } from "../../../types/servant";
import lineupSamples from "../../../../src-tauri/src/runner/tests/lineup_samples.json";
import { deriveTurnPartyMembers } from "../partyLineupSimulation";

interface Sample {
  members: ({ memberId: string; servantId: number | null; isSupport: boolean } | null)[];
  scenes: BattleScene[];
  lineups: string[];
}

// Written by the backend, see lineup_samples_match_what_the_editor_shows.
const samples = lineupSamples as unknown as Sample[];

it("shows the same members before every turn as the battle runner uses", () => {
  const wrong = samples.flatMap(({ members, scenes, lineups }, number) => {
    const party = members.map((member, index) => ({
      // A seat keeps its id when its servant is taken out of the team.
      memberId: member?.memberId ?? `m${index}`,
      servant: member?.servantId != null ? { id: member.servantId } as Servant : null,
      isSupport: member?.isSupport ?? false,
    }));
    const shown = scenes.flatMap((scene, s) => scene.turns.map((_, t) =>
      deriveTurnPartyMembers(party, scenes, s, t).map(member =>
        member.servant || member.isSupport ? member.memberId : "").join(",")));
    return JSON.stringify(shown) === JSON.stringify(lineups) ? [] : [{ number, shown, lineups }];
  });
  expect(samples.length).toBeGreaterThan(50);
  expect(wrong).toEqual([]);
});
