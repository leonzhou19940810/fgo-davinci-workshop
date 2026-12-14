
import { act,fireEvent,screen,waitFor } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen,type Event } from "@tauri-apps/api/event";

import { openUrl } from "@tauri-apps/plugin-opener";

import { afterEach,beforeEach,describe,expect,it,vi } from "vitest";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { PacketCapturePage } from "../PacketCapturePage";


import type { CaptureConfiguration,CaptureRecord,PacketCaptureWorkspace } from "../../../types/packetCapture";

import { record } from "./helpers/PacketCapturePageFixtures";



vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));



const actions = vi.fn();


const reads = vi.fn();


const recordReads = vi.fn();


const savedRecords = new Map<string, CaptureRecord>();


let current: PacketCaptureWorkspace;


let exerciseClientRequests = false;


const idle = { phase: "idle" as const, serial: null, message: "", warnings: [], retryAfterMs: 1000, response: null };


const configured: CaptureConfiguration = { serial: "device", packageName: "com.bilibili.fatego", reqableVersion: "3.3.5", warnings: [], message: "环境配置完成，请点击开始按钮（设备重启后可能需要重新配置）" };


function showRecords(...records: CaptureRecord[]) {
  for (const record of records) savedRecords.set(record.entry.id, record);
  current.history = { records: records.map(r => r.entry), defaultRecordId: records[0]?.entry.id ?? null };
}


beforeEach(() => {
  exerciseClientRequests = false;
  vi.mocked(openUrl).mockReset().mockResolvedValue(undefined);
  current = { capture: idle, history: { records: [], defaultRecordId: null } };
  savedRecords.clear();
  recordReads.mockReset().mockImplementation(async (id: string) => savedRecords.get(id));
  actions.mockReset();
  vi.mocked(listen).mockReset().mockResolvedValue(() => {});
  reads.mockReset().mockImplementation(async () => current);
  vi.mocked(invoke).mockReset().mockImplementation((command, args) => {
    if (command === "get_packet_capture_apps" && !exerciseClientRequests) return Promise.reject("设备未连接");
    if (command === "get_packet_capture_authorization") return Promise.resolve(null);
    if (command === "get_packet_capture_workspace") return reads();
    if (command === "select_packet_capture_record") return recordReads((args as { recordId: string }).recordId);
    return actions(command, args);
  });
});


