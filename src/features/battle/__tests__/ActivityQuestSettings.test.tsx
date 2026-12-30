import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { renderWithTheme } from "../../../test/renderWithTheme";
import type { Project } from "../../../types/project";
import { ActivityQuestSettings } from "../ActivityQuestSettings";

const QUESTS = [
  { questId: 9001, title: "冠位研鑽戦 術 Ⅳ", war: "冠位戴冠戦：Caster", kind: "grand", ap: 40, stormPods: 1 },
  { questId: 9002, title: "冠位研鑽戦 術 Ⅴ", war: "冠位戴冠戦：Caster", kind: "grand", ap: 40, stormPods: 1 },
];
const PROJECT: Project = { id: "a", name: "甲", slots: [] };
function mount(project: Project = PROJECT, save = vi.fn(async (next: Project) => next)) {
  const state = vi.fn();
  function Harness() {
    const [current, setCurrent] = useState(project);
    return <><ActivityQuestSettings key={current.id} project={current} disabled={false} onStateChange={state}
      onUpdate={async (_id, _keys, edit) => { setCurrent(await save({ ...current, ...edit(current) })); }} />
      <button onClick={() => setCurrent({ id: "b", name: "乙", slots: [] })}>切换队伍</button></>;
  }
  renderWithTheme(<Harness />);
  return { state, save };
}
async function pick(title = QUESTS[1].title) {
  const user = userEvent.setup();
  await user.click(await screen.findByRole("combobox", { name: "关卡难度" }));
  await user.click(await screen.findByRole("option", { name: title }));
}
describe("ActivityQuestSettings", () => {
  it("refreshes the catalog and saves only the selected full-width raid tier with no pods", async () => {
    const raid = { questId: 4000848, title: "Ｍ·光谱 追忆战α", war: "终章", kind: "raid",
      spot: "Lostbelt-NO_No.", ap: 40, stormPods: 0, recommendLv: "120★★★" };
    const otherRaid = { ...raid, questId: 94071195, title: "历史讨伐战", war: "通古斯卡" };
    vi.mocked(invoke).mockResolvedValueOnce([...QUESTS, otherRaid]).mockResolvedValue([...QUESTS, raid]);
    const { save } = mount();
    expect(await screen.findByText(/未看到终章/)).toBeVisible();
    await userEvent.click(await screen.findByRole("button", { name: "刷新关卡目录" }));
    expect(invoke).toHaveBeenCalledWith("get_cn_activity_quests", { refresh: true });
    await userEvent.type(await screen.findByRole("textbox", { name: "搜索活动关卡" }), "M·光谱");
    await userEvent.click(await screen.findByRole("combobox", { name: "关卡难度" }));
    expect(screen.getByText("终章 · Lostbelt-NO_No.")).toBeVisible();
    await userEvent.click(screen.getByRole("option", { name: "Ｍ·光谱 追忆战α · 推荐 Lv.120★★★ · 40 AP" }));
    expect(save).toHaveBeenCalledWith({ ...PROJECT, activityQuest: { questId: raid.questId, ap: 40, stormPods: 0 } });
    expect(screen.queryByText(/未看到终章/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "刷新关卡目录" })).toBeEnabled();
    expect(screen.getByRole("status")).toHaveTextContent("每场 40 AP · 请先打开目标空想树");
  });

  it("saves an exact catalog target, shows costs, clears and isolates projects", async () => {
    vi.mocked(invoke).mockResolvedValue(QUESTS);
    const { save } = mount();
    await pick();
    await waitFor(() => expect(save).toHaveBeenCalledWith({ ...PROJECT, activityQuest: { questId: 9002, ap: 40, stormPods: 1 } }));
    expect(screen.getByRole("status")).toHaveTextContent("每场最多 40 AP · 1 个风暴罐");
    await userEvent.click(screen.getByRole("button", { name: "清除选关" }));
    await waitFor(() => expect(save).toHaveBeenLastCalledWith({ ...PROJECT, activityQuest: null }));
    await pick();
    await userEvent.click(screen.getByRole("button", { name: "切换队伍" }));
    expect(screen.getByRole("status")).toHaveTextContent("从助战或战斗画面接手");
  });
  it("keeps failed selection blocked instead of silently starting the older saved target", async () => {
    vi.mocked(invoke).mockResolvedValue(QUESTS);
    const old = { ...PROJECT, activityQuest: { questId: 9001, ap: 40, stormPods: 1 } };
    const { state, save } = mount(old, vi.fn(async () => { throw new Error("保存失败"); }));
    await pick();
    expect(await screen.findByRole("alert")).toHaveTextContent("保存失败");
    expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ projectId: "a", blocked: true, busy: false }));
    expect(save).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "重试保存" })).toBeEnabled();
  });
  it("reports pending persistence synchronously and reopens saved catalog title", async () => {
    vi.mocked(invoke).mockResolvedValue(QUESTS);
    let finish!: (project: Project) => void;
    const save = vi.fn(() => new Promise<Project>(resolve => { finish = resolve; }));
    const { state } = mount(PROJECT, save);
    await pick();
    expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ busy: true, blocked: true }));
    await act(async () => finish({ ...PROJECT, activityQuest: { questId: 9002, ap: 40, stormPods: 1 } }));
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ busy: false, blocked: false, title: QUESTS[1].title })));
  });
  it("keeps a saved unavailable quest explicit and offers clearing it", async () => {
    vi.mocked(invoke).mockResolvedValue([]);
    const { state } = mount({ ...PROJECT, activityQuest: { questId: 9001, ap: 40, stormPods: 1 } });
    expect(await screen.findByRole("alert")).toHaveTextContent("已选关卡不在当前开放目录中");
    expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: true }));
    await userEvent.click(screen.getByRole("button", { name: "清除选关" }));
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: false })));
  });
  it("filters actual catalog titles and keeps the saved selection visible while searching", async () => {
    vi.mocked(invoke).mockResolvedValue(QUESTS);
    mount({ ...PROJECT, activityQuest: { questId: 9001, ap: 40, stormPods: 1 } });
    await userEvent.type(screen.getByRole("textbox", { name: "搜索戴冠战" }), "Ⅴ");
    expect(screen.getByRole("status")).toHaveTextContent(QUESTS[0].title);
    await userEvent.click(screen.getByRole("combobox", { name: "关卡难度" }));
    expect(screen.queryByRole("option", { name: QUESTS[0].title })).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: QUESTS[1].title })).toBeInTheDocument();
  });
  it("supports retrying a failed catalog without selecting a made-up difficulty", async () => {
    vi.mocked(invoke).mockRejectedValueOnce(new Error("离线")).mockResolvedValue(QUESTS);
    mount();
    expect(await screen.findByRole("alert")).toHaveTextContent("离线");
    await userEvent.click(screen.getByRole("button", { name: "重试读取" }));
    await pick();
    expect(screen.getByRole("status")).toHaveTextContent(QUESTS[1].title);
  });
  it("appends cost suffix only when open quest titles collide in the dropdown", async () => {
    vi.mocked(invoke).mockResolvedValue([
      { questId: 94151207, title: "冠位钻研战〔魔术师〕 Ⅶ", war: "冠位戴冠战\n魔术师", kind: "grand", ap: 40, stormPods: 0 },
      { questId: 94151247, title: "冠位钻研战〔魔术师〕 Ⅶ", war: "冠位戴冠战\n魔术师", kind: "grand", ap: 40, stormPods: 1 },
      { questId: 94151246, title: "冠位钻研战〔魔术师〕 Ⅵ", war: "冠位戴冠战\n魔术师", kind: "grand", ap: 40, stormPods: 1 },
    ]);
    const { save } = mount();
    const user = userEvent.setup();
    await user.click(await screen.findByRole("combobox", { name: "关卡难度" }));
    expect(screen.getByRole("option", { name: "冠位钻研战〔魔术师〕 Ⅶ（40 AP · 0 风暴罐）" })).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "冠位钻研战〔魔术师〕 Ⅵ" })).toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: "冠位钻研战〔魔术师〕 Ⅶ（40 AP · 1 风暴罐）" }));
    await waitFor(() => expect(save).toHaveBeenCalledWith({ ...PROJECT, activityQuest: { questId: 94151247, ap: 40, stormPods: 1 } }));
  });
  it("shows backend rollover cost notice for an expired saved Grand quest and lets user explicitly switch", async () => {
    const permanent = {
      questId: 94151247,
      title: "冠位钻研战〔魔术师〕 Ⅶ",
      war: "冠位戴冠战\n魔术师",
      kind: "grand",
      ap: 40,
      stormPods: 1,
    };
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_cn_activity_quests") return [permanent];
      if (cmd === "resolve_cn_activity_quest_rollover" && (args as { questId?: number })?.questId === 94151207) {
        return {
          expiredTitle: permanent.title,
          successor: permanent,
          message: "原「冠位钻研战〔魔术师〕 Ⅶ」限时时段已结束，当前开放版费用为 40 AP / 1 风暴罐；请重新选择当前开放关卡后开始",
        };
      }
      return null;
    });
    const { state, save } = mount({ ...PROJECT, activityQuest: { questId: 94151207, ap: 40, stormPods: 0 } });
    expect(await screen.findByRole("alert")).toHaveTextContent("40 AP / 1 风暴罐");
    expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: true }));
    expect(save).not.toHaveBeenCalled();

    await userEvent.click(screen.getByRole("button", { name: "切换为当前开放版（40 AP · 1 风暴罐）" }));
    await waitFor(() => expect(save).toHaveBeenCalledWith({
      ...PROJECT,
      activityQuest: { questId: 94151247, ap: 40, stormPods: 1 },
    }));
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({
      blocked: false,
      title: permanent.title,
    })));
  });
});

