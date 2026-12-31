import { Theme } from "@radix-ui/themes";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import { UPDATE_CHECK_CANCELLED, type UpdateCheckPreferences } from "../types/applicationUpdate";
import { checkApplicationUpdate, type ApplicationUpdate } from "../features/settings/applicationUpdate";
import { BAIDU_MIRROR, QUARK_MIRROR } from "../features/status/downloadMirrors";
import { captureManualUpdateCheck, installAppMock, revealSettings } from "./helpers/AppFixtures";

vi.mock("../features/settings/applicationUpdate", () => ({ checkApplicationUpdate: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn(async () => {}) }));

const check = vi.mocked(checkApplicationUpdate);
const fourHours = 4 * 60 * 60 * 1000;

function release(version = "2.0.0", canInstall = false): ApplicationUpdate {
  return {
    version, currentVersion: "1.0.0", body: "### 新增\n- 联网检查更新",
    canInstall, source: canInstall ? "updater" : "github",
    releaseUrl: `https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/tag/v${version}`,
    ...(canInstall && { download: vi.fn(async () => {}), install: vi.fn(async () => {}) }),
    close: vi.fn(async () => {}),
  };
}

async function broadcast(event: string, payload: unknown) {
  const subscription = vi.mocked(listen).mock.calls.filter(([name]) => name === event).pop();
  if (!subscription) throw new Error(`Missing listener for ${event}`);
  await act(async () => subscription[1]({ event, id: 0, payload }));
}

function preferences(autoCheckOnStartup: boolean, dismissedVersion: string | null = null): UpdateCheckPreferences {
  return { autoCheckOnStartup, dismissedVersion, lastCheckedAtMs: null };
}

function renderApp(theme: "light" | "dark" = "light") {
  return render(<Theme appearance={theme}>
    <App theme={theme} themePreference={theme} onThemeChange={vi.fn()} />
  </Theme>);
}

