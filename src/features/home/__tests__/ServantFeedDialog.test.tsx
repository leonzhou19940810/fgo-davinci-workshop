import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { invoke } from "../../../tauri";
import { renderWithTheme } from "../../../test/renderWithTheme";
import type { EmberTarget } from "../../../types/emberWorkflow";
import type { ServantFeed } from "../../../types/servantFeed";
import { ServantFeedDialog } from "../ServantFeedDialog";

vi.mock("../../../tauri", () => ({ invoke: vi.fn(), emit: vi.fn(), listen: vi.fn() }));

const target = (servant: string, current = 20): EmberTarget => ({
  servant, current, cap: 80, remaining: 100, portrait: Array(360).fill(servant.length),
  thumbnail: [1], hp: 10, attack: 20, serial: "sim",
});
const feed = (change: Partial<ServantFeed> = {}, targets = [target("甲")]): ServantFeed => ({
  stage: "idle", message: "", batches: 0, cards: 0, qp: 0, goal: 120,
  policy: { enabled: true, targets, preserveFiveStar: false, maxBatches: 5, maxTriggers: 10, minQpReserve: 5_000_000 },
  needs: targets.length
    ? { fourStar: { cards: 270, batches: 14, qp: 3_607_200 }, fiveStar: { cards: 90, batches: 5, qp: 1_803_600 } }
    : null,
  useGrails: false, grails: 0, grailNeeds: { grails: 17, coins: 300, qp: 214_000_000 },
  ...change,
});
const openPage = vi.fn();

function Harness({ initial }: { initial: ServantFeed }) {
  const [value, setValue] = useState(initial);
  return <ServantFeedDialog open onOpenChange={() => {}} feed={value} onFeed={setValue}
    loadError="" onOpenPage={openPage} />;
}
const calls = () => vi.mocked(invoke).mock.calls.map(([command]) => command);

