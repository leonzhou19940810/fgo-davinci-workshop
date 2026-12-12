import { fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke, openExternalUrl } from "../../../tauri";
import { EmberPlanDialog } from "../EmberPlanDialog";
import { QuestGuide } from "../QuestGuide";

vi.mock("../../../tauri", () => ({ invoke: vi.fn(), openExternalUrl: vi.fn() }));
beforeEach(() => { vi.resetAllMocks(); });

it("reads the level, plans with the chosen stock, and opens matching ember quests on request", async () => {
  const user = userEvent.setup();
  const onFind = vi.fn();
  vi.mocked(invoke).mockResolvedValueOnce({ current: 1, cap: 25, remaining: 100, name: "列奥尼达一世", emberClass: "枪" })
    .mockResolvedValueOnce({ experience: 260000, cards: 3, missing: 2 });
  renderWithTheme(<EmberPlanDialog onFind={onFind} />);
  await user.click(screen.getByRole("button", { name: "种火规划" }));
  expect(invoke).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "读取游戏等级" }));
  expect(await screen.findByText(/Lv. 1\/25/)).toBeVisible();
  fireEvent.change(screen.getByLabelText("这类种火库存"), { target: { value: "1" } });
  await user.click(screen.getByRole("button", { name: "计算需求" }));
  expect(invoke).toHaveBeenCalledWith("plan_cn_embers", { current: 1, target: 25, remaining: 100, rarity: 5, matched: true, owned: 1 });
  expect(await screen.findByText(/库存还缺 2 张/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "查找种火本" }));
  expect(onFind).toHaveBeenCalledWith("枪");
});

it("locates a daily quest only after an explicit click and offers its source page", async () => {
  const title = "每日替换 搜集种火<弓·术篇> 极级";
  const user = userEvent.setup();
  vi.mocked(invoke).mockResolvedValueOnce({ total:1, items:{}, updated:1, quests:[{
    id:94061630,name:title,war:"每日任务",spot:"每日任务",kind:"event",ap:40,openedAt:1,closedAt:2145888000,runs:0,rates:{},
  }] }).mockResolvedValueOnce({ questId: 94061630, message: "画面显示 20 AP", displayedAp: 20 });
  vi.mocked(openExternalUrl).mockResolvedValue(undefined);
  renderWithTheme(<QuestGuide onBack={vi.fn()} emberQuery="弓" />);
  await user.click(await screen.findByRole("button", { name: title }));
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.click(screen.getByRole("button", { name:"Chaldea 关卡" }));
  expect(openExternalUrl).toHaveBeenCalledWith("https://cn.chaldea.center/quest/94061630");
  await user.click(screen.getByRole("button", { name:"在蓝叠定位种火本" }));
  await waitFor(() => expect(screen.getByText("画面显示 20 AP")).toBeVisible());
  expect(invoke).toHaveBeenCalledWith("locate_cn_ember_quest",{questId:94061630});
});

it("selects a main quest from a free quest's map even after the map image fails", async () => {
  const user = userEvent.setup();
  const free = { id: 93000301, name: "私掠船团", war: "第三特异点", spot: "海盗船", kind: "free",
    ap: 12, openedAt: 1, closedAt: 2145888000, runs: 2311, rates: { 6503: 64.2 } };
  const story = { ...free, id: 101, name: "主线关卡", kind: "main" };
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === "get_cn_chapter_map") return { war: free.war, width: 200, height: 100, image: "https://example.test/map.png",
      spots: [{ id: 1, name: free.spot, x: 50, y: 40, quests: [free] }, { id: 2, name: "海盗岛", x: 140, y: 85, quests: [story] }] };
    return { total: 1, items: {6503:"英雄之证"}, updated: 1, quests: [args?.query === "101" ? story : free] };
  });
  renderWithTheme(<QuestGuide onBack={vi.fn()} />);
  await user.click(await screen.findByRole("button", { name: free.name }));
  await user.click(screen.getByRole("button", { name: "地图选关" }));
  const image = await screen.findByRole("img", { name: "第三特异点地图" });
  await user.click(screen.getByRole("button", { name: "海盗岛" }));
  fireEvent.error(image);
  await user.click(screen.getByRole("button", { name: "主线 · 主线关卡" }));
  expect(await screen.findByRole("button", { name: story.name })).toHaveAttribute("aria-expanded", "true");
  expect(screen.getByRole("textbox", { name:"搜索关卡" })).toHaveValue("101");
});