describe("application update reminders", () => {
  beforeEach(() => {
    vi.mocked(listen).mockResolvedValue(() => {});
    check.mockReset().mockResolvedValue(null);
    installAppMock("project-1");
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it.each(["light", "dark"] as const)("keeps automatic GitHub reminders non-modal and links all entry points in %s mode", async (theme) => {
    const update = release();
    check.mockResolvedValue(update);
    const user = userEvent.setup();
    renderApp(theme);
    const banner = await screen.findByRole("region", { name: "新版本提醒" });
    expect(banner).toHaveTextContent("发现新版本 v2.0.0（当前 v1.0.0）");
    expect(banner).toHaveTextContent("GitHub 仓库新版本");
    expect(banner).toHaveTextContent(/不能一键更新.*网盘.*覆盖安装.*开启代理/);
    for (const [name, url] of [["夸克网盘", QUARK_MIRROR], ["百度网盘", BAIDU_MIRROR]]) {
      await user.click(within(banner).getByRole("button", { name }));
      expect(openUrl).toHaveBeenLastCalledWith(url);
    }
    vi.mocked(openUrl).mockClear();
    expect(within(banner).queryByRole("button", { name: "立即更新" })).toBeNull();
    expect(screen.queryByRole("region", { name: "更新日志" })).toBeNull();
    await user.click(within(banner).getByRole("button", { name: "前往 GitHub 下载" }));
    expect(openUrl).toHaveBeenLastCalledWith(update.releaseUrl);
    await user.click(within(banner).getByRole("button", { name: "查看更新日志" }));
    const log = screen.getByRole("region", { name: "更新日志" });
    expect(log).toHaveTextContent("联网检查更新");
    expect(screen.queryByRole("button", { name: "立即更新" })).toBeNull();
    await user.click(within(log).getByRole("button", { name: "前往 GitHub Release ↗" }));
    await user.click(screen.getByRole("button", { name: "新版本 v2.0.0" }));
    expect(openUrl).toHaveBeenCalledTimes(3);
    expect(openUrl).toHaveBeenLastCalledWith(update.releaseUrl);
    expect(invoke).not.toHaveBeenCalledWith("begin_application_update", expect.anything());
  });

  it("keeps skipped versions accessible and lets a manual check restore the reminder", async () => {
    const manual = captureManualUpdateCheck();
    const first = release("2.0.0", true);
    const second = release("2.0.0", true);
    check.mockResolvedValueOnce(first).mockResolvedValueOnce(second);
    installAppMock("project-1", { dismissedVersion: "2.0.0" });
    const user = userEvent.setup();
    const view = renderApp();
    await screen.findByRole("button", { name: "更新" });
    expect(screen.queryByRole("region", { name: "新版本提醒" })).toBeNull();
    expect(screen.queryByRole("region", { name: "更新日志" })).toBeNull();
    await user.click(await revealSettings(user));
    expect(await screen.findByRole("button", { name: "更新 v2.0.0" })).toBeEnabled();
    await act(async () => manual());
    expect(first.close).toHaveBeenCalledOnce();
    const banner = screen.getByRole("region", { name: "新版本提醒" });
    expect(banner).toBeVisible();
    expect(banner).not.toHaveTextContent("百度网盘");
    await user.click(within(banner).getByRole("button", { name: "前往 GitHub" }));
    expect(openUrl).toHaveBeenCalledWith(second.releaseUrl);
    await user.click(within(banner).getByRole("button", { name: "跳过此版本" }));
    expect(invoke).toHaveBeenCalledWith("dismiss_update_reminder", { version: "2.0.0" });
    expect(banner).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "更新日志" })).toBeVisible();
    view.unmount();
    expect(second.close).toHaveBeenCalledOnce();
  });

  it("shows network guidance in settings with the original error and keeps unrelated failures distinct", async () => {
    installAppMock("project-1", { autoCheckOnStartup: false });
    const user = userEvent.setup();
    renderApp();
    await screen.findByText("第一套");
    await user.click(await revealSettings(user));
    const section = within(await screen.findByRole("region", { name: "应用更新与反馈" }));
    for (const detail of [
      "error sending request for url (https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/download/app-latest/latest.json)",
      "request timeout", "DNS lookup failed", "network unavailable", "签名源请求超时",
    ]) {
      check.mockRejectedValueOnce(new Error(detail));
      await user.click(section.getByRole("button", { name: "检查更新" }));
      const alert = await section.findByRole("alert");
      expect(alert).toHaveTextContent(/国内网络直连 GitHub.*超时.*代理.*网盘/);
      expect(alert).toHaveTextContent(QUARK_MIRROR);
      expect(alert).toHaveTextContent(BAIDU_MIRROR);
      expect(alert).toHaveTextContent(detail);
    }
    check.mockRejectedValueOnce("签名源下载地址不属于达·芬奇工房仓库");
    await user.click(section.getByRole("button", { name: "检查更新" }));
    expect(await section.findByRole("alert")).toHaveTextContent("签名源下载地址不属于");
    expect(section.getByRole("alert")).not.toHaveTextContent("百度网盘");
  });

  it("silently retries a failed automatic check once after reconnect and cancels pending work on unmount", async () => {
    check.mockRejectedValueOnce(new Error("network unavailable")).mockResolvedValueOnce(release());
    const view = renderApp();
    await screen.findByText("第一套");
    expect(check).toHaveBeenCalledOnce();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("button", { name: "关闭操作日志" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "操作日志" }));
    expect(screen.getByText(/检查更新失败:.*network unavailable/)).toBeVisible();
    vi.useFakeTimers();
    window.dispatchEvent(new Event("online"));
    window.dispatchEvent(new Event("online"));
    await act(async () => { await vi.advanceTimersByTimeAsync(500); });
    expect(check).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("button", { name: "关闭操作日志" })).toBeVisible();
    window.dispatchEvent(new Event("online"));
    await act(async () => { await vi.advanceTimersByTimeAsync(500); });
    expect(check).toHaveBeenCalledTimes(2);
    view.unmount();
    window.dispatchEvent(new Event("online"));
    await vi.advanceTimersByTimeAsync(1000);
    expect(check).toHaveBeenCalledTimes(2);
  });

  it("prevents overlapping checks, snoozes only this version and repeats every four hours", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    let resolve!: (update: ApplicationUpdate) => void;
    const first = release();
    check.mockReturnValueOnce(new Promise(done => { resolve = done; }))
      .mockResolvedValueOnce(release()).mockResolvedValueOnce(release("2.1.0"));
    const view = renderApp();
    await act(async () => {});
    expect(check).toHaveBeenCalledOnce();
    await act(async () => { vi.advanceTimersByTime(fourHours); });
    expect(check).toHaveBeenCalledOnce();
    await act(async () => resolve(first));
    fireEvent.click(screen.getByRole("button", { name: "稍后提醒" }));
    expect(invoke).not.toHaveBeenCalledWith("dismiss_update_reminder", expect.anything());
    await act(async () => { vi.advanceTimersByTime(fourHours - 1); });
    expect(check).toHaveBeenCalledOnce();
    await act(async () => { vi.advanceTimersByTime(1); });
    expect(check).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("region", { name: "新版本提醒" })).toBeNull();
    await act(async () => { vi.advanceTimersByTime(fourHours); });
    expect(screen.getByRole("region", { name: "新版本提醒" })).toHaveTextContent("v2.1.0");
    view.unmount();
    vi.advanceTimersByTime(fourHours);
    expect(check).toHaveBeenCalledTimes(3);
  });

  it("persists the startup switch, starts scheduling on enable and stops it on disable", async () => {
    installAppMock("project-1", { autoCheckOnStartup: false, dismissedVersion: "1.9.0" });
    const user = userEvent.setup();
    renderApp();
    await screen.findByText("第一套");
    await user.click(await revealSettings(user));
    const toggle = await screen.findByRole("switch", { name: "启动时自动联网检查更新" });
    expect(toggle).not.toBeChecked();
    expect(check).not.toHaveBeenCalled();
    check.mockResolvedValueOnce(release());
    await user.click(toggle);
    expect(invoke).toHaveBeenCalledWith("set_auto_check_updates", { value: true });
    expect(toggle).toBeChecked();
    expect(await screen.findByRole("region", { name: "新版本提醒" })).toBeVisible();
    await user.click(toggle);
    expect(invoke).toHaveBeenCalledWith("set_auto_check_updates", { value: false });
    expect(toggle).not.toBeChecked();
    expect(check).toHaveBeenCalledOnce();
  });

  it("shares progress across the banner and log and prevents a second install or check during download", async () => {
    const manual = captureManualUpdateCheck();
    const update = release("2.0.0", true);
    let finish!: () => void;
    update.download = vi.fn((notify) => {
      notify?.({ event: "Started", data: { contentLength: 2097152 } });
      return new Promise<void>(done => { finish = done; });
    });
    check.mockResolvedValue(update);
    renderApp();
    const banner = await screen.findByRole("region", { name: "新版本提醒" });
    fireEvent.click(within(banner).getByRole("button", { name: "立即更新" }));
    const panel = screen.getByRole("region", { name: "更新日志" });
    for (const area of [banner, panel]) {
      const progress = within(area).getByRole("button", { name: "0 / 2.0 MB" });
      expect(progress).toBeDisabled();
      fireEvent.click(progress);
    }
    await act(async () => manual());
    expect(check).toHaveBeenCalledOnce();
    expect(update.download).toHaveBeenCalledOnce();
    expect(update.install).not.toHaveBeenCalled();
    await act(async () => finish());
    expect(update.install).toHaveBeenCalledOnce();
    expect(update.close).toHaveBeenCalledOnce();
    expect(banner).not.toBeInTheDocument();
  });

  it("releases a signed result that arrives after the window closes", async () => {
    const update = release("2.0.0", true);
    let resolve!: (update: ApplicationUpdate) => void;
    check.mockReturnValueOnce(new Promise(done => { resolve = done; }));
    const view = renderApp();
    await waitFor(() => expect(check).toHaveBeenCalledOnce());
    view.unmount();
    await act(async () => resolve(update));
    expect(update.close).toHaveBeenCalledOnce();
  });

  it("stops the four-hour timer and pending online retry when another account opts out", async () => {
    vi.useFakeTimers();
    check.mockRejectedValueOnce(new Error("offline"));
    const view = renderApp();
    await act(async () => {});
    expect(check).toHaveBeenCalledWith(false);
    window.dispatchEvent(new Event("online"));
    await broadcast("update-check-preferences-changed", preferences(false));
    await act(async () => { vi.advanceTimersByTime(fourHours + 500); });
    window.dispatchEvent(new Event("online"));
    await act(async () => { vi.advanceTimersByTime(500); });
    expect(check).toHaveBeenCalledOnce();
    await broadcast("updater-check-requested", null);
    expect(check).toHaveBeenLastCalledWith(true);
    await broadcast("update-check-preferences-changed", preferences(true));
    expect(check).toHaveBeenLastCalledWith(false);
    expect(check).toHaveBeenCalledTimes(3);
    view.unmount();
  });

  it("keeps a newer preferences broadcast if the startup read resolves late", async () => {
    let finish!: (value: UpdateCheckPreferences) => void;
    const pending = new Promise<UpdateCheckPreferences>(resolve => { finish = resolve; });
    const original = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation((cmd, args) =>
      cmd === "get_update_check_preferences" ? pending : original(cmd, args));
    renderApp();
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_update_check_preferences"));
    await broadcast("update-check-preferences-changed", preferences(false));
    await act(async () => finish(preferences(true)));
    expect(check).not.toHaveBeenCalled();
    const user = userEvent.setup();
    await user.click(await revealSettings(user));
    expect(await screen.findByRole("switch", { name: "启动时自动联网检查更新" })).not.toBeChecked();
  });

  it("hides a cross-window dismissal even after a manual check, keeping the status action", async () => {
    check.mockImplementation(async () => release());
    renderApp();
    await screen.findByRole("region", { name: "新版本提醒" });
    await broadcast("update-check-preferences-changed", preferences(true, "2.0.0"));
    expect(screen.queryByRole("region", { name: "新版本提醒" })).toBeNull();
    expect(screen.getByRole("button", { name: "新版本 v2.0.0" })).toBeEnabled();
    expect(check).toHaveBeenCalledOnce();
    await broadcast("updater-check-requested", null);
    expect(screen.getByRole("region", { name: "新版本提醒" })).toBeVisible();
    await broadcast("update-check-preferences-changed", preferences(true, "2.0.0"));
    expect(screen.queryByRole("region", { name: "新版本提醒" })).toBeNull();
    expect(check).toHaveBeenCalledTimes(2);
  });

  it("retires installed versions across windows, without closing a newer signed result", async () => {
    const verify = vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    installAppMock("project-1", { isApplicationUpdateSuperseded: verify });
    const candidate = release("2.10.0+build.1", true);
    check.mockResolvedValueOnce(candidate).mockResolvedValueOnce(release("2.11.0"));
    renderApp();
    await screen.findByRole("button", { name: "更新" });
    await broadcast("application-update-installed", "2.9.0");
    expect(verify).toHaveBeenCalledWith(candidate.version);
    expect(candidate.close).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "查看更新日志" }));
    // Even a delayed older event must use the backend's current verdict.
    await broadcast("application-update-installed", "2.9.0");
    expect(verify).toHaveBeenCalledTimes(2);
    expect(candidate.close).toHaveBeenCalledOnce();
    expect(screen.queryByRole("region", { name: "更新日志" })).toBeNull();
    expect(screen.queryByRole("button", { name: "更新" })).toBeNull();
    await broadcast("updater-check-requested", null);
    expect(screen.getByRole("region", { name: "新版本提醒" })).toHaveTextContent("v2.11.0");
  });

  it.each([true, false])("revalidates a signed response arriving after an install broadcast (superseded=%s)", async (superseded) => {
    const verify = vi.fn().mockResolvedValue(superseded);
    installAppMock("project-1", { isApplicationUpdateSuperseded: verify });
    const candidate = release("2.10.0+build.2", true);
    let finish!: (update: ApplicationUpdate) => void;
    check.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    renderApp();
    await waitFor(() => expect(check).toHaveBeenCalledOnce());
    await broadcast("application-update-installed", "2.9.0");
    expect(verify).not.toHaveBeenCalled();
    await act(async () => finish(candidate));
    expect(invoke).toHaveBeenCalledWith("is_application_update_superseded", { version: candidate.version });
    expect(verify).toHaveBeenCalledOnce();
    if (superseded) {
      expect(candidate.close).toHaveBeenCalledOnce();
      expect(screen.queryByRole("region", { name: "新版本提醒" })).toBeNull();
    } else {
      expect(candidate.close).not.toHaveBeenCalled();
      expect(screen.getByRole("region", { name: "新版本提醒" })).toHaveTextContent(candidate.version);
    }
  });

  it("never retires a newer resource when the previous candidate's verification finishes late", async () => {
    let finish!: (superseded: boolean) => void;
    const pending = new Promise<boolean>(resolve => { finish = resolve; });
    installAppMock("project-1", { isApplicationUpdateSuperseded: () => pending });
    const previous = release("2.0.0", true);
    const newer = release("2.1.0", true);
    check.mockResolvedValueOnce(previous).mockResolvedValueOnce(newer);
    renderApp();
    await screen.findByRole("button", { name: "更新" });
    const listener = vi.mocked(listen).mock.calls.find(([name]) => name === "application-update-installed")![1];
    act(() => { void listener({ event: "application-update-installed", id: 0, payload: "2.0.0" }); });
    await broadcast("updater-check-requested", null);
    expect(previous.close).toHaveBeenCalledOnce();
    await act(async () => finish(true));
    expect(newer.close).not.toHaveBeenCalled();
    expect(screen.getByRole("region", { name: "新版本提醒" })).toHaveTextContent(newer.version);
  });

  it("does not offer the installed version on subsequent scheduled or manual checks before restart", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const installed = release("2.0.0", true);
    check.mockResolvedValueOnce(installed).mockResolvedValue(null);
    const view = renderApp();
    await act(async () => {});
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "立即更新" })); });
    expect(invoke).toHaveBeenCalledWith("mark_application_update_installed", { version: "2.0.0" });
    expect(installed.close).toHaveBeenCalledOnce();
    await act(async () => { vi.advanceTimersByTime(fourHours); });
    expect(screen.queryByRole("region", { name: "新版本提醒" })).toBeNull();
    await broadcast("updater-check-requested", null);
    expect(check.mock.calls).toEqual([[false], [false], [true]]);
    expect(screen.queryByRole("button", { name: "更新" })).toBeNull();
    expect(screen.getByText("当前已是最新版本")).toBeVisible();
    view.unmount();
  });

  it("abandons a pending download safely if another window has already installed it", async () => {
    installAppMock("project-1", { isApplicationUpdateSuperseded: () => true });
    const update = release("2.0.0", true);
    let finish!: () => void;
    update.download = vi.fn(() => new Promise<void>(done => { finish = done; }));
    check.mockResolvedValue(update);
    renderApp();
    fireEvent.click(await screen.findByRole("button", { name: "立即更新" }));
    await broadcast("application-update-installed", "2.1.0");
    expect(screen.queryByRole("region", { name: "新版本提醒" })).toBeNull();
    expect(update.close).not.toHaveBeenCalled();
    await act(async () => finish());
    expect(update.close).toHaveBeenCalledOnce();
    expect(update.install).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith("begin_application_update", expect.anything());
  });

  it("waits for a running device poll instead of failing the update", async () => {
    const begin = vi.fn().mockResolvedValue(true).mockResolvedValueOnce(false).mockResolvedValueOnce(false);
    installAppMock("project-1", { beginApplicationUpdate: begin });
    const update = release("2.0.0", true);
    check.mockResolvedValueOnce(update);
    renderApp();
    fireEvent.click(await screen.findByRole("button", { name: "立即更新" }));
    await waitFor(() => expect(update.install).toHaveBeenCalledOnce());
    expect(begin).toHaveBeenCalledTimes(3);
    expect(screen.queryByText(/更新失败/)).toBeNull();
  });

  it("does not start the installer or unlock a rejected reservation when the backend finds a newer installation", async () => {
    const message = "该版本或更高版本已安装，重启软件后生效";
    installAppMock("project-1", { beginApplicationUpdate: vi.fn().mockRejectedValue(new Error(message)) });
    const update = release("2.0.0", true);
    check.mockResolvedValueOnce(update);
    renderApp();
    fireEvent.click(await screen.findByRole("button", { name: "立即更新" }));
    expect(await screen.findByText(new RegExp(message))).toBeVisible();
    expect(invoke).toHaveBeenCalledWith("begin_application_update", { version: "2.0.0" });
    expect(update.install).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith("finish_application_update");
    expect(invoke).not.toHaveBeenCalledWith("mark_application_update_installed", expect.anything());
  });

  it("preserves the current signed reminder and log when a background check is cancelled", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const available = release("2.0.0", true);
    check.mockResolvedValueOnce(available).mockResolvedValueOnce(UPDATE_CHECK_CANCELLED);
    const view = renderApp();
    await act(async () => {});
    fireEvent.click(screen.getByRole("button", { name: "查看更新日志" }));
    await act(async () => { vi.advanceTimersByTime(fourHours); });
    expect(check.mock.calls).toEqual([[false], [false]]);
    expect(available.close).not.toHaveBeenCalled();
    expect(screen.getByRole("region", { name: "更新日志" })).toBeVisible();
    expect(screen.getByRole("region", { name: "新版本提醒" })).toBeVisible();
    expect(screen.queryByText("当前已是最新版本")).toBeNull();
    view.unmount();
  });

  it.each(["newer", "current", "error"] as const)(
    "retries a promoted cancelled startup check exactly once as manual and presents the %s result",
    async (outcome) => {
      let cancel!: () => void;
      let finish!: (update: ApplicationUpdate | null) => void;
      let fail!: (err: Error) => void;
      check.mockReturnValueOnce(new Promise(resolve => { cancel = () => resolve(UPDATE_CHECK_CANCELLED); }))
        .mockReturnValueOnce(new Promise((resolve, reject) => { finish = resolve; fail = reject; }));
      const user = userEvent.setup();
      renderApp();
      await screen.findByText("第一套");
      await user.click(await revealSettings(user));
      await user.click(await screen.findByRole("switch", { name: "启动时自动联网检查更新" }));
      expect(invoke).toHaveBeenCalledWith("set_auto_check_updates", { value: false });
      await user.click(screen.getByRole("button", { name: "检查更新" }));
      expect(check.mock.calls).toEqual([[false]]);
      await act(async () => cancel());
      await broadcast("updater-check-requested", null);
      expect(check.mock.calls).toEqual([[false], [true]]);
      expect(screen.queryByText("当前已是最新版本")).toBeNull();
      expect(screen.getByRole("button", { name: "检测中…" })).toBeDisabled();
      await act(async () => {
        if (outcome === "error") fail(new Error("manual offline"));
        else finish(outcome === "newer" ? release() : null);
      });
      const section = within(screen.getByRole("region", { name: "应用更新与反馈" }));
      if (outcome === "newer") {
        expect(screen.getByRole("region", { name: "更新日志" })).toHaveTextContent("联网检查更新");
        expect(screen.getByRole("region", { name: "新版本提醒" })).toBeVisible();
      } else if (outcome === "error") {
        expect(section.getByRole("alert")).toHaveTextContent("manual offline");
      } else {
        expect(section.getByText("当前已是最新版本")).toBeVisible();
      }
      expect(check).toHaveBeenCalledTimes(2);
    },
  );

  it.each(["newer", "current", "error"] as const)(
    "promotes an automatic request from the settings button and presents the %s result once",
    async (outcome) => {
      let resolve!: (update: ApplicationUpdate | null) => void;
      let reject!: (reason: Error) => void;
      check.mockReturnValueOnce(new Promise((done, fail) => { resolve = done; reject = fail; }));
      const user = userEvent.setup();
      renderApp();
      await screen.findByText("第一套");
      expect(check.mock.calls).toEqual([[false]]);
      await user.click(await revealSettings(user));
      await user.click(await screen.findByRole("button", { name: "检查更新" }));
      expect(screen.getByRole("button", { name: "检测中…" })).toBeDisabled();
      await broadcast("updater-check-requested", null);
      await act(async () => {
        if (outcome === "error") reject(new Error("offline"));
        else resolve(outcome === "newer" ? release() : null);
      });
      expect(check).toHaveBeenCalledOnce();
      if (outcome === "newer") {
        expect(screen.getByRole("region", { name: "更新日志" })).toHaveTextContent("联网检查更新");
        expect(screen.getByRole("region", { name: "新版本提醒" })).toBeVisible();
      } else {
        const section = within(screen.getByRole("region", { name: "应用更新与反馈" }));
        expect(screen.getByRole("button", { name: "关闭操作日志" })).toBeVisible();
        if (outcome === "error") expect(section.getByRole("alert")).toHaveTextContent("offline");
        else expect(section.getByText("当前已是最新版本")).toBeVisible();
      }
    },
  );
});
