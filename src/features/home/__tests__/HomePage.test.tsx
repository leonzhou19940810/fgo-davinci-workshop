import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import type { MysticCode } from "../../../types/mysticCode";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { snapshot } from "../../chaldea/__tests__/fixtures";
import { EMPTY_AP_RECOVERY_USAGE } from "../../../types/battleRunStatus";
import { HomePage } from "../HomePage";

const codes: MysticCode[] = [470, 20].map((id) => ({
  id,
  name: `御主 ${id}`,
  itemMalePath: null,
  itemFemalePath: null,
  masterFigureMalePath: `/assets/mystic-codes/${id}/master-figure-male.png`,
  masterFigureFemalePath: `/assets/mystic-codes/${id}/master-figure-female.png`,
  masterFaceMalePath: `/assets/mystic-codes/${id}/master-face-male.png`,
  masterFaceFemalePath: `/assets/mystic-codes/${id}/master-face-female.png`,
  skills: [],
}));

function renderHome(overrides: Partial<React.ComponentProps<typeof HomePage>> = {}) {
  const onSelectFigure = vi.fn(async () => {});
  renderWithTheme(
    <HomePage
      mysticCodes={codes}
      figureId={470}
      gender="female"
      showSummon
      showEnhancement
      showRankUpQuest
      onSelectFigure={onSelectFigure}
      onOpenTeam={vi.fn()}
      onOpenSummon={vi.fn()}
      onOpenPacketCapture={vi.fn()}
      onOpenLotteryDraw={vi.fn()}
      onOpenCraftEssenceEnhancement={vi.fn()}
      onOpenRankUpQuest={vi.fn()}
      {...overrides}
    />,
  );
  return onSelectFigure;
}