it("uses the selected game inventory cell and explicit event multiplier", async () => {
  const user = userEvent.setup();
  const rows = Array.from({length: 8}, () => Array<number | null>(5).fill(0));
  rows[5][1] = 2;
  rows[7][0] = null;
  vi.mocked(invoke).mockResolvedValueOnce({current:109, cap:110, remaining:2067000, emberClass:"术"})
    .mockResolvedValueOnce({rows}).mockResolvedValueOnce({experience:2067000,cards:39,missing:37});
  renderWithTheme(<EmberPlanDialog onFind={vi.fn()} />);
  await user.click(screen.getByRole("button", {name:"种火规划"}));
  await user.click(screen.getByRole("button", {name:"读取游戏等级"}));
  await user.click(screen.getByRole("button", {name:"读取种火库存"}));
  expect(await screen.findByText("—")).toBeVisible();
  await user.click(screen.getByRole("button", {name:"暗阶 4星 2张"}));
  await user.click(screen.getByRole("checkbox", {name:/EXP 2倍/}));
  await user.click(screen.getByRole("button", {name:"计算需求"}));
  expect(invoke).toHaveBeenCalledWith("plan_cn_embers", {current:109,target:110,remaining:2067000,rarity:4,matched:false,owned:2,doubleExp:true});
});

it("prepares a batch without spending and applies only after the player confirms the quoted batch", async () => {
  const user = userEvent.setup();
  const batch = {servant:"水妃摩根",current:109,cap:110,goal:110,remaining:2067000,
    experience:496800,qp:40080,stars:[4,4,5,5],portrait:[3],badges:[[1]]};
  vi.mocked(invoke).mockResolvedValueOnce(batch).mockResolvedValueOnce("本批强化完成");
  renderWithTheme(<EmberPlanDialog onFind={vi.fn()} />);
  await user.click(screen.getByRole("button",{name:"种火规划"}));
  fireEvent.change(screen.getByLabelText("目标等级"),{target:{value:"110"}});
  await user.click(screen.getByRole("button",{name:"在游戏中自动选种火"}));
  expect(await screen.findByText("+496,800 EXP")).toBeVisible();
  expect(screen.getByText("40,080 QP")).toBeVisible();
  expect(screen.getByText(/5★ × 2、4★ × 2/)).toBeVisible();
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("prepare_cn_ember_batch",{goal:110});
  await user.click(screen.getByRole("button",{name:"确认使用这批种火强化"}));
  expect(invoke).toHaveBeenCalledWith("apply_cn_ember_batch",{batch});
  expect(await screen.findByText("本批强化完成")).toBeVisible();
  expect(screen.queryByRole("button",{name:"确认使用这批种火强化"})).toBeNull();
});

it("starts bounded ember farming only for an explicitly located daily quest", async () => {
  const title="每日替换 搜集种火<弓·术篇> 极级";
  const start=vi.fn().mockResolvedValue(undefined);
  const user=userEvent.setup();
  vi.mocked(invoke).mockResolvedValueOnce({total:1,items:{},updated:1,quests:[{
    id:94061630,name:title,war:"每日任务",spot:"每日任务",kind:"event",ap:40,openedAt:1,closedAt:2145888000,runs:0,rates:{}
  }]}).mockResolvedValueOnce({ questId: 94061630, message: "已定位「" + title + "」", displayedAp: 20 });
  renderWithTheme(<QuestGuide onBack={vi.fn()} emberQuery="术" farm={{team:"种火队",start}} />);
  await user.click(await screen.findByRole("button",{name:title}));
  expect(screen.queryByRole("button",{name:"安排补刷（种火队）"})).toBeNull();
  await user.click(screen.getByRole("button",{name:"在蓝叠定位种火本"}));
  expect(start).not.toHaveBeenCalled();
  await user.click(await screen.findByRole("button",{name:"安排补刷（种火队）"}));
  fireEvent.change(await screen.findByLabelText("补刷场数"),{target:{value:"2"}});
  await user.click(screen.getByRole("button",{name:"用「种火队」开始补刷"}));
  expect(start).toHaveBeenCalledWith(94061630,20,2);
});

