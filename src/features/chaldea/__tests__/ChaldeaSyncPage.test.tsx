import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke, listen, openExternalUrl } from "../../../tauri";
import type { ChaldeaWorkspace } from "../../../types/chaldeaAccount";
import { ChaldeaSyncPage } from "../ChaldeaSyncPage";
import { ChaldeaAccountView } from "../ChaldeaAccountView";
import { accountTime } from "../format";
import { idle, snapshot } from "./fixtures";

vi.mock("../../../tauri", () => ({ invoke: vi.fn(), listen: vi.fn(), openExternalUrl: vi.fn() }));
let workspace: ChaldeaWorkspace;
let listeners: Map<string, () => void>;
beforeEach(() => {
  vi.resetAllMocks(); workspace = structuredClone(idle); listeners = new Map();
  vi.mocked(openExternalUrl).mockResolvedValue(undefined);
  vi.mocked(listen).mockImplementation(async (name, handler) => {
    listeners.set(name, () => handler({ event: name, id: 0, payload: null }));
    return () => { listeners.delete(name); };
  });
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "get_chaldea_workspace") return structuredClone(workspace);
    throw new Error(`Unexpected command: ${command}`);
  });
});

it("opens the local page without client discovery, capture setup, or game actions", async () => {
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  expect(await screen.findByText("尚未同步账号")).toBeVisible();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("get_chaldea_workspace");
  expect(screen.queryByLabelText("抓包原始响应")).not.toBeInTheDocument();
});

it("opens and closes instructions without starting sync or discovering devices", async () => {
  const user = userEvent.setup();
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await screen.findByText("尚未同步账号");
  const instructions = screen.getByRole("region", { name: "迦勒底同步使用说明", hidden: true });
  expect(instructions).not.toBeVisible();
  await user.click(screen.getByText("使用说明"));
  expect(instructions).toBeVisible();
  expect(instructions).toHaveTextContent("先等达·芬奇工房显示「等待登录」");
  expect(instructions).toHaveTextContent("Android 版");
  expect(screen.getByRole("button", { name: "同步迦勒底" })).toBeEnabled();
  await user.click(screen.getByText("使用说明"));
  expect(instructions).not.toBeVisible();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("get_chaldea_workspace");
  expect(openExternalUrl).not.toHaveBeenCalled();
});

it("keeps instructions readable when no device or local status is available", async () => {
  vi.mocked(invoke).mockRejectedValue(new Error("尚未连接模拟器"));
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await screen.findByRole("alert");
  await userEvent.setup().click(screen.getByText("使用说明"));
  const instructions = screen.getByRole("region", { name: "迦勒底同步使用说明" });
  expect(instructions).toBeVisible();
  expect(instructions).toHaveTextContent("开启 Android 模拟器的 ADB 调试");
  expect(vi.mocked(invoke).mock.calls.every(([command]) => command === "get_chaldea_workspace")).toBe(true);
});

it("opens the official Android download guide and lets a failed open be retried", async () => {
  vi.mocked(openExternalUrl).mockRejectedValueOnce(new Error("无法打开浏览器"));
  const user = userEvent.setup();
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await screen.findByText("尚未同步账号");
  await user.click(screen.getByText("使用说明"));
  await user.click(screen.getByRole("button", { name: "Reqable 官方下载" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("未能打开下载页");
  await user.click(screen.getByRole("button", { name: "Reqable 官方下载" }));
  expect(screen.queryByText(/未能打开下载页/)).not.toBeInTheDocument();
  expect(openExternalUrl).toHaveBeenLastCalledWith("https://reqable.com/zh-CN/download/");
  expect(invoke).toHaveBeenCalledExactlyOnceWith("get_chaldea_workspace");
});

it("uses one cache-first sync action and displays distinct capture and import dates", async () => {
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "sync_chaldea") workspace = { ...idle, phase: "synced", message: "已从本地采集记录导入", snapshot };
    return structuredClone(workspace);
  });
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await userEvent.setup().click(await screen.findByRole("button", { name: "同步迦勒底" }));
  expect(invoke).toHaveBeenCalledWith("sync_chaldea", { clientContext: null, refresh: false, allowSetup: false });
  expect(await screen.findByText("模拟御主")).toBeVisible();
  expect(screen.getByText(`上次采集 ${accountTime(snapshot.source.capturedAt)}`)).toBeVisible();
  expect(screen.getByText(`本地导入 ${accountTime(snapshot.source.syncedAt)}`)).toBeVisible();
  expect(screen.queryByText(snapshot.accountId)).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "确认配置并继续" })).not.toBeInTheDocument();
});