describe("HomePage", () => {
  const original = vi.mocked(invoke).getMockImplementation()!;
  afterEach(() => {
    vi.mocked(invoke).mockImplementation(original);
  });

  it("keeps showing the device while an update holds back the poll", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const replies = [{ connected: false, deviceName: null }, { connected: true, deviceName: "device" }, null];
      let polls = 0;
      vi.mocked(invoke).mockImplementation(async (command, args) => command === "check_adb"
        ? replies[Math.min(polls++, 2)]
        : original(command, args));
      renderHome();
      const missing = /先在下方连接模拟器/;
      expect(await screen.findByText(missing)).toBeVisible();
      await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
      expect(screen.queryByText(missing)).toBeNull();
      await act(async () => { await vi.advanceTimersByTimeAsync(3100); });
      expect(polls).toBeGreaterThan(2);
      expect(screen.queryByText(missing)).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens the servant enhancement dialog without touching the game", async () => {
    const navigate = vi.fn();
    const startCe = vi.fn();
    vi.mocked(invoke).mockImplementation(async (command, args) => command === "get_cn_servant_feed"
      ? {
        stage: "idle", message: "", batches: 0, cards: 0, qp: 0, goal: 120, needs: null, useGrails: false, grails: 0, grailNeeds: null,
        policy: { enabled: true, targets: [], preserveFiveStar: false, maxBatches: 5, maxTriggers: 10, minQpReserve: 0 },
      }
      : original(command, args));
    const user = userEvent.setup();
    renderHome({ onNavigateEnhancement: navigate, onOpenCraftEssenceEnhancement: startCe });
    await user.click(screen.getByRole("button", { name: "从者强化" }));
    expect(await screen.findByRole("dialog", { name: "从者强化" })).toBeVisible();
    expect(navigate).not.toHaveBeenCalled();
    expect(startCe).not.toHaveBeenCalled();
  });

  it.each(["CN", "JP", "TW"] as const)("opens the year review from the %s home page and leads on to the sync", async server => {
    vi.mocked(invoke).mockImplementation(async (command, args) => command === "get_year_review"
      ? { status: "needsSync" } : original(command, args));
    const sync = vi.fn();
    const user = userEvent.setup();
    renderHome({ server, onOpenChaldea: sync });
    await user.click(within(screen.getByRole("navigation", { name: "快捷启动" })).getByRole("button", { name: "星之年鉴" }));
    const dialog = await screen.findByRole("dialog", { name: "星之年鉴" });
    await user.click(await within(dialog).findByRole("button", { name: "去同步" }));
    expect(sync).toHaveBeenCalledOnce();
  });

  it("opens only the CN bond target list when the dream lantern entry is clicked", async () => {
    const bond = vi.fn().mockResolvedValue(undefined);
    const enhance = vi.fn();
    const user = userEvent.setup();
    renderHome({ onNavigateEnhancement: enhance, onNavigateBond: bond });
    expect(bond).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "梦火" }));
    expect(await screen.findByText("已到达牵绊等级上限开放的从者选择页")).toBeVisible();
    expect(enhance).not.toHaveBeenCalled();
    expect(bond).toHaveBeenCalledOnce();
  });

  it("shows real CN progress, device and team steps, resources and today's runs", async () => {
    vi.mocked(invoke).mockImplementation(async command => {
      if (command === "check_adb") return { connected: true, deviceName: "device" };
      if (command === "get_cn_zero_ap_queue_preset") return { totalQuests: 173, claimedQuests: 16 };
      if (command === "get_cn_active_workflows") return { chapterClear: { stage: "paused" } };
      if (command === "get_account_resource_counts") return {
        status: "available", server: "CN", counts: { gold: 0, saintQuartz: 47 },
      };
      return null;
    });
    const clear = vi.fn();
    const team = vi.fn();
    const user = userEvent.setup();
    renderHome({
      server: "CN", teamName: "周回一队", onOpenChapterClear: clear, onOpenTeam: team,
      accountSnapshot: snapshot,
      battleDailyStatistics: { dayStartMs: 0, calculatedAtMs: 0, durationMs: 0, apRecoveryUsage: EMPTY_AP_RECOVERY_USAGE, completedRuns: 5 },
    });
    expect(await screen.findByText("16 / 173")).toBeVisible();
    expect(screen.getByText("第 2 部第 1 章 → 奏章Ⅳ · 173 关")).toBeVisible();
    expect(screen.getByRole("progressbar", { name: "首通进度" })).toHaveValue(16);
    expect(screen.getByRole("heading", { name: "推图" })).toBeVisible();
    expect(screen.getByText("禁石 · 禁令咒")).toBeVisible();
    expect(screen.getByText("当前队伍 · 周回一队")).toBeVisible();
    expect(screen.getAllByLabelText("已完成")).toHaveLength(2);
    expect(screen.getByText("待确认")).toBeVisible();
    const ledger = within(screen.getByRole("region", { name: "迦勒底概览" }));
    expect(ledger.getAllByRole("definition").map(item => item.textContent)).toEqual(["47", "0", "123,456", "5"]);
    expect(clear).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "前往推图" }));
    await user.click(screen.getByRole("button", { name: "切换编队" }));
    expect(clear).toHaveBeenCalledOnce();
    expect(team).toHaveBeenCalledOnce();
  });

  it("refreshes the companion immediately when a paused scheduler is dismissed", async () => {
    let dismissed = false;
    vi.mocked(invoke).mockImplementation(async command => command === "get_cn_active_workflows"
      ? { scheduler: dismissed ? null : { phase: "paused", message: "已中断" } }
      : null);
    renderHome({ server: "CN" });
    const companion = within(screen.getByRole("region", { name: "工坊伴侣" }));
    expect(await companion.findByText("待确认")).toBeVisible();
    const event = "cn-workflow-dock-updated";
    const subscription = vi.mocked(listen).mock.calls.slice().reverse().find(([name]) => name === event);
    expect(subscription).toBeDefined();
    dismissed = true;
    await act(async () => subscription![1]({ event, id: 1, payload: null }));
    expect(companion.getByText("空闲中")).toBeVisible();
    expect(companion.queryByText("待确认")).toBeNull();
  });

  it("keeps a sleeping CN schedule active and shows its next step", async () => {
    vi.mocked(invoke).mockImplementation(async command => command === "get_cn_active_workflows"
      ? { scheduler: { phase: "sleeping" } }
      : null);
    renderHome({ server: "CN" });
    expect(await screen.findByText("运行中")).toBeVisible();
    expect(screen.getByText("排程正在休眠，下一轮会按计划继续。")).toBeVisible();
  });

  it("respects unknown resource balances after a partial account sync", async () => {
    vi.mocked(invoke).mockImplementation(async command => command === "get_account_resource_counts"
      ? { status: "available", server: "CN", counts: { gold: 3, saintQuartz: null } }
      : null);
    renderHome({
      server: "CN",
      accountSnapshot: { ...snapshot, master: { ...snapshot.master, stone: 99, freeStone: 17, paidStone: 3 } },
    });
    const ledger = within(screen.getByRole("region", { name: "迦勒底概览" }));
    await ledger.findByText("3");
    expect(ledger.getAllByRole("definition").map(item => item.textContent)).toEqual(["--", "3", "123,456", "--"]);
    expect(ledger.queryByText("99")).not.toBeInTheDocument();
  });

  it("leaves unknown values blank and keeps CN actions usable when IPC fails", async () => {
    vi.mocked(invoke).mockRejectedValue(new Error("离线"));
    const clear = vi.fn();
    renderHome({ server: "CN", onOpenChapterClear: clear, onOpenChaldea: vi.fn(), showWorkshopCompanion: false });
    expect(screen.queryByRole("region", { name: "工坊伴侣" })).not.toBeInTheDocument();
    expect(screen.getAllByText("--")).toHaveLength(4);
    expect(screen.getByText("-- / --")).toBeVisible();
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "同步迦勒底账本 →" })).toBeEnabled();
    await userEvent.setup().click(screen.getByRole("button", { name: "前往推图" }));
    expect(clear).toHaveBeenCalledOnce();
  });

  it("ignores other servers' balances and does not fetch CN progress on JP", async () => {
    vi.mocked(invoke).mockImplementation(async cmd => {
      if (cmd === "get_account_resource_counts") return {
        status: "serverMismatch", server: "CN", counts: { gold: 4, saintQuartz: 3 },
      };
      if (cmd === "get_automation_status") return { status: "running" };
      return null;
    });
    renderHome({ server: "JP", accountSnapshot: snapshot });
    expect(await screen.findByText("运行中")).toBeVisible();
    expect(within(screen.getByRole("region", { name: "迦勒底概览" })).getAllByText("--")).toHaveLength(4);
    expect(screen.queryByText(/0 AP/)).not.toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("get_cn_zero_ap_queue_preset");
    expect(invoke).not.toHaveBeenCalledWith("get_cn_active_workflows");
  });

  it("keeps a stopped chapter awaiting rotation verification visible to the companion", async () => {
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_cn_active_workflows"
      ? { chapterClear: { stage: "stopped", bondRotation: { needsVerification: true } } }
      : null);
    renderHome({ server: "CN" });
    const companion = within(screen.getByRole("region", { name: "工坊伴侣" }));
    expect(await companion.findByText("待确认")).toBeVisible();
  });

  it.each(["completed", "stopped"])("discards stale confirmation flags for a %s chapter queue", async stage => {
    vi.mocked(invoke).mockImplementation(async cmd => {
      if (cmd === "get_cn_active_workflows") return {
        chapterClear: { stage, awaitingManualConfirmation: true, needsUserConfirmation: true },
      };
      return null;
    });
    renderHome({ server: "CN" });
    const companion = within(screen.getByRole("region", { name: "工坊伴侣" }));
    expect(await companion.findByText("空闲中")).toBeVisible();
    expect(companion.queryByText("待确认")).not.toBeInTheDocument();
  });

  it("keeps the guide available for retry when the profile write fails", async () => {
    const user = userEvent.setup();
    renderHome();
    const collapse = screen.getByRole("button", { name: "收起新手引导" });
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "set_home_onboarding_dismissed") throw new Error("写入失败");
      return original(cmd, args);
    });
    await user.click(collapse);
    expect(await screen.findByText("保存新手引导设置失败，请重试。")).toBeVisible();
    expect(collapse).toBeEnabled();
    vi.mocked(invoke).mockImplementation(original);
    await user.click(collapse);
    expect(screen.getByRole("button", { name: "展开新手引导" })).toBeEnabled();
    expect(screen.queryByText("保存新手引导设置失败，请重试。")).not.toBeInTheDocument();
  });

  it("remembers the collapsed guide and lets the user reopen it", async () => {
    const user = userEvent.setup();
    renderHome();
    expect(screen.queryByLabelText("已完成")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "收起新手引导" }));
    expect(invoke).toHaveBeenCalledWith("set_home_onboarding_dismissed", { value: true });
    cleanup();
    renderHome();
    const expand = await screen.findByRole("button", { name: "展开新手引导" });
    expect(invoke).toHaveBeenCalledWith("get_home_onboarding_dismissed");
    expect(screen.queryByText("连接模拟器")).not.toBeInTheDocument();
    await user.click(expand);
    expect(invoke).toHaveBeenCalledWith("set_home_onboarding_dismissed", { value: false });
    expect(screen.getByText("连接模拟器")).toBeVisible();
  });

  it("routes the CN quick launches, account sync and the full workshop tool row", async () => {
    const onOpenChaldea = vi.fn();
    const onOpenQuestGuide = vi.fn();
    const onOpenBondCalculator = vi.fn();
    const onOpenScheduler = vi.fn();
    const onOpenTeam = vi.fn();
    const user = userEvent.setup();
    renderHome({
      server: "CN", teamName: "周回", onOpenTeam, onOpenScheduler,
      onNavigateEnhancement: vi.fn(), onOpenInterlude: vi.fn(), onNavigateBond: vi.fn(),
      onOpenEmberQuests: vi.fn(), onOpenChaldea, onOpenQuestGuide, onOpenBondCalculator,
    });
    const quick = within(screen.getByRole("navigation", { name: "快捷启动" })).getAllByRole("button");
    expect(quick.map(button => button.getAttribute("aria-label"))).toEqual(["编队出击", "自动排程", "国服关卡资料与种火", "星之年鉴"]);
    expect(quick[0]).toHaveTextContent("周回");
    for (const button of quick.slice(0, 3)) await user.click(button);
    expect(onOpenTeam).toHaveBeenCalledOnce();
    expect(onOpenScheduler).toHaveBeenCalledOnce();
    expect(onOpenQuestGuide).toHaveBeenCalledOnce();
    await user.click(screen.getByRole("button", { name: "同步迦勒底账本 →" }));
    expect(onOpenChaldea).toHaveBeenCalledOnce();
    const tools = within(screen.getByRole("region", { name: "更多工坊工具" }));
    expect(tools.getAllByRole("button").map(button => button.textContent)).toEqual([
      "种火规划", "礼装强化", "友情点召唤", "奖池抽取", "强化任务", "幕间物语", "从者强化", "梦火", "羁绊计算", "数据抓取",
    ]);
    await user.click(tools.getByRole("button", { name: "羁绊计算" }));
    expect(onOpenBondCalculator).toHaveBeenCalledOnce();
    await user.click(tools.getByRole("button", { name: "种火规划" }));
    expect(await screen.findByRole("dialog", { name: "种火规划" })).toBeVisible();
  });

  it("routes non-CN launches and each standalone tool directly", async () => {
    const actions = {
      onOpenTeam: vi.fn(), onOpenCraftEssenceEnhancement: vi.fn(), onOpenRankUpQuest: vi.fn(),
      onOpenSummon: vi.fn(), onOpenPacketCapture: vi.fn(), onOpenLotteryDraw: vi.fn(), onOpenChaldea: vi.fn(),
    };
    renderHome(actions);
    const user = userEvent.setup();
    for (const name of ["编队出击", "礼装强化", "强化任务", "友情点召唤", "数据抓取", "奖池抽取", "迦勒底同步"]) {
      await user.click(screen.getByRole("button", { name }));
    }
    for (const handler of Object.values(actions)) expect(handler).toHaveBeenCalledOnce();
  });

  it.each(["JP", "CN"] as const)("keeps disabled features hidden on %s", server => {
    renderHome({ server, showSummon: false, showEnhancement: false, showRankUpQuest: false });
    for (const name of ["礼装强化", "友情点召唤", "强化任务"]) {
      expect(screen.queryByRole("button", { name })).not.toBeInTheDocument();
    }
    expect(screen.getByRole("button", { name: "奖池抽取" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "编队出击" })).toBeEnabled();
  });

  it("provides a keyboard-accessible portrait picker even without the companion", async () => {
    renderHome({ showWorkshopCompanion: false });
    const button = screen.getByRole("button", { name: "更换御主立绘" });
    button.focus();
    await userEvent.setup().keyboard("{Enter}");
    expect(screen.getByRole("dialog", { name: "更换御主立绘" })).toBeVisible();
  });

  it("opens the resource figure picker on right click and saves a separate selection", async () => {
    const onSelectFigure = renderHome();
    const figure = screen.getByRole("img", { name: "御主 470" });
    await userEvent.setup().click(figure);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    fireEvent.contextMenu(figure);
    expect(screen.getByText("只更换主页立绘，不影响队伍的御主礼装。")).toBeInTheDocument();
    await userEvent.setup().click(screen.getByRole("button", { name: "御主 20" }));
    await waitFor(() => expect(onSelectFigure).toHaveBeenCalledWith(20));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("ignores right clicks on transparent parts of the figure image", () => {
    const getContext = vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      drawImage: vi.fn(),
      getImageData: () => ({
        width: 2,
        height: 2,
        data: new Uint8ClampedArray([0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
      }),
    } as unknown as CanvasRenderingContext2D);
    try {
      renderHome();
      const figure = screen.getByRole("img", { name: "御主 470" });
      Object.defineProperties(figure, {
        naturalWidth: { value: 2 },
        naturalHeight: { value: 2 },
      });
      vi.spyOn(figure, "getBoundingClientRect").mockReturnValue({
        left: 0, top: 0, width: 20, height: 20,
      } as DOMRect);
      fireEvent.load(figure);
      expect(figure).toHaveStyle({ clipPath: "inset(0% 50% 50% 0%)" });
      // 透明留白只影响右键命中区域，不能额外移动 Figma 定位的图片。
      expect(figure.style.transform).toBe("");

      fireEvent.contextMenu(figure, { clientX: 15, clientY: 5 });
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
      fireEvent.contextMenu(figure, { clientX: 5, clientY: 5 });
      expect(screen.getByRole("dialog", { name: "更换御主立绘" })).toBeInTheDocument();
    } finally {
      getContext.mockRestore();
    }
  });

  it("uses the current display gender and keeps navigation available without assets", () => {
    renderHome({ mysticCodes: [], gender: "male" });
    expect(screen.getByText("未找到御主立绘，请更新资源包")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "编队出击" })).toBeEnabled();
  });

  it("shows the matching male figure when the display gender is male", () => {
    renderHome({ gender: "male" });
    expect(screen.getByRole("img", { name: "御主 470" })).toHaveAttribute(
      "src",
      expect.stringContaining("master-figure-male.png"),
    );
  });
});
