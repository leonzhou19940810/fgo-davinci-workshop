import { describe, expect, it } from "vitest";
import fc from "fast-check";
import {
  emptyLegacyFields,
  FIXED_ATTACK_CARD_COUNT,
  normalizeAttackPriority,
  servantSlotIndex,
  skillSlotIndex,
} from "../battleSceneModel";
import type { AttackCard, BattleTurn } from "../../../types/command";

const attackCardArb: fc.Arbitrary<AttackCard> = fc.record({
  id: fc.string({ minLength: 1, maxLength: 16 }),
  card: fc.constantFrom("np", "buster", "arts", "quick", "all", null),
  servantId: fc.option(fc.integer({ min: 1, max: 500 }), { nil: undefined }),
  isSupport: fc.option(fc.boolean(), { nil: undefined }),
});

describe("battleSceneModel property-based invariants (fast-check)", () => {
  it("normalizeAttackPriority pads to at least FIXED_ATTACK_CARD_COUNT without mutating input and is idempotent", () => {
    fc.assert(
      fc.property(fc.array(attackCardArb, { minLength: 0, maxLength: 8 }), (cards) => {
        const snapshot = structuredClone(cards);
        const normalized = normalizeAttackPriority(cards);
        // Must never mutate the caller's input array.
        expect(cards).toEqual(snapshot);
        expect(normalized.length).toBe(Math.max(cards.length, FIXED_ATTACK_CARD_COUNT));
        // Input items are preserved verbatim at the prefix.
        expect(normalized.slice(0, cards.length)).toEqual(snapshot);
        // Padded slots have null cards.
        for (let i = cards.length; i < normalized.length; i++) {
          expect(normalized[i].card).toBeNull();
          expect(normalized[i].id.length).toBeGreaterThan(0);
        }
        // Idempotence: normalizing twice produces identical output.
        expect(normalizeAttackPriority(normalized)).toEqual(normalized);
      }),
      { numRuns: 100, seed: 20261209 },
    );
  });

  it("skillSlotIndex and servantSlotIndex map valid slots to 0-based indices and reject malformed inputs", () => {
    fc.assert(
      fc.property(fc.integer({ min: 1, max: 3 }), (slot) => {
        expect(skillSlotIndex(`skill_${slot}`)).toBe(slot - 1);
      }),
      { numRuns: 50, seed: 20261209 },
    );

    fc.assert(
      fc.property(fc.integer({ min: 1, max: 6 }), (slot) => {
        expect(servantSlotIndex(`servant_${slot}`)).toBe(slot - 1);
      }),
      { numRuns: 50, seed: 20261209 },
    );

    fc.assert(
      fc.property(
        fc.string().filter((s) => !/^servant_[1-6]$/.test(s)),
        (noise) => {
          expect(servantSlotIndex(noise)).toBeNull();
        },
      ),
      { numRuns: 100, seed: 20261209 },
    );

    fc.assert(
      fc.property(
        fc.string().filter((s) => !/^skill_[1-3]$/.test(s)),
        (noise) => {
          expect(skillSlotIndex(noise)).toBe(-1);
        },
      ),
      { numRuns: 100, seed: 20261209 },
    );
  });

  it("emptyLegacyFields clears legacy action arrays while preserving identity and preparation/attack config", () => {
    fc.assert(
      fc.property(
        fc.string({ minLength: 1, maxLength: 16 }),
        fc.array(attackCardArb, { minLength: 0, maxLength: 5 }),
        (id, attackPriority) => {
          const turn: BattleTurn = {
            id,
            preparationActions: [{ type: "enemyTarget", id: "et_1", target: "enemy_1" }],
            servantActions: [
              { type: "servant", id: "sa_1", servant: "servant_1", skill: "skill_1", target: null },
            ],
            equipmentActions: [
              { type: "equipment", id: "eq_1", skill: "skill_1", target: null },
            ],
            commandSpellActions: [
              { type: "commandSpell", id: "cs_1", spell: "np_release", target: "servant_1" },
            ],
            attackPriority,
          };
          const snapshot = structuredClone(turn);
          const cleaned = emptyLegacyFields(turn);
          expect(turn).toEqual(snapshot);
          expect(cleaned.id).toBe(id);
          expect(cleaned.preparationActions).toEqual(turn.preparationActions);
          expect(cleaned.attackPriority).toEqual(attackPriority);
          expect(cleaned.servantActions).toEqual([]);
          expect(cleaned.equipmentActions).toEqual([]);
          expect(cleaned.commandSpellActions).toEqual([]);
        },
      ),
      { numRuns: 100, seed: 20261209 },
    );
  });
});