afterEach(() => { vi.useRealTimers(); });
describe("PacketCapturePage", () => {
  it("explains that Taiwan capture is unavailable while keeping saved records accessible", async () => {
    const user = userEvent.setup();
    showRecords(record("saved"));
    renderWithTheme(<PacketCapturePage server="TW" onBack={vi.fn()} />);

    expect(await screen.findByText("台服暂不支持抓包")).toBeInTheDocument();
    expect(await screen.findByText("黄金果实")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "选择客户端" })).not.toBeInTheDocument();
    for (const name of ["环境配置", "开始"]) {
      const button = screen.getByRole("button", { name });
      expect(button).toBeDisabled();
      await user.click(button);
    }
    expect(invoke).not.toHaveBeenCalledWith("get_packet_capture_apps");
    expect(actions).not.toHaveBeenCalled();
  });

  it("reports a native browser-open failure with a manual URL and allows retry", async () => {
    const user = userEvent.setup();
    current.capture = { phase: "idle", serial: null, message: "请在 Reqable 设置中开启 API 服务后重试", warnings: [], retryAfterMs: 1000 };
    vi.mocked(openUrl).mockRejectedValueOnce(new Error("native opener failed"));
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    const link = await screen.findByRole("link", { name: "开启 API 服务" });
    await user.click(link);
    expect(await screen.findByRole("alert")).toHaveTextContent("无法打开浏览器，请手动访问：https://docs.mash.xiaotongx.com/");
    await user.click(link);
    await waitFor(() => expect(screen.queryByRole("alert")).not.toBeInTheDocument());
    expect(openUrl).toHaveBeenCalledTimes(2);
  });


  it("shows API key copy progress during startup and stops accepting hints after cancellation", async () => {
    const user = userEvent.setup();
    let progress!: (event: Event<string>) => void;
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (name, handler) => {
      if (name === "packet-capture-context-changed") return () => {};
      expect(name).toBe("packet-capture-start-progress");
      progress = handler as typeof progress;
      return unlisten;
    });
    let rejectStart!: (reason: string) => void;
    actions.mockImplementation((command: string) => {
      if (command === "start_packet_capture") return new Promise((_resolve, reject) => { rejectStart = reject; });
      if (command === "stop_packet_capture") { rejectStart("抓包启动已停止"); return Promise.resolve(); }
      throw new Error(command);
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "开始" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "开始" }));
    const hint = "API 服务开启后，请创建 API key 并点击复制，mash 将自动验证并保存";
    act(() => progress({ event: "packet-capture-start-progress", id: 1, payload: hint }));
    expect(screen.getByRole("status")).toHaveTextContent(hint);
    const guide = screen.getByRole("link", { name: "创建 API key" });
    expect(guide).toHaveAttribute("href", "https://docs.mash.xiaotongx.com/guides/package-capture/#api-%E6%9C%8D%E5%8A%A1");
    expect(guide).toHaveAttribute("target", "_blank");
    await user.click(guide);
    expect(openUrl).toHaveBeenCalledTimes(1);
    const invalidFormatHint = "已收到剪贴板内容，但不是 API key 格式，请在 Reqable 中复制生成的 API key";
    act(() => progress({ event: "packet-capture-start-progress", id: 1, payload: invalidFormatHint }));
    expect(screen.getByRole("status")).toHaveTextContent(invalidFormatHint);
    expect(screen.getByRole("link", { name: "复制生成的 API key" })).toHaveAttribute("href", "https://docs.mash.xiaotongx.com/guides/package-capture/#api-%E6%9C%8D%E5%8A%A1");
    await user.click(screen.getByRole("link", { name: "复制生成的 API key" }));
    expect(openUrl).toHaveBeenCalledTimes(2);
    expect(openUrl).toHaveBeenLastCalledWith("https://docs.mash.xiaotongx.com/guides/package-capture/#api-%E6%9C%8D%E5%8A%A1");
    expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "停止" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "开始" })).toBeEnabled());
    expect(unlisten).toHaveBeenCalledTimes(1);
    act(() => progress({ event: "packet-capture-start-progress", id: 1, payload: "late key hint" }));
    expect(screen.queryByText("late key hint")).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });


  it("ends Skeleton loading on a record failure and retries when selecting the same record", async () => {
    const user = userEvent.setup();
    showRecords(record("a"));
    recordReads.mockRejectedValueOnce("抓包记录读取失败");
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("抓包记录读取失败");
    expect(screen.queryByRole("status", { name: "正在加载账户物品" })).not.toBeInTheDocument();
    expect(screen.getByText("数据加载失败")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^查看 / }));
    expect(await screen.findByRole("textbox")).toHaveValue("raw%3D+response");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(recordReads).toHaveBeenCalledTimes(2);
  });


  it("reports setup failures and clears the error after a successful retry", async () => {
    const user = userEvent.setup();
    actions.mockRejectedValueOnce("无法取得 root 权限").mockResolvedValueOnce(configured);
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("无法取得 root 权限");
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(await screen.findByRole("status")).toHaveTextContent(configured.message);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });


  it("starts only on click, waits for backend confirmation and offers stop while capturing", async () => {
    const user = userEvent.setup();
    let finish!: (value: unknown) => void;
    actions.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "开始" }));
    expect(actions).toHaveBeenCalledExactlyOnceWith("start_packet_capture", undefined);
    expect(screen.getByRole("status")).toHaveTextContent("VPN 授权");
    for (const name of ["环境配置", "返回"]) expect(screen.getByRole("button", { name })).toBeDisabled();
    expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
    current = { ...current, capture: { ...idle, phase: "waiting", message: "等待游戏响应" } };
    await act(async () => finish({ serial: "device", alreadyActive: false, message: "已启动抓包" }));
    expect(await screen.findByRole("button", { name: "停止" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "环境配置" })).toBeDisabled();
    actions.mockImplementation(async () => { current = { ...current, capture: { ...idle, message: "抓包已停止" } }; });
    await user.click(screen.getByRole("button", { name: "停止" }));
    expect(actions).toHaveBeenLastCalledWith("stop_packet_capture", undefined);
    expect(await screen.findByRole("button", { name: "开始" })).toBeEnabled();
  });


  it("keeps navigation locked and offers stop when the first post-start workspace read fails", async () => {
    vi.useFakeTimers();
    let finishStart!: (value: unknown) => void;
    actions.mockImplementation(() => new Promise(resolve => { finishStart = resolve; }));
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await act(async () => {});
    reads.mockRejectedValueOnce("连接中断");
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "开始" })); });
    await act(async () => finishStart({ serial: "device", alreadyActive: false, message: "已启动抓包" }));
    expect(screen.getByRole("alert")).toHaveTextContent("连接中断");
    expect(screen.getByRole("button", { name: "返回" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
    actions.mockImplementation(async () => { current = { ...current, capture: idle }; });
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "停止" })); });
    expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });


  it.each(["cancel", "failure"])("retains the response after export %s and allows retry", async outcome => {
    const user = userEvent.setup();
    showRecords(record("a"));
    if (outcome === "cancel") actions.mockResolvedValue(null);
    else actions.mockRejectedValue("写入抓包结果失败");
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "导出抓包结果" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "导出抓包结果" }));
    expect(screen.getByRole("button", { name: "导出抓包结果" })).toBeEnabled();
    expect(screen.queryByText("已导出")).not.toBeInTheDocument();
    expect(screen.getByRole("textbox")).toHaveValue("raw%3D+response");
    if (outcome === "failure") expect(screen.getByRole("alert")).toHaveTextContent("写入抓包结果失败");
    else expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });


  it("polls while waiting, stops after completion and renders persisted results even if stopping failed", async () => {
    vi.useFakeTimers();
    const onBack = vi.fn();
    const saved = record("a");
    reads.mockResolvedValueOnce({ ...current, capture: { ...idle, phase: "waiting", message: "等待响应" } });
    showRecords(saved);
    current.capture = { phase: "error", serial: "device", message: "已获取响应；请在设备上手动关闭抓包", warnings: [], retryAfterMs: 1000 };
    const view = renderWithTheme(<PacketCapturePage onBack={onBack} />);
    await act(async () => {});
    expect(screen.getByRole("status")).toHaveTextContent("等待响应");
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(screen.getByRole("alert")).toHaveTextContent("手动关闭抓包");
    expect(screen.getByRole("textbox")).toHaveValue(saved.response.body);
    expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "返回" }));
    expect(onBack).toHaveBeenCalledOnce();
    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    expect(reads).toHaveBeenCalledTimes(2);
    view.unmount();
  });


  it("cancels polling when leaving and ignores a late response", async () => {
    vi.useFakeTimers();
    let finish!: (value: PacketCaptureWorkspace) => void;
    reads.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
    const view = renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    view.unmount();
    await act(async () => { finish({ ...current, capture: { ...idle, phase: "waiting" } }); await vi.advanceTimersByTimeAsync(3000); });
    expect(reads).toHaveBeenCalledTimes(1);
  });


  it("retries a transient workspace read failure instead of abandoning the capture", async () => {
    vi.useFakeTimers();
    reads.mockRejectedValueOnce("连接中断");
    const view = renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await act(async () => {});
    expect(screen.getByRole("alert")).toHaveTextContent("连接中断");
    await act(async () => { await vi.advanceTimersByTimeAsync(2000); });
    expect(reads).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    view.unmount();
  });
});

