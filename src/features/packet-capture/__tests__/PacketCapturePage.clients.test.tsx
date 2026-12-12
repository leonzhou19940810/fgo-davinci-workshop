import { Theme } from "@radix-ui/themes";

import { act,screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen } from "@tauri-apps/api/event";

import { openUrl } from "@tauri-apps/plugin-opener";

import { afterEach,beforeEach,describe,expect,it,vi } from "vitest";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { PacketCapturePage } from "../PacketCapturePage";


import type { CaptureAppList,CaptureConfiguration,CaptureRecord,PacketCaptureWorkspace } from "../../../types/packetCapture";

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
describe("PacketCapturePage client selection", () => {

  beforeEach(() => { exerciseClientRequests = true; });

  const channel = { packageName: "com.bilibili.fgo.mi", name: "国服 FGO（渠道服）" };

  const official = { packageName: "com.bilibili.fatego", name: "国服 FGO（官服）" };


  function contextChanged() {
    const handler = vi.mocked(listen).mock.calls.find(([name]) => name === "packet-capture-context-changed")![1];
    act(() => handler({ event: "packet-capture-context-changed", id: 1, payload: null }));
  }


  it.each(["server", "device"] as const)("refreshes the displayed target after switching %s and pins setup/start to it", async change => {
    const user = userEvent.setup();
    const original: CaptureAppList = { serial: "device", server: "CN", apps: [channel], selectedPackage: channel.packageName };
    const app = change === "server" ? { name: "日服 FGO（官服）", packageName: "com.aniplex.fategrandorder" } : official;
    const next: CaptureAppList = { serial: change === "device" ? "other-device" : "device", server: change === "server" ? "JP" : "CN", apps: [app], selectedPackage: app.packageName };
    actions.mockResolvedValue(original);
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    const trigger = screen.getByRole("button", { name: "选择客户端" });
    await waitFor(() => expect(trigger).toBeEnabled());
    await user.click(trigger);
    await screen.findByRole("button", { name: `${channel.name} · ${channel.packageName}` });
    await user.keyboard("{Escape}");
    let finishRefresh!: (value: CaptureAppList) => void;
    actions.mockImplementation(command => command === "get_packet_capture_apps" ? new Promise(resolve => { finishRefresh = resolve; }) : Promise.resolve(configured));
    contextChanged();
    expect(trigger).toHaveTextContent("选择客户端");
    expect(trigger).not.toHaveTextContent(channel.packageName);
    await waitFor(() => expect(actions).toHaveBeenLastCalledWith("get_packet_capture_apps", undefined));
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(actions.mock.calls.some(([command]) => command === "setup_packet_capture")).toBe(false);
    await act(async () => finishRefresh(next));
    await waitFor(() => expect(actions).toHaveBeenLastCalledWith("setup_packet_capture", { clientContext: { serial: next.serial, server: next.server, selectedPackage: next.selectedPackage } }));
    expect(trigger).toHaveTextContent(app.packageName);
    await waitFor(() => expect(screen.getByRole("button", { name: "开始" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "开始" }));
    expect(actions).toHaveBeenLastCalledWith("start_packet_capture", { clientContext: { serial: next.serial, server: next.server, selectedPackage: next.selectedPackage } });
  });


  it("restores the remembered client in the header on each page entry", async () => {
    const list: CaptureAppList = { serial: "device", server: "CN", apps: [official, channel], selectedPackage: channel.packageName };
    actions.mockResolvedValue(list);
    const view = renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "选择客户端" })).toHaveTextContent(channel.packageName));
    expect(screen.queryByRole("dialog", { name: "抓包客户端" })).not.toBeInTheDocument();
    view.unmount();
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "选择客户端" })).toHaveTextContent(channel.packageName));
    expect(actions).toHaveBeenCalledTimes(2);
  });


  it("discards discovery from before a context change and retries after its device lease is released", async () => {
    const user = userEvent.setup();
    const original: CaptureAppList = { serial: "old-device", server: "CN", apps: [channel], selectedPackage: channel.packageName };
    const next: CaptureAppList = { ...original, serial: "new-device", apps: [official], selectedPackage: official.packageName };
    let finishOld!: (value: CaptureAppList) => void;
    actions.mockImplementationOnce(() => new Promise(resolve => { finishOld = resolve; })).mockResolvedValue(next);
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    const trigger = screen.getByRole("button", { name: "选择客户端" });
    await waitFor(() => expect(trigger).toBeEnabled());
    await user.click(trigger);
    contextChanged();
    expect(actions).toHaveBeenCalledTimes(1);
    await act(async () => finishOld(original));
    await waitFor(() => expect(trigger).toHaveTextContent(official.packageName));
    expect(trigger).not.toHaveTextContent(channel.packageName);
    expect(actions).toHaveBeenCalledTimes(2);
  });


  it("blocks device actions when refreshing a changed context fails", async () => {
    const user = userEvent.setup();
    actions.mockRejectedValue("设备暂时离线");
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "环境配置" })).toBeEnabled());
    await waitFor(() => expect(actions).toHaveBeenCalledTimes(1));
    actions.mockClear();
    contextChanged();
    await waitFor(() => expect(actions).toHaveBeenCalledExactlyOnceWith("get_packet_capture_apps", undefined));
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("客户端信息已变更");
    await user.click(screen.getByRole("button", { name: "开始" }));
    expect(actions).toHaveBeenCalledTimes(1);
  });


  it.each(["light", "dark"] as const)("refreshes from the adjacent action menu without clearing the selection in %s mode", async appearance => {
    const user = userEvent.setup();
    const list = { serial: "device", server: "CN", apps: [channel], selectedPackage: channel.packageName };
    actions.mockResolvedValue(list);
    renderWithTheme(<Theme appearance={appearance}><PacketCapturePage onBack={vi.fn()} /></Theme>);
    const trigger = screen.getByRole("button", { name: "选择客户端" });
    await waitFor(() => expect(trigger).toBeEnabled());
    await user.click(trigger);
    const dropdown = await screen.findByRole("dialog", { name: "抓包客户端" });
    await within(dropdown).findByRole("button", { name: `${channel.name} · ${channel.packageName}` });
    expect(within(dropdown).queryByText("刷新")).not.toBeInTheDocument();

    let finishRefresh!: (value: typeof list) => void;
    actions.mockImplementation(() => new Promise(resolve => { finishRefresh = resolve; }));
    await user.click(screen.getByRole("button", { name: "客户端操作" }));
    expect(screen.queryByRole("dialog", { name: "抓包客户端" })).not.toBeInTheDocument();
    await user.click(await screen.findByRole("menuitem", { name: "刷新" }));
    expect(trigger).toHaveTextContent(channel.packageName);
    expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "环境配置" })).toBeEnabled();
    expect(actions).toHaveBeenLastCalledWith("get_packet_capture_apps", undefined);
    await user.click(screen.getByRole("button", { name: "客户端操作" }));
    expect(await screen.findByRole("menuitem", { name: "刷新" })).toHaveAttribute("aria-disabled", "true");
    await act(async () => finishRefresh(list));
    expect(screen.getByRole("menuitem", { name: "刷新" })).not.toHaveAttribute("aria-disabled", "true");
    await user.keyboard("{Escape}");
  });


  it.each([false, true])("waits for client discovery before setup and respects stop while queued (%s)", async stopWhileQueued => {
    const user = userEvent.setup();
    const list = { serial: "device", server: "CN", apps: [channel], selectedPackage: channel.packageName };
    let finishDiscovery!: (value: typeof list) => void;
    actions.mockImplementation(async command => {
      if (command === "get_packet_capture_apps") return new Promise(resolve => { finishDiscovery = resolve; });
      if (command === "setup_packet_capture") return configured;
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "选择客户端" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "选择客户端" }));
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(actions.mock.calls.some(([command]) => command === "setup_packet_capture")).toBe(false);
    expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
    if (stopWhileQueued) await user.click(screen.getByRole("button", { name: "停止" }));
    await act(async () => finishDiscovery(list));
    await waitFor(() => expect(screen.getByRole("button", { name: "环境配置" })).toBeEnabled());
    expect(actions.mock.calls.filter(([command]) => command === "setup_packet_capture")).toHaveLength(stopWhileQueued ? 0 : 1);
  });


  it.each(["light", "dark"] as const)("keeps the page and selected label stable while reopening the dropdown in %s mode", async appearance => {
    const user = userEvent.setup();
    const onNavigationLockChange = vi.fn();
    const list = { serial: "device", server: "CN", apps: [channel], selectedPackage: channel.packageName };
    showRecords(record("saved"));
    actions.mockResolvedValue(list);
    renderWithTheme(<Theme appearance={appearance}><PacketCapturePage onBack={vi.fn()} onNavigationLockChange={onNavigationLockChange} /></Theme>);
    const response = await screen.findByRole("textbox", { name: "抓包原始响应" });
    await waitFor(() => expect(response).toHaveValue("raw%3D+response"));
    const trigger = screen.getByRole("button", { name: "选择客户端" });
    await user.click(trigger);
    await screen.findByRole("button", { name: `${channel.name} · ${channel.packageName}` });
    await user.keyboard("{Escape}");
    reads.mockClear();
    recordReads.mockClear();
    onNavigationLockChange.mockClear();

    let finishRefresh!: (value: typeof list) => void;
    actions.mockImplementation(() => new Promise(resolve => { finishRefresh = resolve; }));
    await user.click(trigger);
    expect(trigger).toHaveTextContent(channel.packageName);
    expect(screen.getByRole("button", { name: `${channel.name} · ${channel.packageName}` })).toBeInTheDocument();
    expect(screen.queryByLabelText("正在读取客户端")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "复制抓包结果" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "环境配置" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "开始" })).toBeEnabled();
    expect(onNavigationLockChange).not.toHaveBeenCalled();
    expect(screen.getByRole("textbox", { name: "抓包原始响应" })).toBe(response);
    await act(async () => finishRefresh(list));
    await waitFor(() => expect(screen.getByRole("button", { name: "环境配置" })).toBeEnabled());
    expect(reads).not.toHaveBeenCalled();
    expect(recordReads).not.toHaveBeenCalled();
    expect(onNavigationLockChange).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
  });


  it.each(["light", "dark"] as const)("opens the channel list directly from the header in %s mode", async appearance => {
    const user = userEvent.setup();
    actions.mockResolvedValue({ serial: "device", server: "CN", apps: [channel], selectedPackage: channel.packageName });
    renderWithTheme(<Theme appearance={appearance}><PacketCapturePage onBack={vi.fn()} /></Theme>);
    const trigger = screen.getByRole("button", { name: "选择客户端" });
    await waitFor(() => expect(trigger).toBeEnabled());
    await user.click(trigger);
    const dropdown = await screen.findByRole("dialog", { name: "抓包客户端" });
    expect(await within(dropdown).findByRole("button", { name: `${channel.name} · ${channel.packageName}` })).toHaveAttribute("aria-pressed", "true");
    expect(trigger).toHaveTextContent(channel.packageName);
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
    expect(actions.mock.calls).toEqual([["get_packet_capture_apps", undefined], ["get_packet_capture_apps", undefined]]);
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(actions).toHaveBeenLastCalledWith("setup_packet_capture", { clientContext: { serial: "device", server: "CN", selectedPackage: channel.packageName } });
  });


  it("saves a channel choice and closes the dropdown after backend confirmation", async () => {
    const user = userEvent.setup();
    const list = { serial: "device", server: "CN", apps: [official, channel], selectedPackage: null };
    let finishChoice!: (value: typeof list | Omit<typeof list, "selectedPackage"> & { selectedPackage: string }) => void;
    actions.mockImplementation(async command => {
      if (command === "setup_packet_capture") throw new Error("请在顶部选择需要抓包的客户端，再进行环境配置");
      return command === "select_packet_capture_app" ? new Promise(resolve => { finishChoice = resolve; }) : list;
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    const trigger = screen.getByRole("button", { name: "选择客户端" });
    await waitFor(() => expect(trigger).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "环境配置" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("请在顶部选择需要抓包的客户端");
    await user.click(trigger);
    const choice = await screen.findByRole("button", { name: `${channel.name} · ${channel.packageName}` });
    expect(screen.getByRole("alert")).toHaveTextContent("请在顶部选择需要抓包的客户端");
    expect(choice).toHaveAttribute("aria-pressed", "false");
    await user.click(choice);
    expect(actions).toHaveBeenLastCalledWith("select_packet_capture_app", { serial: "device", server: "CN", packageName: channel.packageName });
    expect(screen.getByRole("dialog", { name: "抓包客户端" })).toBeInTheDocument();
    expect(trigger).toHaveTextContent("选择客户端");
    await act(async () => finishChoice({ ...list, selectedPackage: channel.packageName }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "抓包客户端" })).not.toBeInTheDocument());
    expect(trigger).toHaveTextContent(channel.packageName);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });


  it("keeps the dropdown and backend selection after a rejected change and allows refreshing", async () => {
    const user = userEvent.setup();
    const list = { serial: "device", server: "CN", apps: [official, channel], selectedPackage: official.packageName };
    actions.mockImplementation(async command => {
      if (command === "select_packet_capture_app") throw new Error("设备已切换，请刷新客户端列表后重试");
      return list;
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    const trigger = screen.getByRole("button", { name: "选择客户端" });
    await waitFor(() => expect(trigger).toBeEnabled());
    await user.click(trigger);
    await user.click(await screen.findByRole("button", { name: `${channel.name} · ${channel.packageName}` }));
    const dropdown = screen.getByRole("dialog", { name: "抓包客户端" });
    expect(await within(dropdown).findByRole("alert")).toHaveTextContent("设备已切换");
    expect(trigger).toHaveTextContent(official.packageName);
    expect(within(dropdown).getByRole("button", { name: `${official.name} · ${official.packageName}` })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "客户端操作" }));
    await user.click(await screen.findByRole("menuitem", { name: "刷新" }));
    await waitFor(() => expect(trigger).toHaveTextContent(official.packageName));
    await user.click(trigger);
    const refreshed = await screen.findByRole("dialog", { name: "抓包客户端" });
    expect(await within(refreshed).findByRole("button", { name: `${official.name} · ${official.packageName}` })).toHaveAttribute("aria-pressed", "true");
  });


  it("shows an empty client list and blocks selection during capture", async () => {
    const user = userEvent.setup();
    actions.mockResolvedValue({ serial: "device", server: "CN", apps: [], selectedPackage: null });
    const view = renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "选择客户端" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "选择客户端" }));
    expect(await screen.findByText("未检测到当前服务器的 FGO 客户端")).toBeInTheDocument();
    view.unmount();
    current.capture = { phase: "waiting", serial: "device", message: "等待数据中", warnings: [], retryAfterMs: 1000 };
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await screen.findByRole("button", { name: "停止" });
    expect(screen.getByRole("button", { name: "选择客户端" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "客户端操作" })).toBeDisabled();
  });
});