const FREE = { questId: 93000101, title: "完全幽密教室", war: "第一章 邪龙百年战争 奥尔良", spot: "那达特山", kind: "free", ap: 9, stormPods: 0 };
const OTHER_FREE = { ...FREE, questId: 93000102, title: "城塞跡地", spot: "里昂" };
const FREE_TARGET = { questId: FREE.questId, ap: 9, stormPods: 0, freeQuest: true };
type Handler = (args: unknown) => unknown;
function freeCommands(overrides: Record<string, Handler> = {}) {
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (overrides[cmd]) return overrides[cmd](args);
    if (cmd === "get_cn_activity_quests") return QUESTS;
    if (cmd === "get_cn_free_quest") return FREE;
    if (cmd === "search_cn_free_quests") return { total: 1, quests: [FREE] };
    return null;
  });
}
const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([name]) => name === cmd);
const savedTarget = (save: ReturnType<typeof vi.fn>) => (save.mock.lastCall?.[0] as Project).activityQuest;

describe("ActivityQuestSettings free quests", () => {
  it("searches, saves exactly the free target and collapses the results", async () => {
    freeCommands({ "search_cn_free_quests": () => ({ total: 57, quests: [FREE] }) });
    const { save, state } = mount();
    const user = userEvent.setup();
    await user.click(screen.getByRole("radio", { name: "自由本" }));
    expect(save).not.toHaveBeenCalled();
    const box = screen.getByRole("textbox", { name: "搜索自由本" });
    expect(box).toHaveAttribute("placeholder", "搜索章节、地点、关卡名或 ID");
    expect(screen.queryByRole("group", { name: "自由本搜索结果" })).not.toBeInTheDocument();
    await user.type(box, "奥尔良");
    const row = await screen.findByRole("button", { name: /完全幽密教室/ });
    expect(row).toHaveTextContent("第一章 邪龙百年战争 奥尔良 · 那达特山");
    expect(row).toHaveTextContent("9 AP");
    expect(screen.getByText("共 57 个，继续输入可缩小范围")).toBeVisible();
    expect(calls("search_cn_free_quests")).toEqual([["search_cn_free_quests", { query: "奥尔良" }]]);
    await user.click(row);
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(savedTarget(save)).toStrictEqual(FREE_TARGET);
    expect(box).toHaveValue("");
    expect(screen.queryByRole("group", { name: "自由本搜索结果" })).not.toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent(FREE.title);
    expect(screen.getByRole("status")).toHaveTextContent("第一章 邪龙百年战争 奥尔良 · 那达特山 · 每场最多 9 AP · 开始后自动前往助战");
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: false, busy: false, title: FREE.title })));
  });

  it("says where quests that also take a storm pod are farmed", async () => {
    freeCommands({ "search_cn_free_quests": args => (args as { query: string }).query === "冻土"
      ? { total: 0, podQuests: 1, quests: [] } : { total: 1, podQuests: 0, quests: [FREE] } });
    mount();
    const user = userEvent.setup();
    await user.click(screen.getByRole("radio", { name: "自由本" }));
    const box = screen.getByRole("textbox", { name: "搜索自由本" });
    await user.type(box, "冻土");
    expect(await screen.findByText("另有 1 个每场要消耗风暴罐，请在自动排程里刷")).toBeVisible();
    await user.clear(box);
    await user.type(box, "幽");
    expect(await screen.findByRole("button", { name: /完全幽密教室/ })).toBeVisible();
    expect(screen.queryByText(/风暴罐，请在自动排程/)).not.toBeInTheDocument();
  });

  it("shows when nothing matches and lets a failed search be retried", async () => {
    let fail = true;
    freeCommands({ "search_cn_free_quests": args => {
      if ((args as { query: string }).query === "无") return { total: 0, quests: [] };
      if (fail) { fail = false; throw new Error("网络断开"); }
      return { total: 1, quests: [FREE] };
    } });
    mount();
    const user = userEvent.setup();
    await user.click(screen.getByRole("radio", { name: "自由本" }));
    await user.type(screen.getByRole("textbox", { name: "搜索自由本" }), "无");
    expect(await screen.findByText("没有找到自由本")).toBeVisible();
    await user.clear(screen.getByRole("textbox", { name: "搜索自由本" }));
    await user.type(screen.getByRole("textbox", { name: "搜索自由本" }), "幽");
    expect(await screen.findByRole("alert")).toHaveTextContent("网络断开");
    await user.click(screen.getByRole("button", { name: "重试搜索" }));
    expect(await screen.findByRole("button", { name: /完全幽密教室/ })).toBeVisible();
  });

  it("drops a slower, older search result", async () => {
    const pending = new Map<string, (value: unknown) => void>();
    freeCommands({ "search_cn_free_quests": args => new Promise(resolve => { pending.set((args as { query: string }).query, resolve); }) });
    mount();
    const user = userEvent.setup();
    await user.click(screen.getByRole("radio", { name: "自由本" }));
    const box = screen.getByRole("textbox", { name: "搜索自由本" });
    await user.type(box, "城");
    await waitFor(() => expect(pending.has("城")).toBe(true));
    await user.type(box, "塞");
    await waitFor(() => expect(pending.has("城塞")).toBe(true));
    await act(async () => { pending.get("城塞")!({ total: 1, quests: [OTHER_FREE] }); });
    await act(async () => { pending.get("城")!({ total: 1, quests: [FREE] }); });
    expect(await screen.findByRole("button", { name: /城塞跡地/ })).toBeVisible();
    expect(screen.queryByRole("button", { name: /完全幽密教室/ })).not.toBeInTheDocument();
  });

  it("opens a saved free quest on its tab with its title and never asks for a Grand rollover", async () => {
    freeCommands();
    const { state } = mount({ ...PROJECT, activityQuest: FREE_TARGET });
    expect(screen.getByRole("radio", { name: "自由本" })).toBeChecked();
    expect(await screen.findByText(FREE.title)).toBeVisible();
    expect(calls("get_cn_free_quest")).toEqual([["get_cn_free_quest", { questId: FREE.questId }]]);
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: false, title: FREE.title })));
    expect(calls("resolve_cn_activity_quest_rollover")).toHaveLength(0);
    expect(screen.queryByText(/不在当前开放目录中/)).not.toBeInTheDocument();
  });

  it("keeps the saved price when the current free quest price differs", async () => {
    freeCommands({ "get_cn_free_quest": () => ({ ...FREE, ap: 7 }) });
    const { save } = mount({ ...PROJECT, activityQuest: FREE_TARGET });
    expect(await screen.findByText(/每场最多 9 AP/)).toBeVisible();
    expect(save).not.toHaveBeenCalled();
  });

  it("blocks while a saved free quest cannot be read, then retries", async () => {
    let fail = true;
    freeCommands({ "get_cn_free_quest": () => {
      if (fail) { fail = false; throw "该自由本已关闭"; }
      return FREE;
    } });
    const { state } = mount({ ...PROJECT, activityQuest: FREE_TARGET });
    expect(await screen.findByRole("alert")).toHaveTextContent("该自由本已关闭");
    expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: true }));
    await userEvent.click(screen.getByRole("button", { name: "重新读取" }));
    expect(await screen.findByText(FREE.title)).toBeVisible();
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: false, title: FREE.title })));
  });

  it("lets an unreadable free quest be cleared or replaced", async () => {
    freeCommands({ "get_cn_free_quest": () => { throw "该自由本已关闭"; } });
    const { state, save } = mount({ ...PROJECT, activityQuest: FREE_TARGET });
    expect(await screen.findByRole("alert")).toHaveTextContent("该自由本已关闭");
    const user = userEvent.setup();
    await user.type(screen.getByRole("textbox", { name: "搜索自由本" }), "幽");
    await user.click(await screen.findByRole("button", { name: /完全幽密教室/ }));
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: false, title: FREE.title })));
    await user.click(screen.getByRole("button", { name: "清除选关" }));
    await waitFor(() => expect(savedTarget(save)).toBeNull());
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: false, title: null })));
  });

  it("does not let a failed Grand catalog block a saved free quest", async () => {
    freeCommands({ "get_cn_activity_quests": () => { throw new Error("目录离线"); } });
    const { state } = mount({ ...PROJECT, activityQuest: FREE_TARGET });
    expect(await screen.findByText(FREE.title)).toBeVisible();
    await waitFor(() => expect(calls("get_cn_activity_quests")).toHaveLength(1));
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: false, title: FREE.title })));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("saves a Grand pick without the free flag after switching tabs", async () => {
    freeCommands({ "get_cn_free_quest": () => { throw "该自由本已关闭"; } });
    const { save, state } = mount({ ...PROJECT, activityQuest: FREE_TARGET });
    await userEvent.click(screen.getByRole("radio", { name: "戴冠战 / 柱子战" }));
    expect(save).not.toHaveBeenCalled();
    await pick();
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(savedTarget(save)).toStrictEqual({ questId: 9002, ap: 40, stormPods: 1 });
    await waitFor(() => expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ blocked: false, title: QUESTS[1].title })));
    expect(screen.queryByText(/该自由本已关闭/)).not.toBeInTheDocument();
  });
});