it("requires a concrete first-setup confirmation and preserves force-capture intent", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "sync_chaldea") workspace = args?.allowSetup ? { ...idle, active: true, phase: "waiting", message: "等待新登录" }
      : { ...idle, phase: "setupRequired", message: "需要首次配置", compatibility: { serial: "device", packageName: "game", androidApiLevel: 33, reqableInstalled: true, reqableVersion: "3.3.5", rootAlreadyAvailable: true, certificateInstalled: null, apiAuthorization: "notChecked", warnings: [] } };
    return structuredClone(workspace);
  });
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await user.click(await screen.findByRole("button", { name: "重新采集" }));
  expect(await screen.findByRole("region", { name: "首次同步环境配置" })).toHaveTextContent("系统证书和 VPN");
  expect(screen.getByText("待检查")).toBeVisible();
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "sync_chaldea")).toHaveLength(1);
  await user.click(screen.getByRole("button", { name: "确认配置并继续" }));
  expect(invoke).toHaveBeenLastCalledWith("sync_chaldea", { clientContext: null, refresh: true, allowSetup: true });
  expect(await screen.findByText("请在模拟器里正常重新登录 FGO")).toBeVisible();
  expect(screen.queryByLabelText("Reqable API key")).not.toBeInTheDocument();
});

it("cancels a pending sync and ignores its late result", async () => {
  let finish!: (value: ChaldeaWorkspace) => void;
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "sync_chaldea") return new Promise<ChaldeaWorkspace>(resolve => { finish = resolve; });
    if (command === "cancel_chaldea_sync") return { ...idle, message: "已取消同步" };
    return workspace;
  });
  const locked = vi.fn();
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} onNavigationLockChange={locked} />);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "同步迦勒底" }));
  expect(screen.getByRole("button", { name: "返回" })).toBeDisabled();
  await user.click(screen.getByRole("button", { name: "取消同步" }));
  expect(await screen.findByText("已取消同步")).toBeVisible();
  await act(async () => finish({ ...idle, phase: "synced", snapshot }));
  expect(screen.queryByText("模拟御主")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
  expect(locked).toHaveBeenLastCalledWith(false);
});

it("retains the saved snapshot after account mismatch and allows retry", async () => {
  workspace = { ...idle, snapshot };
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "sync_chaldea") throw new Error("账号与当前配置绑定不一致，未覆盖本地资料");
    return workspace;
  });
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await userEvent.setup().click(await screen.findByRole("button", { name: "同步迦勒底" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("未覆盖本地资料");
  expect(screen.getByText("模拟御主")).toBeVisible();
  expect(screen.getByRole("button", { name: "同步迦勒底" })).toBeEnabled();
});

it("keeps cancellation available when a failed stop still owns the capture", async () => {
  workspace = { ...idle, active: true, phase: "error", message: "停止采集失败，请重试", snapshot };
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "cancel_chaldea_sync") workspace = { ...idle, message: "已停止", snapshot };
    return workspace;
  });
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  expect(await screen.findByRole("alert")).toHaveTextContent("停止采集失败");
  expect(screen.getByRole("button", { name: "返回" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "取消同步" })).toBeEnabled();
  await userEvent.setup().click(screen.getByRole("button", { name: "取消同步" }));
  expect(await screen.findByRole("button", { name: "同步迦勒底" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "返回" })).toBeEnabled();
});