it("enters chapter support only after a separate click with the observed AP", async () => {
  const user = userEvent.setup();
  const quest = {id:93040504, name:"禁果之园", war:"奏章Ⅳ", spot:"暴食区", kind:"free",
    ap:21, openedAt:1, closedAt:2145888000, runs:0, rates:{}};
  vi.mocked(invoke).mockResolvedValueOnce({total:1, items:{}, updated:1, quests:[quest]})
    .mockResolvedValueOnce({ questId: 93040504, message: "暴食区 · 已定位「禁果之园」，画面显示 21 AP", displayedAp: 21 })
    .mockResolvedValueOnce("已进入「禁果之园」助战页");
  const start = vi.fn();
  renderWithTheme(<QuestGuide onBack={vi.fn()} farm={{team:"普通队伍",start}} />);
  await user.click(await screen.findByRole("button",{name:"禁果之园"}));
  expect(screen.queryByRole("button",{name:"进入该关卡助战"})).toBeNull();
  await user.click(screen.getByRole("button",{name:"在蓝叠定位关卡"}));
  expect(await screen.findByText(/画面显示 21 AP/)).toBeVisible();
  expect(invoke).toHaveBeenCalledWith("locate_cn_chapter_quest",{questId:93040504});
  expect(screen.queryByLabelText("补刷场数")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(2);
  await user.click(screen.getByRole("button",{name:"进入该关卡助战"}));
  expect(invoke).toHaveBeenCalledWith("enter_cn_chapter_quest", {questId:93040504, expectedAp:21});
  expect(await screen.findByText("已进入「禁果之园」助战页")).toBeVisible();
  expect(start).not.toHaveBeenCalled();
  expect(screen.queryByRole("button",{name:"进入该关卡助战"})).toBeNull();
});

it("allows zero AP chapter support and discards the quote after entry fails", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockResolvedValueOnce({total:1, items:{}, updated:1, quests:[{
    id:1, name:"首通关卡", war:"奏章Ⅲ", spot:"月面", kind:"main", ap:20,
    openedAt:1, closedAt:2145888000, runs:0, rates:{},
  }]}).mockResolvedValueOnce({ questId: 1, message: "已定位首通关卡", displayedAp: 0 })
    .mockRejectedValueOnce("关卡消耗已变化，请重新定位")
    .mockRejectedValueOnce("截图读取失败");
  renderWithTheme(<QuestGuide onBack={vi.fn()} />);
  await user.click(await screen.findByRole("button",{name:"首通关卡"}));
  await user.click(screen.getByRole("button",{name:"在蓝叠定位关卡"}));
  await user.click(await screen.findByRole("button",{name:"进入该关卡助战"}));
  expect(invoke).toHaveBeenCalledWith("enter_cn_chapter_quest",{questId:1,expectedAp:0});
  expect(await screen.findByText("关卡消耗已变化，请重新定位")).toBeVisible();
  expect(screen.queryByRole("button",{name:"进入该关卡助战"})).toBeNull();
  await user.click(screen.getByRole("button",{name:"在蓝叠定位关卡"}));
  expect(await screen.findByText("截图读取失败")).toBeVisible();
  expect(screen.queryByRole("button",{name:"进入该关卡助战"})).toBeNull();
});

it("captures the selected servant before leaving for ember farming", async () => {
  const user = userEvent.setup();
  const target = {servant:"水妃摩根", current:109, cap:110, remaining:2067000, portrait:[1], thumbnail:[2], serial:"test-device"};
  const onContinue = vi.fn();
  vi.mocked(invoke).mockResolvedValueOnce(target);
  renderWithTheme(<EmberPlanDialog onFind={vi.fn()} onContinue={onContinue} />);
  await user.click(screen.getByRole("button", {name:"种火规划"}));
  fireEvent.change(screen.getByLabelText("目标等级"), {target:{value:"110"}});
  await user.click(screen.getByRole("button", {name:"记住当前从者，安排补刷后强化"}));
  await waitFor(() => expect(onContinue).toHaveBeenCalledWith({target,goal:110}, ""));
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("capture_cn_ember_target");
});

it("passes an explicit resource budget for farming followed by enhancement", async () => {
  const user = userEvent.setup();
  const title = "每日替换 搜集种火<弓·术篇> 极级";
  const start = vi.fn().mockResolvedValue(undefined);
  const target = {servant:"水妃摩根", current:109, cap:110, remaining:2067000, portrait:[1], thumbnail:[2], serial:"test-device"};
  vi.mocked(invoke).mockResolvedValueOnce({total:1,items:{},updated:1,quests:[{
    id:94061630,name:title,war:"每日任务",spot:"每日任务",kind:"event",ap:40,openedAt:1,closedAt:2145888000,runs:0,rates:{}
  }]}).mockResolvedValueOnce({ questId: 94061630, message: "已定位，画面显示 20 AP", displayedAp: 20 });
  renderWithTheme(<QuestGuide onBack={vi.fn()} farm={{team:"种火队",start,continuation:{target,goal:110}}} />);
  await user.click(await screen.findByRole("button",{name:title}));
  await user.click(screen.getByRole("button",{name:"在蓝叠定位种火本"}));
  await user.click(await screen.findByRole("button",{name:"安排补刷并强化（水妃摩根）"}));
  await user.click(await screen.findByRole("checkbox",{name:"按总预算持续强化到目标等级"}));
  const button = screen.getByRole("button",{name:"用「种火队」补刷后自动强化"});
  expect(button).toBeDisabled();
  fireEvent.change(screen.getByLabelText("强化种火预算"),{target:{value:"60"}});
  fireEvent.change(screen.getByLabelText("强化QP预算"),{target:{value:"60000"}});
  fireEvent.change(screen.getByLabelText("补刷场数"),{target:{value:"2"}});
  expect(start).not.toHaveBeenCalled();
  await user.click(button);
  expect(start).toHaveBeenCalledWith(94061630,20,2,{maxCards:60,maxQp:60000});
});
