
import { act,fireEvent,screen,waitFor,within } from "@testing-library/react";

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


  it("links API service setup instructions within startup errors without changing the full message", async () => {
    const user = userEvent.setup();
    const message = "Reqable 控制接口尚未就绪：Reqable API 服务未启用，请在 Reqable 设置中开启 API 服务后重试";
    actions.mockRejectedValue(message);
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "开始" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "开始" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(message);
    const guide = within(alert).getByRole("link", { name: "开启 API 服务" });
    expect(guide).toHaveAttribute("href", "https://docs.mash.xiaotongx.com/guides/package-capture/#api-%E6%9C%8D%E5%8A%A1");
    expect(guide).toHaveAttribute("target", "_blank");
    expect(guide).toHaveAttribute("rel", "noopener noreferrer");
    await user.click(guide);
    expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://docs.mash.xiaotongx.com/guides/package-capture/#api-%E6%9C%8D%E5%8A%A1");
  });


  it("renders the empty layout and one environment action while discovering clients", async () => {
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    expect(await screen.findByText("暂无历史记录")).toBeInTheDocument();
    expect(screen.getByText("尚无账户物品")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "复制抓包结果" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "清空" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "环境配置" }).querySelector("svg")).toBeNull();
    expect(screen.queryByRole("button", { name: "安装证书" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "自动配置" })).not.toBeInTheDocument();
    expect(actions).not.toHaveBeenCalled();
  });


  it("runs the combined backend setup once, disables navigation while pending, and shows its result", async () => {
    const user = userEvent.setup();
    let finish!: (value: CaptureConfiguration) => void;
    actions.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(actions).toHaveBeenCalledExactlyOnceWith("setup_packet_capture", undefined);
    expect(screen.getByRole("status")).toHaveTextContent("首次启动协议");
    for (const name of ["环境配置", "返回"]) expect(screen.getByRole("button", { name })).toBeDisabled();
    expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(actions).toHaveBeenCalledTimes(1);
    await act(async () => finish(configured));
    expect(await screen.findByRole("status")).toHaveTextContent(configured.message);
    expect(screen.getByRole("button", { name: "环境配置" })).toBeEnabled();
  });


  it("updates the setup hint from backend progress and ignores events after completion", async () => {
    const user = userEvent.setup();
    let progress!: (event: Event<string>) => void;
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (name, handler) => {
      if (name === "packet-capture-context-changed") return () => {};
      expect(name).toBe("packet-capture-setup-progress");
      progress = handler as typeof progress;
      return unlisten;
    });
    let finish!: (value: CaptureConfiguration) => void;
    actions.mockImplementation(() => {
      expect(listen).toHaveBeenCalledTimes(2);
      return new Promise(resolve => { finish = resolve; });
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    const emit = (payload: string) => progress({ event: "packet-capture-setup-progress", id: 1, payload });
    act(() => emit("当前为服务条款页面，请滑动到底部并点击底部按钮接受条款"));
    expect(screen.getByRole("status")).toHaveTextContent(/^当前为服务条款页面，请滑动到底部并点击底部按钮接受条款$/);
    const modeHint = "检测到 Reqable 工作模式选择页，正在自动处理，如无响应请手动选择独立模式并进入下一步";
    act(() => emit(modeHint));
    expect(screen.getByRole("status")).toHaveTextContent(modeHint);
    await act(async () => finish(configured));
    expect(screen.getByRole("status")).toHaveTextContent(configured.message);
    expect(unlisten).toHaveBeenCalledTimes(1);
    act(() => emit("当前为服务条款页面，请滑动到底部并点击底部按钮接受条款"));
    expect(screen.getByRole("status")).toHaveTextContent(configured.message);
  });


  it("unsubscribes setup progress when leaving during configuration", async () => {
    const user = userEvent.setup();
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async name => name === "packet-capture-context-changed" ? () => {} : unlisten);
    let finish!: (value: CaptureConfiguration) => void;
    actions.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
    const view = renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    view.unmount();
    expect(unlisten).toHaveBeenCalledTimes(1);
    await act(async () => finish(configured));
    expect(unlisten).toHaveBeenCalledTimes(1);
  });


  it.each(["stop", "complete"])("locks navigation through the post-start read until capture %s", async outcome => {
    vi.useFakeTimers();
    const onBack = vi.fn();
    let finishStart!: (value: unknown) => void;
    actions.mockImplementation(() => new Promise(resolve => { finishStart = resolve; }));
    renderWithTheme(<PacketCapturePage onBack={onBack} />);
    await act(async () => {});
    const back = screen.getByRole("button", { name: "返回" });
    expect(back).toBeEnabled();
    let finishRead!: (value: PacketCaptureWorkspace) => void;
    reads.mockImplementationOnce(() => new Promise(resolve => { finishRead = resolve; }));
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "开始" })); });
    await act(async () => finishStart({ serial: "device", alreadyActive: false, message: "已启动抓包" }));
    // Start has resolved, but the workspace still contains the old idle state.
    expect(back).toBeDisabled();
    expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
    current = { ...current, capture: { ...idle, phase: "waiting", serial: "device", message: "等待游戏响应" } };
    await act(async () => finishRead(current));
    expect(back).toBeDisabled();
    fireEvent.click(back);
    expect(onBack).not.toHaveBeenCalled();
    if (outcome === "stop") {
      let finishStop!: () => void;
      actions.mockImplementation(() => new Promise<void>(resolve => { finishStop = resolve; }));
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "停止" })); });
      expect(back).toBeDisabled();
      current = { ...current, capture: idle };
      await act(async () => finishStop());
    } else {
      showRecords(record("captured"));
      current = { ...current, capture: { ...idle, phase: "found", serial: "device", message: "抓包已完成" } };
      await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      expect(screen.getByRole("textbox")).toHaveValue("raw%3D+response");
    }
    expect(back).toBeEnabled();
    fireEvent.click(back);
    expect(onBack).toHaveBeenCalledOnce();
  });
});




