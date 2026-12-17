import { beforeEach,describe,expect,it,vi } from "vitest";

import { act,screen,waitFor } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen,type Event } from "@tauri-apps/api/event";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { StatusBar } from "../StatusBar";



import { captureAutomationListener } from "./helpers/StatusBarFixtures";

import type { AutomationListener } from "./helpers/StatusBarFixtures";

import type { AutomationPayload } from "./helpers/StatusBarFixtures";



describe("StatusBar", () => {

  beforeEach(() => {
    // Reset the listen mock back to the default no-op subscription each
    // test rebuilds — otherwise a captured handler from one test would
    // bleed into the next.
    vi.mocked(listen).mockImplementation(async () => () => {});
  });


  it("refreshes navigation when the backend identifies a single server", async () => {
    let change: ((event: Event<string>) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (name, handler) => {
      if (name === "server-changed") change = handler as typeof change;
      return () => {};
    });
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "get_server" ? "JP" : null);
    const onServerChange = vi.fn();
    renderWithTheme(<StatusBar onServerChange={onServerChange} />);
    await waitFor(() => expect(onServerChange).toHaveBeenCalledWith("JP"));
    act(() => change?.({ event: "server-changed", id: 1, payload: "CN" }));
    expect(screen.getByRole("button", { name: "国服" })).toBeVisible();
    expect(onServerChange).toHaveBeenLastCalledWith("CN");
    act(() => change?.({ event: "server-changed", id: 2, payload: "CN" }));
    expect(onServerChange.mock.calls).toEqual([["JP"], ["CN"]]);
  });

  it("hydrates the server button from get_server on mount", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "CN";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb")
        return { connected: false, deviceName: null };
      return null;
    });
    renderWithTheme(<StatusBar />);

    expect(await screen.findByRole("button", { name: "国服" })).toBeInTheDocument();
  });


  it("shows an empty run-status panel and closes it", async () => {
    const onOpenChange = vi.fn();
    const user = userEvent.setup();
    renderWithTheme(
      <StatusBar
        battleRunStatusOpen
        onBattleRunStatusOpenChange={onOpenChange}
      />
    );

    expect(screen.getByText("尚无运行记录")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "关闭运行状态" }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });


  it("renders completed runs, frozen duration, estimate and non-zero recovery items", () => {
    renderWithTheme(
      <StatusBar
        battleRunStatusOpen
        battleRunStatus={{
          phase: "finished",
          startedAtMs: 0,
          endedAtMs: 6_800_000,
          lastCompletedAtMs: 6_800_000,
          completedRuns: 30,
          maxRuns: 30,
          apRecoveryUsage: {
            gold: 1,
            silver: 2,
            bronze: 0,
            copper: 0,
            rainbow: 0,
          },
        }}
      />
    );

    expect(screen.getByText("30 次 / 30 次")).toBeInTheDocument();
    expect(screen.getByText("1 小时 53 分钟 20 秒")).toBeInTheDocument();
    expect(screen.getByText("已完成")).toBeInTheDocument();
    expect(screen.getByAltText("黄金果实")).toBeInTheDocument();
    expect(screen.getByAltText("白银果实")).toBeInTheDocument();
    expect(screen.queryByAltText("青铜果实")).not.toBeInTheDocument();
    expect(screen.getByText("× 1")).toBeInTheDocument();
    expect(screen.getByText("× 2")).toBeInTheDocument();
    expect(screen.getByText("运行状态（30/30 次）")).toBeInTheDocument();
  });


  it("shows persisted daily battle totals as compact rows", () => {
    renderWithTheme(
      <StatusBar
        battleRunStatusOpen
        battleDailyStatistics={{
          dayStartMs: 0,
          calculatedAtMs: 20_000,
          completedRuns: 15,
          durationMs: 6_800_000,
          apRecoveryUsage: {
            gold: 1,
            silver: 0,
            bronze: 0,
            copper: 2,
            rainbow: 0,
          },
        }}
      />,
    );

    expect(screen.getByText("今日运行：")).toBeInTheDocument();
    expect(screen.getByText("15 次")).toBeInTheDocument();
    expect(screen.getByText("今日时间：")).toBeInTheDocument();
    expect(screen.getByText("1 小时 53 分钟 20 秒")).toBeInTheDocument();
    expect(screen.getByText("今日道具：")).toBeInTheDocument();
    expect(screen.getByAltText("黄金果实")).toBeInTheDocument();
    expect(screen.getByAltText("赤铜果实")).toBeInTheDocument();
  });


  it("displays the confirmed server and keeps it on backend rejection", async () => {
    // The first switch succeeds; the second rejection must not notify pages.
    let setServerCallCount = 0;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb")
        return { connected: false, deviceName: null };
      if (cmd === "set_server") {
        setServerCallCount += 1;
        if (setServerCallCount === 2) {
          throw new Error("runner is busy");
        }
        return null;
      }
      return null;
    });

    // Silence the deliberate console.error from the rejection branch so
    // it doesn't pollute the test output.
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});

    const user = userEvent.setup();
    const onServerChange = vi.fn();
    renderWithTheme(<StatusBar onServerChange={onServerChange} />);
    const serverButton = await screen.findByRole("button", { name: "日服" });
    await waitFor(() => expect(onServerChange).toHaveBeenCalledWith("JP"));
    await user.click(serverButton);
    await user.click(await screen.findByRole("menuitemradio", { name: "台服" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_server", { value: "TW" });
    });
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "台服" })).toBeInTheDocument();
    });
    expect(onServerChange.mock.calls).toEqual([["JP"], ["TW"]]);

    // The backend rejects the second change, so pages keep the confirmed server.
    await user.click(screen.getByRole("button", { name: "台服" }));
    await user.click(await screen.findByRole("menuitemradio", { name: "日服" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_server", { value: "JP" });
    });
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "台服" })).toBeInTheDocument();
    });
    expect(errSpy).toHaveBeenCalled();
    expect(onServerChange.mock.calls).toEqual([["JP"], ["TW"]]);
    errSpy.mockRestore();
  });


  it("disables the server button while the runner is Running", async () => {
    const automation = captureAutomationListener();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb")
        return { connected: false, deviceName: null };
      return null;
    });

    renderWithTheme(<StatusBar />);

    const trigger = await screen.findByRole("button", { name: "日服" });
    expect(trigger).not.toBeDisabled();

    // Simulate the runner transitioning into running — the lock kicks
    // in immediately because the listener fires in the same tick.
    automation.trigger("running");
    await waitFor(() => {
      expect(trigger).toBeDisabled();
    });

    // And the lock releases the moment a terminal state arrives.
    automation.trigger("idle");
    await waitFor(() => {
      expect(trigger).not.toBeDisabled();
    });
  });


  it("also disables the server button while enhancement automation is running", async () => {
    const enhancement = captureAutomationListener("enhancement-automation-status");
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      return null;
    });

    renderWithTheme(<StatusBar />);

    const trigger = await screen.findByRole("button", { name: "日服" });
    expect(trigger).not.toBeDisabled();

    enhancement.trigger("running");
    await waitFor(() => {
      expect(trigger).toBeDisabled();
    });

    enhancement.trigger("finished");
    await waitFor(() => {
      expect(trigger).not.toBeDisabled();
    });
  });


  it("locks the server button for CE enhancement and friend point summon", async () => {
    const listeners = new Map<string, AutomationListener>();
    vi.mocked(listen).mockImplementation(async (event, callback) => {
      if (
        event === "craft-essence-enhancement-automation-status" ||
        event === "friend-point-summon-automation-status"
      ) {
        listeners.set(event, callback as AutomationListener);
      }
      return () => {};
    });
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "CN";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      return null;
    });

    renderWithTheme(<StatusBar />);
    const trigger = await screen.findByRole("button", { name: "国服" });

    for (const event of [
      "craft-essence-enhancement-automation-status",
      "friend-point-summon-automation-status",
    ]) {
      act(() => {
        listeners.get(event)?.({
          event,
          id: 0,
          payload: { status: "running" },
        } as Event<AutomationPayload>);
      });
      await waitFor(() => expect(trigger).toBeDisabled());

      act(() => {
        listeners.get(event)?.({
          event,
          id: 1,
          payload: { status: "finished" },
        } as Event<AutomationPayload>);
      });
      await waitFor(() => expect(trigger).not.toBeDisabled());
    }
  });


  it("cycles theme preference through light, dark, and system", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      return null;
    });
    const onThemeChange = vi.fn();
    const user = userEvent.setup();
    const { rerender } = renderWithTheme(
      <StatusBar theme="light" themePreference="light" onThemeChange={onThemeChange} />
    );

    await user.click(
      screen.getByRole("button", { name: "切换主题模式，当前浅色" })
    );

    expect(onThemeChange).toHaveBeenLastCalledWith("dark");

    rerender(
      <StatusBar theme="dark" themePreference="dark" onThemeChange={onThemeChange} />
    );
    await user.click(
      screen.getByRole("button", { name: "切换主题模式，当前深色" })
    );

    expect(onThemeChange).toHaveBeenLastCalledWith("system");

    rerender(
      <StatusBar theme="dark" themePreference="system" onThemeChange={onThemeChange} />
    );
    await user.click(
      screen.getByRole("button", { name: "切换主题模式，当前跟随系统" })
    );

    expect(onThemeChange).toHaveBeenLastCalledWith("light");
  });


  it("opens a popover from the left status bar group and exposes settings inside it", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      return null;
    });
    const onOpenSettings = vi.fn();
    const user = userEvent.setup();

    renderWithTheme(<StatusBar onOpenSettings={onOpenSettings} />);

    expect(screen.queryByRole("button", { name: "设置" })).not.toBeInTheDocument();
    const trigger = screen.getByRole("button", { name: "管理账号配置" });
    expect(trigger.parentElement).toContainElement(screen.getByRole("button", { name: "操作日志" }));
    await user.click(trigger);
    expect(screen.getByRole("dialog", { name: "账号配置" })).toBeVisible();
    expect(onOpenSettings).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "设置" }));

    expect(onOpenSettings).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog", { name: "账号配置" })).not.toBeInTheDocument();
  });


  it("hides debug-level entries by default and reveals them via the toggle", async () => {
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
          { time: "12:34:57", message: "调试诊断输出", level: "debug" },
        ]}
        operationLogOpen
      />
    );

    // Info entry is always visible; debug entry hidden by default.
    expect(screen.getByText("用户可见消息")).toBeInTheDocument();
    expect(screen.queryByText("调试诊断输出")).not.toBeInTheDocument();

    expect(screen.getByRole("button", { name: "操作日志" })).toBeInTheDocument();

    // Flip the toggle: the debug entry should now appear.
    await user.click(screen.getByRole("checkbox", { name: /显示调试/ }));
    expect(screen.getByText("调试诊断输出")).toBeInTheDocument();
  });
});