describe("ServantFeedDialog", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    openPage.mockReset().mockResolvedValue(undefined);
  });

  it("shows what is still needed and leaves out 5 stars that are kept", () => {
    const { unmount } = renderWithTheme(<Harness initial={feed()} />);
    expect(screen.getByText(/全用 5★ 约 90 张（5 批，1,803,600 QP）/)).toHaveTextContent("4★ 约 270 张（14 批");
    unmount();
    const kept = feed();
    kept.policy.preserveFiveStar = true;
    renderWithTheme(<Harness initial={kept} />);
    expect(screen.getByText(/全用 4★ 约 270 张/)).not.toHaveTextContent("5★ 约");
  });

  it("says when it stops and starts only on request", async () => {
    vi.mocked(invoke).mockResolvedValue(feed({ stage: "running", message: "正在找 甲" }));
    renderWithTheme(<Harness initial={feed()} />);
    expect(screen.getByText(/到目标、种火用完或 QP 到保留线时停下/)).toBeVisible();
    expect(screen.getByText("甲 会先停在当前上限 Lv.80。")).toBeVisible();
    expect(screen.queryByLabelText("每次最多批数")).toBeNull();
    expect(screen.queryByLabelText("每个任务最多触发次数")).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "开始强化" }));
    expect(calls()).toEqual(["start_cn_servant_feed"]);
    expect(await screen.findByText("正在找 甲")).toBeVisible();
    expect(screen.queryByRole("button", { name: "开始强化" })).toBeNull();
    expect(screen.getByRole("button", { name: "移除强化目标1" })).toBeDisabled();
    await userEvent.click(screen.getByRole("button", { name: "停止" }));
    expect(calls()).toEqual(["start_cn_servant_feed", "stop_cn_servant_feed"]);
  });

  it("uses grails only after the switch and says how many it can take", async () => {
    vi.mocked(invoke).mockImplementation(async (_, args) =>
      feed({ useGrails: (args as { useGrails: boolean }).useGrails }));
    renderWithTheme(<Harness initial={feed()} />);
    const grails = screen.getByRole("switch", { name: "到等级上限时自动用圣杯" });
    expect(grails).not.toBeChecked();
    expect(screen.queryByText(/最多用 17 个圣杯/)).toBeNull();
    await userEvent.click(grails);
    expect(vi.mocked(invoke).mock.calls[0]).toEqual([
      "update_cn_servant_feed", expect.objectContaining({ goal: 120, useGrails: true }),
    ]);
    expect(await screen.findByText(/最多用 17 个圣杯、300 枚从者币、214,000,000 QP，用了收不回来/)).toBeVisible();
    expect(screen.queryByText(/会先停在当前上限/)).toBeNull();
    // Another change must not switch it off again.
    await userEvent.click(screen.getByRole("switch", { name: /保留 5★/ }));
    expect(vi.mocked(invoke).mock.calls[1][1]).toMatchObject({ useGrails: true });
  });

  it("keeps an empty queue from starting and only opens the page when asked", async () => {
    renderWithTheme(<Harness initial={feed({}, [])} />);
    expect(screen.getByRole("button", { name: "开始强化" })).toBeDisabled();
    await userEvent.click(screen.getByRole("button", { name: "打开游戏强化页" }));
    expect(openPage).toHaveBeenCalledTimes(1);
    expect(await screen.findByText("已打开游戏里的从者强化页")).toBeVisible();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("saves a recorded servant after the queued ones and rejects a duplicate", async () => {
    let next = target("乙");
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "capture_cn_ember_target") return next;
      return feed({}, (args as { policy: ServantFeed["policy"] }).policy.targets);
    });
    renderWithTheme(<Harness initial={feed()} />);
    await userEvent.click(screen.getByRole("button", { name: "记录当前强化页的从者" }));
    expect(await screen.findByText("2. 乙 · Lv.20/80")).toBeVisible();
    next = target("甲");
    await userEvent.click(screen.getByRole("button", { name: "记录当前强化页的从者" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("已记录");
    expect(calls().filter(c => c === "update_cn_servant_feed")).toHaveLength(1);
  });

  it("offers only the check after an unread result", async () => {
    vi.mocked(invoke).mockResolvedValue(feed({ message: "已核对" }, []));
    renderWithTheme(<Harness initial={feed({ stage: "needsCheck", message: "请在游戏里核对" })} />);
    expect(screen.queryByRole("button", { name: "开始强化" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "已在游戏里核对" }));
    expect(calls()).toEqual(["acknowledge_cn_servant_feed"]);
    await waitFor(() => expect(screen.getByRole("button", { name: "开始强化" })).toBeDisabled());
  });

  it("does not start with the old limit when the typed one was rejected", async () => {
    vi.mocked(invoke).mockResolvedValue(feed({ stage: "running", message: "正在找 甲" }));
    renderWithTheme(<Harness initial={feed()} />);
    const goal = screen.getByLabelText("目标等级");
    await userEvent.clear(goal);
    await userEvent.type(goal, "0");
    await userEvent.click(screen.getByRole("button", { name: "开始强化" }));
    expect(invoke).not.toHaveBeenCalled();
    expect(screen.getByText(/目标等级需在 2 到 120 之间，已恢复原来的数值/)).toBeVisible();
    expect(goal).toHaveValue(120);
    await userEvent.click(screen.getByRole("button", { name: "开始强化" }));
    expect(calls()).toEqual(["start_cn_servant_feed"]);
  });

  it("starts at once after the rejected limit was corrected", async () => {
    vi.mocked(invoke).mockResolvedValue(feed());
    renderWithTheme(<Harness initial={feed()} />);
    const goal = screen.getByLabelText("目标等级");
    await userEvent.clear(goal);
    await userEvent.type(goal, "0{Enter}");
    await userEvent.clear(goal);
    await userEvent.type(goal, "90{Enter}");
    await waitFor(() => expect(calls()).toEqual(["update_cn_servant_feed"]));
    expect(vi.mocked(invoke).mock.calls[0][1]).toMatchObject({ goal: 90 });
    await userEvent.click(screen.getByRole("button", { name: "开始强化" }));
    expect(calls()).toEqual(["update_cn_servant_feed", "start_cn_servant_feed"]);
  });

  it("shows why a start was refused", async () => {
    vi.mocked(invoke).mockRejectedValue("刷本任务还在处理，请先停止");
    renderWithTheme(<Harness initial={feed()} />);
    await userEvent.click(screen.getByRole("button", { name: "开始强化" }));
    expect(await screen.findByText("刷本任务还在处理，请先停止")).toBeVisible();
    expect(screen.getByRole("button", { name: "开始强化" })).toBeEnabled();
  });
});
