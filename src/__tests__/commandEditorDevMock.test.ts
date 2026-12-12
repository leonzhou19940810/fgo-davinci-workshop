import { describe, expect, it } from "vitest";
import { commandEditorDevBridge } from "../commandEditorDevMock";
import type { CommandDocument } from "../features/battle/useCommandDocument";
import type { AdvancedBattleScene, BattleScene, PreparationAction } from "../types/command";

type Scene = BattleScene | AdvancedBattleScene;

function action(): PreparationAction {
  return {
    type: "servant", id: "skill-action", servant: "servant_3", servantMemberId: "support",
    servantId: 1, servantIsSupport: true, skill: "skill_2", skillFormId: 2550,
    skillSelection: { type: "SelectAddInfo", index: 1, optionCount: 2, label: "选项二" },
    target: "servant_1", targetMemberId: "owned", targetServantId: 1, targetIsSupport: false,
  };
}

const strategy = {
  customRules: [{ id: "card-rule", name: "优先助战宝具", slots: [
    { memberId: "support", servantId: 1, isSupport: true, kind: "np" as const, color: "arts" as const },
  ] }],
};

function fixture(advanced: boolean): Scene[] {
  if (advanced) return [{
    id: "grand", enemyTarget: "enemy_2", grandAutoOrderChange: false,
    mainOutput: { memberId: "owned", servant: "servant_1", servantId: 1, isSupport: false, outputType: "np" },
    commandConditions: [{ slot: 2, servant: "servant_3", memberId: "support", servantId: 1, isSupport: true, suit: "arts", minCritChance: 80 }],
    controlActions: [{ type: "enemyTarget", id: "control", target: "enemy_3" }],
    turns: [
      { id: "turn", actions: [action()], grandCardStrategy: strategy },
      { id: "other-turn", actions: [] },
    ],
    rules: [{ id: "legacy-rule", npConditionGroups: [{ id: "np-condition", slots: [{ servant: "servant_3", memberId: "support", servantId: 1, isSupport: true, ready: true }] }], commandConditionGroups: [], actions: [{ type: "attack", id: "np-action", card: "servant_3_np", memberId: "support", servantId: 1, isSupport: true }] }],
  }];
  return [{ id: "normal", turns: [{
    id: "turn", preparationActions: [action(), {
      type: "equipment", id: "swap", skill: "skill_3", target: null,
      orderChange: { front: "servant_1", frontMemberId: "owned", frontServantId: 1, frontIsSupport: false, back: "servant_4", backMemberId: "backline", backServantId: 2, backIsSupport: false },
    }], servantActions: [], equipmentActions: [], commandSpellActions: [], enemyTarget: "enemy_2",
    attackPriority: [{ id: "np-card", card: "servant_3_np", memberId: "support", servantId: 1, isSupport: true }],
    attackMode: "advanced", advancedCardStrategy: strategy,
    criticalStrategy: { memberPriority: [{ memberId: "owned", slotIndex: 0, servantId: 1, isSupport: false }], chainPriority: ["arts", "mighty", "buster", "quick"] },
  }] }];
}

function withoutIds(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(withoutIds);
  if (value && typeof value === "object") return Object.fromEntries(Object.entries(value)
    .filter(([key]) => key !== "id").map(([key, item]) => [key, withoutIds(item)]));
  return value;
}

function documentIds(value: unknown): string[] {
  if (Array.isArray(value)) return value.flatMap(documentIds);
  if (value && typeof value === "object") return Object.entries(value).flatMap(([key, item]) =>
    key === "id" && typeof item === "string" ? [item] : documentIds(item));
  return [];
}

describe("command editor mock round trips", () => {
  it.each([false, true])("copies the entire selected turn with fresh IDs and unchanged member references (advanced=%s)", async advanced => {
    let saved = fixture(advanced);
    const bridge = commandEditorDevBridge(async (command, args) => {
      if (command.startsWith("load_")) return structuredClone(saved);
      saved = structuredClone(args.scenes as Scene[]);
      return null;
    });
    const args = { projectId: "copy-test", advanced };
    const loaded = await bridge("load_command_editor", args) as CommandDocument<Scene>;
    const source = structuredClone(loaded.scenes[0].turns![0]);
    const originalCount = loaded.scenes[0].turns!.length;
    const result = await bridge("mutate_command_editor", { ...args, wave: 0, turn: 0, mutation: { type: "copyTurn" } }) as CommandDocument<Scene>;
    expect(result.wave).toBe(0);
    expect(result.turn).toBe(originalCount);
    expect(result.scenes[0].turns![0]).toEqual(source);
    const copied = result.scenes[0].turns![result.turn];
    expect(withoutIds(copied)).toEqual(withoutIds(source));
    const ids = documentIds(result.scenes[0]);
    expect(new Set(ids).size).toBe(ids.length);
    const reopened = await bridge("load_command_editor", args) as CommandDocument<Scene>;
    expect(reopened.scenes).toEqual(result.scenes);
    if (advanced) {
      const grand = reopened.scenes[0] as AdvancedBattleScene;
      expect(grand.rules).toEqual((fixture(true)[0] as AdvancedBattleScene).rules);
      expect(grand.commandConditions?.find(card => card.slot === 2)?.minCritChance).toBe(80);
      expect(grand.commandConditions?.map(card => card.slot)).toEqual([0, 1, 2, 3, 4]);
      expect(grand.turns?.[1].grandCardStrategy).toBeUndefined();
    }
  });

  it("keeps a legacy turn's inherited Grand strategy unset when copying", async () => {
    const bridge = commandEditorDevBridge(async command => command.startsWith("load_")
      ? [{ id: "grand", startupActions: [action()], rules: [] }]
      : null);
    const args = { projectId: "legacy", advanced: true };
    const loaded = await bridge("load_command_editor", args) as CommandDocument<AdvancedBattleScene>;
    expect(loaded.scenes[0].turns?.[0].actions).toEqual([action()]);
    const result = await bridge("mutate_command_editor", { ...args, wave: 0, turn: 0, mutation: { type: "copyTurn" } }) as CommandDocument<AdvancedBattleScene>;
    expect(result.scenes[0].turns?.[1].grandCardStrategy).toBeUndefined();
    expect(result.scenes[0].startupActions).toEqual([]);
  });

  it("copies normalized legacy actions and retries a failed save without inserting an extra turn", async () => {
    const original = fixture(false) as BattleScene[];
    original[0].turns[0].preparationActions = [];
    original[0].turns[0].servantActions = [action() as Extract<PreparationAction, { type: "servant" }>];
    let failSave = true;
    const bridge = commandEditorDevBridge(async command => {
      if (command.startsWith("load_")) return structuredClone(original);
      if (failSave) throw new Error("保存失败");
      return null;
    });
    const args = { projectId: "retry", advanced: false };
    const loaded = await bridge("load_command_editor", args) as CommandDocument<BattleScene>;
    expect(loaded.scenes[0].turns[0].preparationActions).toEqual([action()]);
    const copyArgs = { ...args, wave: 0, turn: 0, mutation: { type: "copyTurn" } };
    await expect(bridge("mutate_command_editor", copyArgs)).rejects.toThrow("保存失败");
    failSave = false;
    const copied = await bridge("mutate_command_editor", copyArgs) as CommandDocument<BattleScene>;
    expect(copied.scenes[0].turns).toHaveLength(2);
    expect(copied.turn).toBe(1);
    expect(withoutIds(copied.scenes[0].turns[1])).toEqual(withoutIds(loaded.scenes[0].turns[0]));
  });
});