it("retries a transient status read and clears its stale error", async () => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockRejectedValueOnce(new Error("临时断开"));
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await act(async () => {});
  expect(screen.getByRole("alert")).toHaveTextContent("临时断开");
  await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(screen.getByText("尚未同步账号")).toBeVisible();
  vi.useRealTimers();
});

it("discards an old profile's late sync reply and reads the new profile", async () => {
  let finish!: (value: ChaldeaWorkspace) => void;
  vi.mocked(invoke).mockImplementation(async command => command === "sync_chaldea"
    ? new Promise<ChaldeaWorkspace>(resolve => { finish = resolve; }) : workspace);
  const { unmount } = renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await userEvent.setup().click(await screen.findByRole("button", { name: "同步迦勒底" }));
  await act(async () => listeners.get("profile-changed")?.());
  expect(await screen.findByText("尚未同步账号")).toBeVisible();
  await act(async () => finish({ ...idle, phase: "synced", snapshot }));
  expect(screen.queryByText("模拟御主")).not.toBeInTheDocument();
  unmount();
  await waitFor(() => expect(listeners.size).toBe(0));
});

it("matches half-width BB in account searches while displaying the original CE name", async () => {
  const user = userEvent.setup();
  const bb = { ...snapshot.cards[2], instanceId: "ce-bb", svtId: 9311440, name: "英灵极点：ＢＢ" };
  renderWithTheme(<ChaldeaAccountView snapshot={{ ...snapshot, cards: [...snapshot.cards, bb] }} />);
  await user.click(screen.getByRole("tab", { name: "概念礼装" }));
  const search = screen.getByRole("textbox", { name: "搜索账号数据" });
  for (const query of ["英灵极点：BB", "bb"]) {
    await user.clear(search);
    await user.type(search, query);
    expect(screen.getByText("英灵极点：ＢＢ")).toBeVisible();
    expect(screen.queryByText("迦勒底午餐时光")).not.toBeInTheDocument();
  }
});

it("preserves owned instances and separates CE from mystic codes and unknown fields", async () => {
  const user = userEvent.setup();
  renderWithTheme(<ChaldeaAccountView snapshot={snapshot} />);
  expect(screen.getAllByText("阿尔托莉雅·潘德拉贡")).toHaveLength(2);
  expect(screen.getByText(/9007199254740993/)).toBeVisible();
  expect(screen.getByText(/9007199254740994/)).toBeVisible();
  expect(screen.getAllByText("10 / 8 / 未知")).toHaveLength(2);
  await user.click(screen.getByRole("tab", { name: "概念礼装" }));
  expect(screen.getByText("迦勒底午餐时光")).toBeVisible();
  expect(screen.queryByText("mc-1")).not.toBeInTheDocument();
  await user.click(screen.getByRole("tab", { name: "道具" }));
  const rows = within(screen.getByRole("region", { name: "道具" })).getAllByRole("row");
  expect(rows[1]).toHaveTextContent("英雄之证65030");
  expect(rows[2]).toHaveTextContent("凶骨6508未知");
  await user.click(screen.getByRole("tab", { name: "羁绊" }));
  expect(within(screen.getByRole("region", { name: "羁绊" })).getAllByRole("row")[1]).toHaveTextContent("10未知0");
  await user.click(screen.getByRole("tab", { name: "冠位" }));
  expect(screen.getByText("暂无可显示记录；未提供的数据保持未知")).toBeVisible();
  fireEvent.click(screen.getByText("数据覆盖与未知项"));
  expect(screen.getByText("沿用上次")).toBeVisible();
  expect(within(screen.getByText("数据覆盖与未知项").parentElement!).getByText("未知")).toBeVisible();
});

