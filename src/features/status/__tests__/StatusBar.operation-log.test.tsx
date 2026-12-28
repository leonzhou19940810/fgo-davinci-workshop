import { beforeEach,describe,expect,it,vi } from "vitest";

import { screen,waitFor } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen } from "@tauri-apps/api/event";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { StatusBar } from "../StatusBar";






import { LOG_SERVANTS } from "./helpers/StatusBarFixtures";


describe("StatusBar", () => {

  beforeEach(() => {
    // Reset the listen mock back to the default no-op subscription each
    // test rebuilds — otherwise a captured handler from one test would
    // bleed into the next.
    vi.mocked(listen).mockImplementation(async () => () => {});
  });


  it("keeps the run-status trigger styling aligned with the operation-log trigger", () => {
    renderWithTheme(<StatusBar />);

    expect(screen.getByRole("button", { name: "操作日志" })).toHaveClass("status-log-btn");
    expect(screen.getByRole("button", { name: "运行状态" })).toHaveClass("status-run-btn");
  });


  it("opens the author support dialog with maintainer QR codes and collapsible upstream QR codes", async () => {
    const user = userEvent.setup();
    renderWithTheme(<StatusBar onOpenDebug={() => {}} />);

    const supportButton = screen.getByRole("button", { name: "支持作者" });
    const debugButton = screen.getByRole("button", { name: "CV 调试" });
    expect(
      supportButton.compareDocumentPosition(debugButton) & Node.DOCUMENT_POSITION_FOLLOWING
    ).toBeTruthy();

    await user.click(supportButton);

    expect(screen.getByRole("dialog", { name: "支持作者" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "支持本分支维护者" })).toBeInTheDocument();
    expect(screen.getByText(/支持 达·芬奇工房 维护者/)).toBeInTheDocument();
    expect(screen.getByText("Leon")).toBeInTheDocument();
    expect(screen.getByAltText("微信支持分支维护者二维码")).toBeInTheDocument();
    expect(screen.getByAltText("支付宝支持分支维护者二维码")).toBeInTheDocument();

    expect(screen.getByRole("region", { name: "原作者支持与开源致谢" })).toBeInTheDocument();
    expect(screen.getByText(/Mash 仍在持续开发中/)).toBeInTheDocument();
    expect(screen.getByText("Mash · ZaiZheTingDun")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /上游开源仓库/ })).toBeInTheDocument();
    expect(screen.getByText("年度总结的统计思路参考了 Chaldea（AGPL-3.0），感谢 chaldea-center 开源。")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Chaldea 项目/ })).toBeInTheDocument();

    // Upstream QR codes stay collapsed by default until explicitly expanded.
    expect(screen.queryByAltText("微信支持作者二维码")).not.toBeInTheDocument();
    expect(screen.queryByAltText("支付宝支持作者二维码")).not.toBeInTheDocument();

    const toggleUpstreamButton = screen.getByRole("button", { name: /查看原作者收款码/ });
    expect(toggleUpstreamButton).toHaveAttribute("aria-expanded", "false");
    await user.click(toggleUpstreamButton);
    expect(screen.getByRole("button", { name: /收起原作者收款码/ })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByAltText("微信支持作者二维码")).toBeInTheDocument();
    expect(screen.getByAltText("支付宝支持作者二维码")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "关闭支持作者" }));
    expect(screen.queryByRole("dialog", { name: "支持作者" })).not.toBeInTheDocument();

    // Reopening resets upstream QR codes back to collapsed state.
    await user.click(supportButton);
    expect(screen.queryByAltText("微信支持作者二维码")).not.toBeInTheDocument();
  });


  it("opens and renders the shared operation log panel from the status bar", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      return null;
    });
    const onOpenChange = vi.fn();
    const user = userEvent.setup();
    renderWithTheme(
      <StatusBar
        operationLogs={[
          { time: "12:34:56", message: "队伍就绪，点击开始任务", level: "info" },
        ]}
        operationLogOpen
        onOperationLogOpenChange={onOpenChange}
      />
    );

    expect(screen.getByText("队伍就绪，点击开始任务")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "关闭操作日志" }));

    expect(onOpenChange).toHaveBeenCalledWith(false);
  });


  it("renders attack operation logs with compact servant faces and card colors", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "get_servant_face_path") {
        const { servantId } = args as { servantId: number };
        return `/tmp/face-${servantId}.png`;
      }
      return null;
    });

    const { container } = renderWithTheme(
      <StatusBar
        servants={LOG_SERVANTS}
        operationLogOpen
        operationLogs={[
          {
            time: "19:53:25",
            message: "指令卡候选从者: [284, 16, 309]",
            level: "info",
            attack: {
              frontServantIds: [284, 16, 309],
              candidateServantIds: [284, 16, 309],
            },
          },
          {
            time: "19:53:25",
            message: "指令卡: C1=q/S3:309 C2=b/S3:309 C3=a/S2:16",
            level: "info",
            attack: {
              frontServantIds: [284, 16, 309],
              commandCards: [
                { slot: 0, suit: "q", servantId: 309, isSupport: false, isStunned: false },
                { slot: 1, suit: "b", servantId: 309, isSupport: false, isStunned: true },
                { slot: 2, suit: "a", servantId: 16, isSupport: false, isStunned: false },
              ],
            },
          },
        ]}
      />
    );

    expect(screen.getByText("指令卡候选从者:")).toBeInTheDocument();
    expect(screen.getByLabelText("从者二八四")).toBeInTheDocument();
    expect(screen.getAllByLabelText("从者三零九")).toHaveLength(2);
    expect(screen.getByLabelText("无法行动：从者三零九")).toHaveClass(
      "operation-log-face--stunned"
    );
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("get_servant_face_path", {
        servantId: 309,
        faceId: 800309,
      });
    });
    expect(container.querySelector(".operation-log-suit-dot--q")).not.toBeNull();
    expect(container.querySelector(".operation-log-suit-dot--b")).not.toBeNull();
    expect(container.querySelector(".operation-log-suit-dot--a")).not.toBeNull();
  });


  it("renders servant skills, targets, and order changes with icons", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "get_servant_face_path") {
        const { servantId } = args as { servantId: number };
        return `/tmp/face-${servantId}.png`;
      }
      if (cmd === "get_skill_icon_paths") {
        return [
          { path: "/tmp/skill-1.png", name: "一技能" },
          { path: "/tmp/skill-2.png", name: "二技能" },
          { path: "/tmp/skill-3.png", name: "三技能" },
        ];
      }
      return null;
    });

    renderWithTheme(
      <StatusBar
        servants={LOG_SERVANTS}
        operationLogOpen
        operationLogs={[
          {
            time: "19:53:25",
            message: "从者技能: servant_3 使用 skill_2",
            level: "info",
            action: {
              kind: "servantSkill",
              servantId: 309,
              skillIndex: 1,
              targetServantId: 16,
            },
          },
          {
            time: "19:53:26",
            message: "Order Change 选择从者: servant_1 ↔ servant_4",
            level: "info",
            action: {
              kind: "orderChange",
              frontServantId: 284,
              backServantId: 309,
            },
          },
        ]}
      />
    );

    expect(screen.queryByText(/servant_3|skill_2/)).not.toBeInTheDocument();
    expect(screen.getByText("从者技能:")).toBeInTheDocument();
    expect(await screen.findByLabelText("二技能")).toBeInTheDocument();
    expect(screen.getByText("Order Change:")).toBeInTheDocument();
    expect(screen.getAllByLabelText("从者三零九")).toHaveLength(2);
    expect(screen.getByLabelText("从者十六")).toBeInTheDocument();
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("get_skill_icon_paths", {
        servantId: 309,
        variantKey: "309",
      });
    });
  });


  it("renders ready NPs with muted faces and highlights ready slots", () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "get_servant_face_path") return null;
      return null;
    });

    const { container } = renderWithTheme(
      <StatusBar
        servants={LOG_SERVANTS}
        operationLogOpen
        operationLogs={[
          {
            time: "19:57:35",
            message: "宝具就绪: NP3",
            level: "info",
            attack: {
              frontServantIds: [284, 16, 309],
              readyNpSlots: [2],
            },
          },
        ]}
      />
    );

    expect(screen.getByText("宝具就绪:")).toBeInTheDocument();
    expect(container.querySelectorAll(".operation-log-face--muted")).toHaveLength(2);
    expect(container.querySelectorAll(".operation-log-face--highlighted")).toHaveLength(1);
    expect(screen.getByLabelText("从者三零九")).toHaveClass("operation-log-face--highlighted");
  });


  it("renders selected NP and command-card picks with fallback faces", () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "get_servant_face_path") return null;
      return null;
    });

    const { container } = renderWithTheme(
      <StatusBar
        servants={LOG_SERVANTS}
        operationLogOpen
        operationLogs={[
          {
            time: "19:57:35",
            message: "1/3 选择 servant_3_np → NP3",
            level: "info",
            attack: {
              frontServantIds: [284, 16, 309],
              selectedPick: {
                step: 1,
                total: 3,
                fromPriority: "servant_3_np",
                kind: "np",
                slot: 2,
                servantId: 309,
              },
            },
          },
          {
            time: "19:57:35",
            message: "2/3 选择 servant_3_all → C3 (q/309)",
            level: "info",
            attack: {
              frontServantIds: [284, 16, 309],
              selectedPick: {
                step: 2,
                total: 3,
                fromPriority: "servant_3_all",
                kind: "card",
                slot: 2,
                suit: "q",
                servantId: 309,
              },
            },
          },
        ]}
      />
    );

    expect(screen.getAllByText(/选择/)).toHaveLength(2);
    expect(screen.queryByText(/servant_3_/)).not.toBeInTheDocument();
    expect(screen.getAllByText("宝具")).toHaveLength(2);
    expect(screen.getByText("任意卡")).toBeInTheDocument();
    expect(screen.getByText("指令卡三")).toBeInTheDocument();
    expect(container.querySelector(".operation-log-suit-dot--q")).not.toBeNull();
    expect(container.querySelectorAll(".operation-log-face")).toHaveLength(4);
  });


  it("shows local debug entries only after enabling debug logs in dev builds", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(
      <StatusBar
        operationLogs={[
          { time: "12:34:56", message: "用户可见消息", level: "info" },
          { time: "12:34:57", message: "本地滚动诊断", level: "localDebug" },
        ]}
        operationLogOpen
      />
    );

    expect(screen.getByText("用户可见消息")).toBeInTheDocument();
    expect(screen.queryByText("本地滚动诊断")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "操作日志" })).toBeInTheDocument();

    await user.click(screen.getByRole("checkbox", { name: /显示调试/ }));
    expect(screen.getByText("本地滚动诊断")).toBeInTheDocument();
  });


  it("shows the update action in the status bar when an update is available", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      return null;
    });
    const onInstallUpdate = vi.fn();
    const user = userEvent.setup();
    renderWithTheme(
      <StatusBar
        operationLogOpen
        availableUpdate={{
          version: "2.0.0", currentVersion: "1.0.0", canInstall: true, source: "updater",
          releaseUrl: "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/tag/v2.0.0",
        }}
        onInstallUpdate={onInstallUpdate}
      />
    );

    await user.click(screen.getByRole("button", { name: "更新" }));

    expect(onInstallUpdate).toHaveBeenCalledTimes(1);
  });
});
