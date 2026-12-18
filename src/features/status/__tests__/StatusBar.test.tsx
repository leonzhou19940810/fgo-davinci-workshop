import { beforeEach,describe,expect,it,vi } from "vitest";

import { act,screen,waitFor } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen } from "@tauri-apps/api/event";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { StatusBar } from "../StatusBar";







import type { AdbResetListener } from "./helpers/StatusBarFixtures";

describe("StatusBar", () => {

  beforeEach(() => {
    // Reset the listen mock back to the default no-op subscription each
    // test rebuilds — otherwise a captured handler from one test would
    // bleed into the next.
    vi.mocked(listen).mockImplementation(async () => () => {});
  });


  it.each([
    ["selected_offline", "原设备离线 · 点击切换"],
    ["multiple_devices", "检测到 2 台设备 · 点击选择"],
    ["ldplayer_adb_disabled", "雷电需开启 ADB"],
  ])("opens the device dialog for %s with recovery controls", async (issue, label) => {
    vi.mocked(invoke).mockImplementation(async cmd => {
      if (cmd === "check_adb") return { connected: false, deviceName: null, issue, availableCount: 2, hint: "开启本地连接" };
      if (cmd === "refresh_adb_devices_with_previews") return [
        { serial: "emulator-5554", emulatorKind: "ldplayer", emulatorLabel: "雷电 · 实例 0", selected: false, previewPath: "" },
      ];
      if (cmd === "get_server") return "CN";
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);
    await user.click(await screen.findByRole("button", { name: label }));
    expect(await screen.findByText("雷电 · 实例 0")).toBeInTheDocument();
    expect(screen.getByText("开启本地连接")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "清除设备选择" }));
    expect(invoke).toHaveBeenCalledWith("clear_selected_adb_device");
    await user.click(screen.getByRole("button", { name: "重启 ADB 服务" }));
    expect(invoke).toHaveBeenCalledWith("restart_adb_server");
  });

  it.each(["failure", "timeout"])("keeps one ADB poll in flight and resumes after %s", async (outcome) => {
    vi.useFakeTimers();
    let rejectQuery: (reason: Error) => void = () => {};
    let resolveQuery: (value: unknown) => void = () => {};
    let polls = 0;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") {
        polls += 1;
        return new Promise((resolve, reject) => {
          resolveQuery = resolve;
          rejectQuery = reject;
        });
      }
      return null;
    });
    const view = renderWithTheme(<StatusBar />);
    try {
      await act(async () => { await vi.advanceTimersByTimeAsync(9000); });
      expect(polls).toBe(1);
      await act(async () => {
        if (outcome === "timeout") {
          // The backend kills a timed-out ADB process and reports disconnected.
          resolveQuery({ connected: false, deviceName: null });
        } else {
          rejectQuery(new Error("ADB query failed"));
        }
      });
      await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
      expect(polls).toBe(2);
      await act(async () => {
        resolveQuery({ connected: true, deviceName: "emulator-5554" });
      });
      expect(screen.getByRole("button", { name: "游戏已连接" })).toBeInTheDocument();
      await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
      expect(polls).toBe(3);
      await act(async () => { resolveQuery({ connected: false, deviceName: null }); });
    } finally {
      view.unmount();
      vi.useRealTimers();
    }
  });


  it("preserves the last device status while an update pauses ADB polling", async () => {
    vi.useFakeTimers();
    const poll = vi.fn()
      .mockResolvedValueOnce({ connected: true, deviceName: "emulator-5554" })
      .mockResolvedValueOnce(null)
      .mockResolvedValue({ connected: false, deviceName: null });
    vi.mocked(invoke).mockImplementation(async (command: string) => {
      if (command === "get_server") return "JP";
      if (command === "check_adb") return poll();
      return null;
    });
    const view = renderWithTheme(<StatusBar />);

    try {
      await act(async () => { await vi.advanceTimersByTimeAsync(0); });
      expect(screen.getByRole("button", { name: "游戏已连接" })).toBeVisible();
      await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
      expect(poll).toHaveBeenCalledTimes(2);
      expect(screen.getByRole("button", { name: "游戏已连接" })).toBeVisible();
      await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
      expect(screen.getByRole("button", { name: "游戏未连接" })).toBeVisible();
    } finally {
      view.unmount();
      vi.useRealTimers();
    }
  });


  it("shows the server as a separate button to the left of the connection status", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "CN";
      if (cmd === "get_use_bluestack") return false;
      if (cmd === "check_adb")
        return { connected: true, deviceName: "127.0.0.1:5555" };
      return null;
    });

    const { container } = renderWithTheme(<StatusBar />);

    const connectionButton = await screen.findByRole("button", { name: "游戏已连接" });
    const serverButton = await screen.findByRole("button", { name: "国服" });
    expect(
      serverButton.compareDocumentPosition(connectionButton) & Node.DOCUMENT_POSITION_FOLLOWING
    ).toBeTruthy();
    expect(container.querySelector(".status-server-btn svg")).toBeNull();
  });


  it("logs recovery for the saved remote device and allows retry after failed verification", async () => {
    const serial = "android.local:5565";
    const failure = `ADB 连接未恢复：${serial}。请在设备上允许 ADB 调试后重试`;
    const success = `ADB 连接已恢复：${serial}`;
    let reportStep: AdbResetListener | undefined;
    vi.mocked(listen).mockImplementation(async (event, cb) => {
      if (event === "adb-reset-status") reportStep = cb as AdbResetListener;
      return () => {};
    });
    const reset = vi.fn()
      .mockResolvedValueOnce({ serial, ok: false, message: failure })
      .mockResolvedValueOnce({ serial, ok: true, message: success });
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "reset_adb_connection") {
        reportStep?.({
          event: "adb-reset-status",
          id: 1,
          payload: `正在重置 ADB 连接：${serial}`,
        });
        return reset();
      }
      return null;
    });
    const onLogEntry = vi.fn();
    const onOpenChange = vi.fn();
    const user = userEvent.setup();
    renderWithTheme(
      <StatusBar onLogEntry={onLogEntry} onOperationLogOpenChange={onOpenChange} />,
    );

    await user.click(await screen.findByRole("button", { name: /游戏未连接/ }));
    const resetButton = screen.getByRole("button", { name: "重置 ADB" });
    await user.click(resetButton);

    expect(invoke).toHaveBeenCalledWith("reset_adb_connection");
    expect(onOpenChange).toHaveBeenCalledWith(true);
    expect(onLogEntry).toHaveBeenCalledWith(`正在重置 ADB 连接：${serial}`);
    expect(onLogEntry).toHaveBeenCalledWith(failure);
    expect(onLogEntry).not.toHaveBeenCalledWith(success);
    expect(resetButton).toBeEnabled();

    await user.click(resetButton);
    expect(onLogEntry).toHaveBeenCalledWith(success);
    expect(reset).toHaveBeenCalledTimes(2);
  });

  it("keeps the connected device and allows retry when the target device is busy", async () => {
    const serial = "127.0.0.1:5555";
    const busy = "设备正在被其他账号使用";
    const reset = vi.fn()
      .mockRejectedValueOnce(busy)
      .mockResolvedValueOnce({ serial, ok: true, message: `ADB 连接已恢复：${serial}` });
    vi.mocked(invoke).mockImplementation(async (command: string) => {
      if (command === "get_server") return "JP";
      if (command === "check_adb") return { connected: true, deviceName: serial };
      if (command === "reset_adb_connection") return reset();
      return null;
    });
    const onLogEntry = vi.fn();
    const user = userEvent.setup();
    renderWithTheme(<StatusBar onLogEntry={onLogEntry} />);

    await user.click(await screen.findByRole("button", { name: /游戏已连接/ }));
    const resetButton = screen.getByRole("button", { name: "重置 ADB" });
    await user.click(resetButton);

    expect(onLogEntry).toHaveBeenCalledWith(`ADB 连接重置失败：${busy}`);
    expect(screen.getByRole("button", { name: /游戏已连接/ })).toBeVisible();
    expect(screen.getByText(serial)).toBeVisible();
    expect(resetButton).toBeEnabled();

    await user.click(resetButton);
    expect(reset).toHaveBeenCalledTimes(2);
  });

  it("logs a late reset result for its original device after selecting another device", async () => {
    const original = "android.local:5565";
    const local = "emulator-5554";
    const message = `ADB 连接已恢复：${original}`;
    let finishReset: (value: unknown) => void = () => {};
    const poll = vi.fn(() => ({ connected: true, deviceName: original }));
    vi.mocked(invoke).mockImplementation(async (command: string) => {
      if (command === "get_server") return "JP";
      if (command === "check_adb") return poll();
      if (command === "reset_adb_connection") {
        return new Promise((resolve) => { finishReset = resolve; });
      }
      if (command === "refresh_adb_devices_with_previews") {
        return [{ serial: local, description: "", previewPath: "/tmp/emulator.png", selected: false }];
      }
      if (command === "select_adb_device") return { connected: true, deviceName: local };
      return null;
    });
    const onLogEntry = vi.fn();
    const user = userEvent.setup();
    renderWithTheme(<StatusBar onLogEntry={onLogEntry} />);

    await user.click(await screen.findByRole("button", { name: /游戏已连接/ }));
    await user.click(screen.getByRole("button", { name: "重置 ADB" }));
    expect(screen.getByRole("button", { name: "重置中…" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "选择设备" }));
    await user.click(await screen.findByRole("button", { name: new RegExp(local) }));

    const pollsBeforeCompletion = poll.mock.calls.length;
    await act(async () => finishReset({ serial: original, ok: true, message }));
    expect(onLogEntry).toHaveBeenCalledWith(message);
    expect(poll).toHaveBeenCalledTimes(pollsBeforeCompletion);
    if (!screen.queryByText(local)) {
      await user.click(screen.getByRole("button", { name: /游戏已连接/ }));
    }
    expect(screen.getByText(local)).toBeVisible();
    expect(screen.getByRole("button", { name: "重置 ADB" })).toBeEnabled();
  });

  it("opens the device selection dialog with a loading state before showing previews", async () => {
    let resolveDevices: (value: unknown) => void = () => {};
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "refresh_adb_devices_with_previews") {
        return new Promise((resolve) => {
          resolveDevices = resolve;
        });
      }
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);

    await user.click(screen.getByRole("button", { name: /游戏未连接/ }));
    await user.click(screen.getByRole("button", { name: "选择设备" }));

    expect(screen.getByText("正在读取现有 ADB 设备…")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("refresh_adb_devices_with_previews");

    act(() => {
      resolveDevices([
        {
          serial: "127.0.0.1:5555",
          description: "product:bluestacks",
          previewPath: "/tmp/device.png",
          blackScreen: true,
          selected: true,
          selectedMumu: true,
        },
      ]);
    });

    expect(await screen.findByText("127.0.0.1:5555")).toBeInTheDocument();
    expect(screen.getByText("已自动选择：127.0.0.1:5555")).toBeInTheDocument();
    expect(screen.getByText(/这张截图为纯黑.*息屏或游戏尚未启动/)).toBeVisible();
    expect(screen.getByText("所选 MuMu 设备")).toBeInTheDocument();
  });

  it("labels only the device with a black thumbnail", async () => {
    vi.mocked(invoke).mockImplementation(async cmd => {
      if (cmd === "get_server") return "CN";
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "refresh_adb_devices_with_previews") return [
        { serial: "dark-01", blackScreen: true }, { serial: "normal-02", blackScreen: false },
      ];
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);
    await user.click(screen.getByRole("button", { name: /游戏未连接/ }));
    await user.click(screen.getByRole("button", { name: "选择设备" }));
    expect(await screen.findByRole("button", { name: /dark-01/ })).toHaveTextContent("本次截图为纯黑");
    expect(screen.getByRole("button", { name: /normal-02/ })).not.toHaveTextContent("纯黑");
  });

  it("selects an adb device without letting an older poll overwrite its status", async () => {
    let resolvePoll: (value: unknown) => void = () => {};
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") {
        return new Promise((resolve) => { resolvePoll = resolve; });
      }
      if (cmd === "refresh_adb_devices_with_previews") {
        return [
          {
            serial: "emulator-5554",
            description: "model:Pixel",
            previewPath: "/tmp/emulator.png",
            selected: false,
            selectedMumu: false,
          },
        ];
      }
      if (cmd === "select_adb_device") {
        const serial = typeof args === "object" && args != null && "serial" in args
          ? (args as { serial: string }).serial
          : null;
        return { connected: true, deviceName: serial };
      }
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);

    await user.click(screen.getByRole("button", { name: /游戏未连接/ }));
    await user.click(screen.getByRole("button", { name: "选择设备" }));
    await user.click(await screen.findByRole("button", { name: /emulator-5554/ }));
    expect(screen.queryByText("所选 MuMu 设备")).not.toBeInTheDocument();

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("select_adb_device", { serial: "emulator-5554" });
    });
    expect(await screen.findByText("游戏已连接")).toBeInTheDocument();
    await act(async () => { resolvePoll({ connected: false, deviceName: null }); });
    expect(screen.getByRole("button", { name: "游戏已连接" })).toBeInTheDocument();
  });


  it("shows an empty adb device state with a rescan action", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "refresh_adb_devices_with_previews") return [];
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);

    await user.click(screen.getByRole("button", { name: /游戏未连接/ }));
    await user.click(screen.getByRole("button", { name: "选择设备" }));

    expect(await screen.findByText("未检测到可用 ADB 设备")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "重新扫描" }).length).toBeGreaterThan(0);
  });

  it("rescans an empty list without running a connection check", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "refresh_adb_devices_with_previews") return [];
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);

    await user.click(screen.getByRole("button", { name: /游戏未连接/ }));
    await user.click(screen.getByRole("button", { name: "选择设备" }));
    await screen.findByText("未检测到可用 ADB 设备");

    const scanCalls = () => vi.mocked(invoke).mock.calls
      .filter(([command]) => command === "refresh_adb_devices_with_previews");
    const pollCount = vi.mocked(invoke).mock.calls
      .filter(([command]) => command === "check_adb").length;
    expect(scanCalls()).toEqual([["refresh_adb_devices_with_previews"]]);

    await user.click(screen.getAllByRole("button", { name: "重新扫描" })[0]);

    await screen.findByText("未检测到可用 ADB 设备");
    expect(scanCalls()).toEqual([
      ["refresh_adb_devices_with_previews"],
      ["refresh_adb_devices_with_previews"],
    ]);
    expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "check_adb"))
      .toHaveLength(pollCount);
  });


  it.each(["127.0.0.1", "192.168.1.42"])("adds %s with a custom port and displays the connected device", async (host) => {
    const serial = `${host}:5565`;
    let added = false;
    vi.mocked(invoke).mockImplementation(async (cmd: string, args) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "connect_adb_device") {
        expect(args).toEqual({ host, port: "5565" });
        added = true;
        return serial;
      }
      if (cmd === "refresh_adb_devices_with_previews") {
        if (!added) return [];
        expect(args).toBeUndefined();
        return [{ serial, description: "", previewPath: "/tmp/adb-preview.png", selected: false }];
      }
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);

    await user.click(screen.getByRole("button", { name: /游戏未连接/ }));
    await user.click(screen.getByRole("button", { name: "选择设备" }));
    await screen.findByText("未检测到可用 ADB 设备");
    await user.click(screen.getByRole("button", { name: "手动添加" }));

    const addressInput = await screen.findByRole("textbox", { name: "地址" });
    expect(addressInput).toHaveValue("127.0.0.1");
    if (host !== "127.0.0.1") {
      await user.clear(addressInput);
      await user.type(addressInput, host);
    }
    const portInput = screen.getByRole("textbox", { name: "端口" });
    expect(portInput).toHaveValue("5555");
    await user.clear(portInput);
    await user.type(portInput, "5565");
    await user.click(screen.getByRole("button", { name: "添加" }));

    expect(await screen.findByRole("button", { name: new RegExp(serial) })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "手动添加 ADB 设备" })).not.toBeInTheDocument();
  });


  it("shows a manual ADB connection error and allows retrying", async () => {
    const serial = "127.0.0.1:5555";
    let attempts = 0;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "connect_adb_device") {
        attempts += 1;
        if (attempts === 1) throw new Error("Connection refused");
        return serial;
      }
      if (cmd === "refresh_adb_devices_with_previews") {
        return attempts < 2 ? [] : [{ serial, description: "", previewPath: "/tmp/adb-preview.png", selected: false }];
      }
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);

    await user.click(screen.getByRole("button", { name: /游戏未连接/ }));
    await user.click(screen.getByRole("button", { name: "选择设备" }));
    await user.click(await screen.findByRole("button", { name: "手动添加" }));
    await user.click(screen.getByRole("button", { name: "添加" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Connection refused");
    expect(screen.getByRole("textbox", { name: "端口" })).toHaveValue("5555");
    await user.click(screen.getByRole("button", { name: "添加" }));
    expect(await screen.findByRole("button", { name: /127\.0\.0\.1:5555/ })).toBeInTheDocument();
  });


  it("keeps the device chooser closed after a dismissed connection succeeds", async () => {
    let resolveConnection: (serial: string) => void = () => {};
    const connection = new Promise<string>((resolve) => { resolveConnection = resolve; });
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_server") return "JP";
      if (cmd === "check_adb") return { connected: false, deviceName: null };
      if (cmd === "connect_adb_device") return connection;
      if (cmd === "refresh_adb_devices_with_previews") return [];
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<StatusBar />);

    await user.click(screen.getByRole("button", { name: /游戏未连接/ }));
    await user.click(screen.getByRole("button", { name: "选择设备" }));
    await user.click(await screen.findByRole("button", { name: "手动添加" }));
    await user.click(screen.getByRole("button", { name: "添加" }));
    await user.click(screen.getByRole("button", { name: "关闭" }));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "选择 ADB 设备" })).not.toBeInTheDocument();

    await act(async () => { resolveConnection("127.0.0.1:5555"); });
    expect(screen.queryByRole("dialog", { name: "选择 ADB 设备" })).not.toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "手动添加 ADB 设备" })).not.toBeInTheDocument();
  });
});
