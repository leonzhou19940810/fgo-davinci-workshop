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