describe("PacketCapturePage cancellation", () => {

  it("allows stopping setup immediately and ignores late progress and success", async () => {
    const user = userEvent.setup();
    let progress!: (event: Event<string>) => void;
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (name, handler) => {
      if (name === "packet-capture-context-changed") return () => {};
      progress = handler as typeof progress;
      return unlisten;
    });
    let finishSetup!: (value: CaptureConfiguration) => void;
    let finishStop!: () => void;
    actions.mockImplementation((command: string) => {
      if (command === "setup_packet_capture") return new Promise(resolve => { finishSetup = resolve; });
      if (command === "stop_packet_capture") return new Promise<void>(resolve => { finishStop = resolve; });
      throw new Error(command);
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    await user.click(screen.getByRole("button", { name: "停止" }));
    expect(screen.getByRole("button", { name: "停止" })).toBeDisabled();
    expect(screen.getByRole("status")).toHaveTextContent("正在停止");
    expect(unlisten).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: "停止" }));
    expect(actions.mock.calls.filter(([command]) => command === "stop_packet_capture")).toHaveLength(1);
    act(() => progress({ event: "packet-capture-setup-progress", id: 1, payload: configured.message }));
    expect(screen.getByRole("status")).toHaveTextContent("正在停止");
    current = { ...current, capture: { ...idle, message: "环境配置已停止" } };
    await act(async () => finishStop());
    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("环境配置已停止"));
    await act(async () => finishSetup(configured));
    expect(screen.getByRole("status")).toHaveTextContent("环境配置已停止");
    expect(screen.getByRole("button", { name: "开始" })).toBeEnabled();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });


  it("keeps stopping while an interrupted start rejects and does not surface its stale error", async () => {
    const user = userEvent.setup();
    let failStart!: (reason: string) => void;
    let finishStop!: () => void;
    actions.mockImplementation((command: string) => {
      if (command === "start_packet_capture") return new Promise((_resolve, reject) => { failStart = reject; });
      if (command === "stop_packet_capture") return new Promise<void>(resolve => { finishStop = resolve; });
      throw new Error(command);
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "开始" }));
    await user.click(screen.getByRole("button", { name: "停止" }));
    await act(async () => failStart("抓包启动已停止"));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "停止" })).toBeDisabled();
    expect(screen.getByRole("status")).toHaveTextContent("正在停止");
    current = { ...current, capture: { ...idle, message: "抓包已停止" } };
    await act(async () => finishStop());
    await waitFor(() => expect(screen.getByRole("button", { name: "开始" })).toBeEnabled());
  });


  it("does not invoke setup if stopped before its progress subscription is ready", async () => {
    const user = userEvent.setup();
    let finishListen!: (unlisten: () => void) => void;
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(name => name === "packet-capture-context-changed" ? Promise.resolve(() => {}) : new Promise(resolve => { finishListen = resolve; }));
    actions.mockResolvedValue(undefined);
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(actions).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "停止" }));
    expect(actions).toHaveBeenCalledExactlyOnceWith("stop_packet_capture", undefined);
    await act(async () => finishListen(unlisten));
    expect(actions).toHaveBeenCalledTimes(1);
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});