it("keeps nonblocking backend warnings visible alongside a normal capture status", async () => {
  current.capture = { ...idle, phase: "waiting", serial: "device", warnings: ["无法确认 VPN 的应用范围，已继续抓包"] };
  renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
  expect(await screen.findByLabelText("抓包提醒")).toHaveTextContent("无法确认 VPN 的应用范围");
  expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});



it("opens manual key input from the status message and clears drafts on close or request completion", async () => {
  const user = userEvent.setup();
  let progress!: (event: Event<string>) => void;
  vi.mocked(listen).mockImplementation(async (name, handler) => {
    if (name === "packet-capture-start-progress") progress = handler as typeof progress;
    return () => {};
  });
  let rejectStart!: (error: string) => void;
  const defaultInvoke = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command === "get_packet_capture_authorization") return Promise.resolve({ requestId: "auth-device-a", serial: "device-a", message: "请手动输入 Reqable API key", acceptingInput: true });
    return defaultInvoke(command, args);
  });
  actions.mockImplementation(async command => {
    if (command === "start_packet_capture") return new Promise((_resolve, reject) => { rejectStart = reject; });
    if (command === "stop_packet_capture") rejectStart("抓包启动已停止");
  });
  renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
  await user.click(await screen.findByRole("button", { name: "开始" }));
  const entry = await screen.findByRole("button", { name: "手动输入" });
  expect(entry.closest(".capture-status")).not.toBeNull();
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(screen.queryByLabelText("Reqable API key")).not.toBeInTheDocument();
  act(() => progress({ event: "packet-capture-start-progress", id: 1, payload: "API 服务开启后，请创建 API key 并点击复制，或手动输入" }));
  expect(screen.getAllByRole("button", { name: "手动输入" })).toHaveLength(1);
  expect(screen.getByRole("status").textContent).toBe("API 服务开启后，请创建 API key 并点击复制，或手动输入");
  expect(screen.getByRole("link", { name: "创建 API key" })).toHaveAttribute("href", "https://docs.mash.xiaotongx.com/guides/package-capture/#api-%E6%9C%8D%E5%8A%A1");
  await user.click(screen.getByRole("button", { name: "手动输入" }));
  const dialog = await screen.findByRole("dialog", { name: "手动输入 API key" });
  act(() => progress({ event: "packet-capture-start-progress", id: 2, payload: "正在等待授权…" }));
  expect(screen.getByRole("dialog", { name: "手动输入 API key" })).toBe(dialog);
  const input = within(dialog).getByLabelText("Reqable API key");
  expect(input).toHaveAttribute("type", "password");
  await user.type(input, "test-private-manual-key");
  await user.click(screen.getByRole("button", { name: "验证并继续" }));
  expect(actions).toHaveBeenCalledWith("submit_packet_capture_api_key", { requestId: "auth-device-a", key: "test-private-manual-key" });
  await waitFor(() => expect(input).toHaveValue(""));
  await user.type(input, "discard-this-draft");
  await user.click(within(dialog).getByRole("button", { name: "关闭" }));
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
  await user.click(screen.getByRole("button", { name: "手动输入" }));
  expect(await screen.findByLabelText("Reqable API key")).toHaveValue("");
  // Ending the backend request closes the dialog even while it is open.
  await act(async () => { rejectStart("抓包启动已停止"); });
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  expect(screen.queryByRole("button", { name: "手动输入" })).not.toBeInTheDocument();
});
