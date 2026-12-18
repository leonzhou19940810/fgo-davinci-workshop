import { describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { Theme } from "@radix-ui/themes";
import { commandEditorDevBridge } from "../../../commandEditorDevMock";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { CommandEditor } from "../CommandEditor";
import type { BattleScene, BattleTurn } from "../../../types/command";
import type { Servant } from "../../../types/servant";

const servants: Servant[] = [1, 2, 3].map(id => ({ id, variantKey: String(id), name_cn: `从者${id}`, name_jp: `从者${id}`, name_en: `Servant${id}`, class: "saber", rarity: 5 }));
const turn = (id: string): BattleTurn => ({
  id, preparationActions: [{ id: `${id}-skill`, type: "servant", servant: "servant_2", skill: "skill_1", target: "servant_1", skillSelection: { type: "SelectAddInfo", index: 1, label: "选项二" } }],
  servantActions: [], equipmentActions: [], commandSpellActions: [], enemyTarget: "enemy_2", attackMode: "normal",
  attackPriority: [{ id: `${id}-np`, card: "servant_1_np" }],
  advancedCardStrategy: { customRules: [{ id: `${id}-rule`, name: "保留的策略", slots: [{ kind: "np", memberId: "support", servantId: 3, isSupport: true, color: "arts" }] }] },
  criticalStrategy: { memberPriority: [], chainPriority: ["arts", "mighty", "buster", "quick"] },
});

function setup(initial?: BattleScene[]) {
  let saved: BattleScene[] = initial ?? [{ id: "wave-1", turns: [turn("first")] }, { id: "wave-2", turns: [turn("second"), turn("third")] }];
  const bridge = commandEditorDevBridge(async (command, args) => {
    if (command === "load_battle_scenes") return structuredClone(saved);
    if (command === "save_battle_scenes") { saved = structuredClone(args.scenes as BattleScene[]); return null; }
    return [];
  });
  vi.mocked(invoke).mockImplementation(((command: string, args: Record<string, unknown>) => bridge(command, args ?? {})) as typeof invoke);
  return {
    read: () => saved,
    render: (appearance: "light" | "dark" = "light") => renderWithTheme(
      <CommandEditor projectId="quick-test" partyLineup={servants} />,
      appearance === "dark" ? { wrapper: ({ children }) => <Theme appearance="dark">{children}</Theme> } : undefined,
    ),
  };
}

describe("quick command editor", () => {
  it("opens all wave/turn summaries and changes display modes without rewriting saved commands", async () => {
    const state = setup(); state.render(); const user = userEvent.setup();
    const first = await screen.findByRole("button", { name: "第 1 面 · 1T" });
    expect(first).toHaveAttribute("aria-pressed", "true");
    expect(within(first).getByText(/从者2 技能 1.*选项二.*从者1/)).toBeInTheDocument();
    expect(within(first).getByText("从者1 · 宝具")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "第 2 面 · 2T" }));
    expect(screen.getByRole("button", { name: "第 2 面 · 2T" })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "详细编辑" }));
    expect(screen.getByRole("complementary", { name: "指令导航" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "快捷编排" }));
    expect(screen.getByRole("button", { name: "第 2 面 · 2T" })).toHaveAttribute("aria-pressed", "true");
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "mutate_command_editor")).toHaveLength(0);
  });

  it("copies the selected turn in its own wave, keeps targets/NP/special settings, and reopens persisted data", async () => {
    const state = setup(); const view = state.render(); const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "第 2 面 · 2T" }));
    await user.click(screen.getByRole("button", { name: "复制当前回合" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "第 2 面 · 3T" })).toHaveAttribute("aria-pressed", "true"));
    const original = state.read()[1].turns[1]; const copied = state.read()[1].turns[2];
    expect(state.read()[0].turns).toHaveLength(1);
    expect(copied.preparationActions[0]).toEqual({ ...original.preparationActions[0], id: expect.any(String) });
    expect(copied.preparationActions[0].id).not.toBe(original.preparationActions[0].id);
    expect(copied.attackPriority[0].card).toBe("servant_1_np");
    expect(copied.enemyTarget).toBe("enemy_2");
    expect(copied.advancedCardStrategy?.customRules[0]).toEqual({ ...original.advancedCardStrategy!.customRules[0], id: expect.any(String) });
    expect(copied.criticalStrategy).toEqual(original.criticalStrategy);
    const stored = structuredClone(state.read());
    view.unmount(); state.render();
    expect(await screen.findByRole("button", { name: "第 2 面 · 3T" })).toBeInTheDocument();
    expect(state.read()).toEqual(stored);
  });

  it("persists direct NP selection/cancellation only in the selected normal turn and reopens it unchanged", async () => {
    const state = setup(); const view = state.render(); const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "第 2 面 · 2T" }));
    const untouched = structuredClone(state.read()[0]);
    const firstTurn = structuredClone(state.read()[1].turns[0]);
    await user.click(screen.getByRole("button", { name: "添加从者2宝具" }));
    await waitFor(() => expect(state.read()[1].turns[1].attackPriority[1].card).toBe("servant_2_np"));
    await user.click(screen.getByRole("button", { name: "取消从者1宝具" }));
    await waitFor(() => expect(state.read()[1].turns[1].attackPriority[0].card).toBeNull());
    const stored = structuredClone(state.read());
    // Loading fills the two missing empty slots in this legacy fixture; configured cards stay exact.
    expect(stored[0].turns[0]).toEqual({ ...untouched.turns[0], attackPriority: expect.arrayContaining(untouched.turns[0].attackPriority) });
    expect(stored[0].turns[0].attackPriority.filter(card => card.card)).toEqual(untouched.turns[0].attackPriority);
    expect(stored[1].turns[0]).toEqual({ ...firstTurn, attackPriority: expect.arrayContaining(firstTurn.attackPriority) });
    expect(stored[1].turns[0].attackPriority.filter(card => card.card)).toEqual(firstTurn.attackPriority);
    expect(stored[1].turns[1].enemyTarget).toBe("enemy_2");
    expect(stored[1].turns[1].preparationActions[0]).toMatchObject({ skillSelection: { type: "SelectAddInfo", index: 1, label: "选项二" } });
    expect(stored[1].turns[1].advancedCardStrategy).toEqual(turn("third").advancedCardStrategy);
    view.unmount(); state.render();
    await user.click(await screen.findByRole("button", { name: "第 2 面 · 2T" }));
    expect(screen.getByRole("button", { name: "取消从者2宝具" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "添加从者1宝具" })).toHaveAttribute("aria-pressed", "false");
    expect(state.read()).toEqual(stored);
  });

  it.each(["light", "dark"] as const)("distinguishes extra turns from adding the next wave in the quick timeline (%s)", async appearance => {
    const state = setup([{ id: "wave-1", turns: [turn("first")] }]);
    state.render(appearance);
    const user = userEvent.setup();
    const timeline = within(await screen.findByRole("complementary", { name: "战斗时间线" }));
    expect(timeline.queryByRole("note")).toBeNull();
    await user.click(timeline.getByRole("button", { name: "本面加一回合" }));
    expect(await timeline.findByRole("note")).toHaveTextContent(
      "当前 2 个回合都在「第 1 面」内（用于同一面打多回合）；若清完第 1 面进入第 2/3 面，请点「添加下一面」配置后续面。",
    );
    await user.click(timeline.getByRole("button", { name: "添加下一面" }));
    expect(await timeline.findByRole("button", { name: "第 2 面 · 1T" })).toHaveAttribute("aria-pressed", "true");
    expect(timeline.queryByRole("note")).toBeNull();
    expect(state.read().map(scene => scene.turns.length)).toEqual([2, 1]);
  });

  it("allows more than five turns and direct navigation across multiple waves", async () => {
    const state = setup(); state.render(); const user = userEvent.setup();
    await screen.findByRole("button", { name: "第 1 面 · 1T" });
    for (let count = 2; count <= 7; count++) {
      await user.click(screen.getByRole("button", { name: "本面加一回合" }));
      await waitFor(() => expect(screen.getByRole("button", { name: `第 1 面 · ${count}T` })).toHaveAttribute("aria-pressed", "true"));
    }
    await user.click(screen.getByRole("button", { name: "第 2 面 · 1T" }));
    await user.click(screen.getByRole("button", { name: "第 1 面 · 7T" }));
    expect(state.read()[0].turns).toHaveLength(7);
    expect(state.read()[1].turns).toHaveLength(2);
  });

  it("locks navigation and copying only while saving and leaves the document available after errors", async () => {
    const state = setup(); const base = vi.mocked(invoke).getMockImplementation()!;
    let reject: ((reason: Error) => void) | undefined;
    vi.mocked(invoke).mockImplementation(((command, args) => command === "mutate_command_editor"
      ? new Promise((_resolve, fail) => { reject = fail; }) : base(command, args)) as typeof invoke);
    state.render(); const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "复制当前回合" }));
    expect(screen.getByRole("button", { name: "第 2 面 · 1T" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "复制当前回合" })).toBeDisabled();
    reject?.(new Error("模拟保存失败"));
    expect(await screen.findByRole("alert")).toHaveTextContent("模拟保存失败");
    expect(screen.getByRole("button", { name: "第 2 面 · 1T" })).toBeEnabled();
    expect(state.read()[0].turns).toHaveLength(1);
  });
});