describe("PacketCapturePage stop recovery", () => {

  it("keeps a retryable stop action after a backend-confirmed stop failure", async () => {
    const user = userEvent.setup();
    current.capture = { ...idle, phase: "error", serial: "pinned-device", message: "停止失败：设备离线" };
    actions.mockImplementation(async (command: string) => {
      expect(command).toBe("stop_packet_capture");
      current = { ...current, capture: { ...idle, message: "抓包已停止" } };
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("设备离线");
    expect(screen.getByRole("button", { name: "环境配置" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "停止" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "开始" })).toBeEnabled());
    expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });
});




it("shows an automatic game launch failure in the waiting message", async () => {
  const message = "等待数据中，自动启动游戏失败，请重新进入游戏……";
  current.capture = { ...idle, phase: "waiting", serial: "device", message };
  renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
  expect(await screen.findByRole("status")).toHaveTextContent(message);
  expect(screen.queryByLabelText("抓包提醒")).not.toBeInTheDocument();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

it("refreshes history and selects the manually imported login without starting capture", async () => {
  const user = userEvent.setup();
  actions.mockImplementation(async (cmd: string) => {
    if (cmd === "pick_manual_capture_file") return "login.har";
    if (cmd === "import_manual_capture_file") {
      showRecords(record("manual"));
      return { status: "imported", recordId: "manual", message: "本地导入完成", warnings: [] };
    }
    throw new Error(cmd);
  });
  renderWithTheme(<PacketCapturePage server="CN" onBack={vi.fn()} />);
  await screen.findByText("暂无历史记录");
  await user.click(screen.getByRole("button", { name: "手动导入" }));
  await user.click(screen.getByRole("button", { name: /选择文件/ }));
  await user.click(screen.getByRole("button", { name: "导入抓包" }));
  expect(await screen.findByText("黄金果实")).toBeVisible();
  expect(recordReads).toHaveBeenCalledWith("manual");
  expect(actions.mock.calls.map(call => call[0])).toEqual(["pick_manual_capture_file", "import_manual_capture_file"]);
});
