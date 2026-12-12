
import { act,fireEvent,screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen,type Event } from "@tauri-apps/api/event";

import { openUrl } from "@tauri-apps/plugin-opener";

import { afterEach,beforeEach,describe,expect,it,vi } from "vitest";

import { renderWithTheme } from "../../../test/renderWithTheme";

import { PacketCapturePage } from "../PacketCapturePage";

import { invokeDevMock } from "../../../devMock";

import type { CaptureRecord,PacketCaptureWorkspace } from "../../../types/packetCapture";

import { record } from "./helpers/PacketCapturePageFixtures";



vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));



const actions = vi.fn();


const reads = vi.fn();


const recordReads = vi.fn();


const savedRecords = new Map<string, CaptureRecord>();


let current: PacketCaptureWorkspace;


let exerciseClientRequests = false;


const idle = { phase: "idle" as const, serial: null, message: "", warnings: [], retryAfterMs: 1000, response: null };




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


  it("removes the startup progress subscription after a successful key import and start", async () => {
    const user = userEvent.setup();
    let progress!: (event: Event<string>) => void;
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (name, handler) => {
      if (name === "packet-capture-context-changed") return () => {};
      progress = handler as typeof progress; return unlisten;
    });
    let finish!: () => void;
    actions.mockImplementation(() => new Promise(resolve => {
      finish = () => {
        current.capture = { phase: "waiting", serial: "device", message: "等待数据中，请重新进入游戏……", warnings: [], retryAfterMs: 1000 };
        resolve({ serial: "device", message: "已开始抓取国服 FGO 流量" });
      };
    }));
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "开始" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "开始" }));
    act(() => progress({ event: "packet-capture-start-progress", id: 1, payload: "API key 已验证并保存，正在启动抓包…" }));
    expect(screen.getByRole("status")).toHaveTextContent("API key 已验证并保存");
    await act(async () => finish());
    expect(unlisten).toHaveBeenCalledTimes(1);
    act(() => progress({ event: "packet-capture-start-progress", id: 1, payload: "late hint" }));
    expect(screen.getByRole("status")).toHaveTextContent("等待数据中");
  });


  it("renders the browser development mock's empty workspace without attempting a record read", async () => {
    vi.mocked(invoke).mockImplementation((command, args) => invokeDevMock(command, args as Record<string, unknown> | undefined));
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    expect(await screen.findByText("暂无历史记录")).toBeInTheDocument();
    expect(screen.getByText("尚无账户物品")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
    expect(vi.mocked(invoke).mock.calls.some(([command]) => command === "select_packet_capture_record")).toBe(false);
  });


  it("renders Skeletons immediately, then shows the index before the selected record finishes loading", async () => {
    const saved = record("a");
    showRecords(saved);
    let finishIndex!: (value: PacketCaptureWorkspace) => void;
    let finishRecord!: (value: CaptureRecord) => void;
    reads.mockImplementation(() => new Promise(resolve => { finishIndex = resolve; }));
    recordReads.mockImplementation(() => new Promise(resolve => { finishRecord = resolve; }));
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    expect(screen.getByRole("status", { name: "正在加载抓包历史" }).querySelector(".rt-Skeleton")).not.toBeNull();
    expect(screen.getByRole("status", { name: "正在加载账户物品" })).toBeInTheDocument();
    expect(screen.queryByText("暂无历史记录")).not.toBeInTheDocument();
    expect(recordReads).not.toHaveBeenCalled();
    await act(async () => finishIndex(current));
    expect(screen.getByRole("button", { name: /^查看 / })).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByRole("status", { name: "正在加载抓包历史" })).not.toBeInTheDocument();
    expect(screen.getByRole("region", { name: "抓包结果" })).toHaveAttribute("aria-busy", "true");
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "复制抓包结果" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "导出抓包结果" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
    await act(async () => finishRecord(saved));
    expect(screen.getByRole("textbox")).toHaveValue(saved.response.body);
    expect(screen.getByRole("region", { name: "数据预览" })).toHaveAttribute("aria-busy", "false");
    expect(screen.queryByRole("status", { name: "正在加载账户物品" })).not.toBeInTheDocument();
  });


  it.each(["resolve", "reject"])("selects immediately and ignores a stale record %s after switching again", async outcome => {
    const user = userEvent.setup();
    const a = record("a"), b = record("b", Date.UTC(2026, 9, 25), "b-raw"), c = record("c", Date.UTC(2026, 9, 24), "c-raw");
    showRecords(a, b, c);
    actions.mockResolvedValue(undefined);
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("textbox")).toHaveValue(a.response.body));
    let finishB!: (value: CaptureRecord) => void;
    let failB!: (reason: string) => void;
    let finishC!: (value: CaptureRecord) => void;
    recordReads.mockImplementation((id: string) => id === "b"
      ? new Promise((resolve, reject) => { finishB = resolve; failB = reject; })
      : new Promise(resolve => { finishC = resolve; }));
    const choices = screen.getAllByRole("button", { name: /^查看 / });
    await user.click(choices[1]);
    expect(choices[1]).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("status", { name: "正在加载账户物品" })).toBeInTheDocument();
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
    expect(choices[2]).toBeEnabled();
    await user.click(choices[2]);
    expect(choices[2]).toHaveAttribute("aria-pressed", "true");
    await act(async () => finishC(c));
    expect(screen.getByRole("textbox")).toHaveValue("c-raw");
    await act(async () => outcome === "resolve" ? finishB(b) : failB("旧记录读取失败"));
    expect(screen.getByRole("textbox")).toHaveValue("c-raw");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "复制抓包结果" }));
    expect(actions).toHaveBeenCalledExactlyOnceWith("copy_packet_capture_response", { recordId: "c" });
  });


  it("switches to the remaining record when deleting one whose data is still loading", async () => {
    const user = userEvent.setup();
    const latest = record("a"), older = record("b", Date.UTC(2026, 9, 25), "older-raw");
    showRecords(latest, older);
    let finishOld!: (value: CaptureRecord) => void;
    recordReads.mockImplementation((id: string) => id === "a" ? Promise.resolve(latest) : new Promise(resolve => { finishOld = resolve; }));
    actions.mockImplementation(async () => {
      current.history = { records: [latest.entry], defaultRecordId: "a" };
      return current.history;
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click((await screen.findAllByRole("button", { name: /^查看 / }))[1]);
    expect(screen.getByRole("status", { name: "正在加载账户物品" })).toBeInTheDocument();
    await user.click(screen.getAllByRole("button", { name: /^删除 / })[1]);
    expect(await screen.findByRole("textbox")).toHaveValue(latest.response.body);
    await act(async () => finishOld(older));
    expect(screen.getByRole("textbox")).toHaveValue(latest.response.body);
    expect(screen.getAllByRole("button", { name: /^查看 / })).toHaveLength(1);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });


  it("shows raw response as a single read-only line and copies through the native backend", async () => {
    const user = userEvent.setup();
    const saved = record("latest");
    showRecords(saved);
    actions.mockResolvedValue(undefined);
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    const input = await screen.findByRole("textbox", { name: "抓包原始响应" });
    await waitFor(() => expect(input).toHaveValue(saved.response.body));
    expect(input.tagName).toBe("INPUT");
    expect(input).toHaveAttribute("readonly");
    expect(screen.getByText("黄金果实")).toBeInTheDocument();
    expect(screen.getByText("1,234")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "复制抓包结果" }));
    expect(actions).toHaveBeenCalledExactlyOnceWith("copy_packet_capture_response", { recordId: "latest" });
    expect(await screen.findByText("已复制")).toBeInTheDocument();
    expect(reads).toHaveBeenCalledTimes(1);
  });


  it("surfaces copy errors and retains the complete raw response", async () => {
    const user = userEvent.setup();
    showRecords(record("a"));
    actions.mockRejectedValue("复制失败，请重试");
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "复制抓包结果" })).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "复制抓包结果" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("复制失败");
    expect(screen.getByRole("textbox")).toHaveValue("raw%3D+response");
    expect(screen.queryByText("已复制")).not.toBeInTheDocument();
  });


  it("exports the displayed record through the save dialog and blocks duplicate requests while pending", async () => {
    const user = userEvent.setup();
    const latest = record("latest"), older = record("older", Date.UTC(2026, 9, 25), "raw%3D+older\r\n");
    showRecords(latest, older);
    let finish!: (path: string | null) => void;
    actions.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click((await screen.findAllByRole("button", { name: /^查看 / }))[1]);
    await waitFor(() => expect(screen.getByRole("button", { name: "导出抓包结果" })).toBeEnabled());
    const button = screen.getByRole("button", { name: "导出抓包结果" });
    await user.click(button);
    expect(actions).toHaveBeenCalledExactlyOnceWith("export_packet_capture_response", { recordId: "older" });
    expect(button).toHaveTextContent("导出中…");
    expect(button).toBeDisabled();
    expect(screen.getByRole("button", { name: "复制抓包结果" })).toBeDisabled();
    await user.click(button);
    expect(actions).toHaveBeenCalledTimes(1);
    await act(async () => finish("/tmp/capture.txt"));
    expect(button).toHaveTextContent("已导出");
    expect(button).toBeEnabled();
    expect(screen.getByRole("textbox")).toHaveValue("raw%3D+older");
    expect(reads).toHaveBeenCalledTimes(1);
    expect(recordReads).toHaveBeenCalledTimes(2);
  });


  it("selects, deletes individual records and clears history using backend results", async () => {
    const user = userEvent.setup();
    const latest = record("a"), older = record("b", Date.UTC(2026, 9, 25, 12), "older-raw");
    showRecords(latest, older);
    actions.mockImplementation(async (command: string, args?: { recordId: string | null }) => {
      if (command === "delete_packet_capture_record") {
        current.history = args?.recordId === null ? { records: [], defaultRecordId: null } : { records: [latest.entry], defaultRecordId: latest.entry.id };
      }
      return current.history;
    });
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    const region = screen.getByRole("complementary", { name: "抓包历史记录" });
    const choices = await within(region).findAllByRole("button", { name: /^查看 / });
    await user.click(choices[1]);
    expect(recordReads).toHaveBeenLastCalledWith("b");
    expect(screen.getByRole("textbox")).toHaveValue("older-raw");
    await user.click(within(region).getAllByRole("button", { name: /^删除 / })[1]);
    expect(actions).toHaveBeenLastCalledWith("delete_packet_capture_record", { recordId: "b" });
    expect(within(region).getAllByRole("button", { name: /^查看 / })).toHaveLength(1);
    expect(screen.getByRole("textbox")).toHaveValue(latest.response.body);
    await user.click(screen.getByRole("button", { name: "清空" }));
    expect(actions).toHaveBeenLastCalledWith("delete_packet_capture_record", { recordId: null });
    expect(await screen.findByText("暂无历史记录")).toBeInTheDocument();
    expect(screen.getByRole("textbox")).toHaveValue("");
    expect(reads).toHaveBeenCalledTimes(1);
  });


  it("resumes capture polling after selecting history without an immediate duplicate workspace read", async () => {
    vi.useFakeTimers();
    const latest = record("latest"), older = record("older", Date.UTC(2026, 9, 25), "older-raw");
    showRecords(latest, older);
    current.capture = { ...idle, phase: "waiting", serial: "device", message: "等待数据中" };
    const view = renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await act(async () => {});
    await act(async () => { fireEvent.click(screen.getAllByRole("button", { name: /^查看 / })[1]); });
    expect(screen.getByRole("textbox")).toHaveValue("older-raw");
    expect(reads).toHaveBeenCalledTimes(1);
    await act(async () => { await vi.advanceTimersByTimeAsync(999); });
    expect(reads).toHaveBeenCalledTimes(1);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    expect(reads).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("textbox")).toHaveValue("older-raw");
    expect(recordReads).toHaveBeenCalledTimes(2); // Polling only returns metadata.
    view.unmount();
  });


  it("keeps records when deletion fails", async () => {
    const user = userEvent.setup();
    showRecords(record("a"));
    actions.mockRejectedValue("删除抓包记录失败");
    renderWithTheme(<PacketCapturePage onBack={vi.fn()} />);
    await user.click(await screen.findByRole("button", { name: /^删除 / }));
    expect(await screen.findByRole("alert")).toHaveTextContent("删除抓包记录失败");
    expect(screen.getByRole("button", { name: /^查看 / })).toBeInTheDocument();
  });
});