it("opens manual API key fallback dialog during sync and lets users dismiss, reopen, and submit", async () => {
  const user = userEvent.setup();
  let finish!: (value: ChaldeaWorkspace) => void;
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "get_chaldea_workspace") return structuredClone(workspace);
    if (command === "sync_chaldea") return new Promise<ChaldeaWorkspace>(resolve => { finish = resolve; });
    if (command === "get_packet_capture_authorization") {
      return {
        requestId: "chaldea-fallback-1",
        serial: "127.0.0.1:5555",
        message: "自动配置 Reqable API 未成功，请手动输入 API key",
        acceptingInput: true,
      };
    }
    if (command === "submit_packet_capture_api_key") return undefined;
    throw new Error(`Unexpected command: ${command}`);
  });
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await user.click(await screen.findByRole("button", { name: "同步迦勒底" }));
  const input = await screen.findByLabelText("Reqable API key");
  expect(input).toBeVisible();
  await user.click(screen.getByRole("button", { name: "关闭" }));
  await waitFor(() => expect(screen.queryByLabelText("Reqable API key")).not.toBeInTheDocument());
  await user.click(screen.getByRole("button", { name: "手动输入 API key" }));
  const reopenedInput = await screen.findByLabelText("Reqable API key");
  await user.type(reopenedInput, "manual-fallback-token-999");
  await user.click(screen.getByRole("button", { name: "验证并继续" }));
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("submit_packet_capture_api_key", {
      requestId: "chaldea-fallback-1",
      key: "manual-fallback-token-999",
    });
  });
  await act(async () => finish({ ...idle, phase: "synced", snapshot }));
});

it("ignores a late authorization prompt response after sync cancellation", async () => {
  const user = userEvent.setup();
  let resolveAuth!: (value: unknown) => void;
  let finishSync!: (value: ChaldeaWorkspace) => void;
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "get_chaldea_workspace") return structuredClone(workspace);
    if (command === "sync_chaldea") return new Promise<ChaldeaWorkspace>(resolve => { finishSync = resolve; });
    if (command === "cancel_chaldea_sync") {
      workspace = { ...idle, message: "已取消同步" };
      return structuredClone(workspace);
    }
    if (command === "get_packet_capture_authorization") {
      return new Promise(resolve => { resolveAuth = resolve; });
    }
    throw new Error(`Unexpected command: ${command}`);
  });
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await user.click(await screen.findByRole("button", { name: "同步迦勒底" }));
  await act(async () => listeners.get("chaldea-sync-progress")?.());
  expect(resolveAuth).toBeDefined();
  await user.click(screen.getByRole("button", { name: "取消同步" }));
  expect(await screen.findByText("已取消同步")).toBeVisible();
  await act(async () => resolveAuth({
    requestId: "stale-after-cancel",
    serial: "127.0.0.1:5555",
    message: "自动配置 Reqable API 未成功，请手动输入 API key",
    acceptingInput: true,
  }));
  await act(async () => finishSync({ ...idle, message: "已取消同步" }));
  expect(screen.queryByLabelText("Reqable API key")).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "手动输入 API key" })).not.toBeInTheDocument();
});

it("offers both local import entries and refreshes the account without device setup", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockImplementation(async cmd => {
    if (cmd === "get_chaldea_workspace") return structuredClone(workspace);
    if (cmd === "pick_manual_capture_file") return "/test/login.har";
    if (cmd === "import_manual_capture_file") {
      workspace = { ...idle, phase: "synced", message: "导入完成", warnings: ["已按当前时间写入首次快照"], snapshot };
      return { status: "imported", message: "导入完成", warnings: ["已按当前时间写入首次快照"], snapshot };
    }
    throw new Error(cmd);
  });
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await screen.findByText("尚未同步账号");
  const buttons = screen.getAllByRole("button", { name: "手动导入抓包" });
  expect(buttons).toHaveLength(2);
  await user.click(buttons[0]);
  await user.click(screen.getByRole("button", { name: /选择文件/ }));
  await user.click(screen.getByRole("button", { name: "导入抓包" }));
  expect(await screen.findByText("模拟御主")).toBeVisible();
  expect(screen.getByText(/已按当前时间写入首次快照/)).toBeVisible();
  expect(vi.mocked(invoke).mock.calls.map(call => call[0])).toEqual([
    "get_chaldea_workspace", "pick_manual_capture_file", "import_manual_capture_file", "get_chaldea_workspace",
  ]);
});
