import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { invoke, openExternalUrl } from "../../../tauri";
import { forkAttribution } from "../../../config/forkAttribution";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { SettingsBasicPage } from "../SettingsBasicPage";
import type { RecognitionSettings } from "../../../types/recognition";

vi.mock("../../../tauri", () => ({
  invoke: vi.fn(),
  listen: vi.fn().mockResolvedValue(() => {}),
  openExternalUrl: vi.fn().mockResolvedValue(undefined),
}));

const SETTINGS: RecognitionSettings = {
  autoFriendRequest: false,
  noblePhantasmDetectionMode: "card",
  supportCeThreshold: 0.7,
  supportCeFullGateThreshold: 0.6,
  supportMlbIconThreshold: 0.7,
  supportBondIconThreshold: 0.7,
  stopOnBondLevelUp: false,
  stopOnBondMaxLevel: false,
  autoCaptureBondLevelUp: false,
  verifySkillActivation: false,
  enableExtraClassFilter: true,
  supportFullListOcrFallback: false,
  unknownScreenTimeoutCount: 100,
  apRecoveryConfirmWaitMs: 1000,
};

describe("SettingsBasicPage", () => {
  it("shows CN device evidence, saves a manual lock and resets it", async () => {
    const serial = "emulator-5554";
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_recognition_settings") return SETTINGS;
      if (cmd === "get_storm_pod_status") return { serial, state: "unlocked", source: "terminalHud" };
      if (cmd === "confirm_storm_pod_locked") return args?.locked
        ? { serial, state: "locked", source: "manualConfirmed" }
        : { serial, state: "unknown", source: null };
      return null;
    });
    const user = userEvent.setup();
    const label = "本账号尚未解锁白纸化风暴罐";
    const page = renderWithTheme(<SettingsBasicPage active server="JP" />);
    expect(screen.queryByRole("switch", { name: label })).toBeNull();
    await user.click(screen.getByRole("combobox", { name: "游戏区服" }));
    await user.click(await screen.findByRole("option", { name: "国服" }));
    expect(invoke).toHaveBeenCalledWith("set_server", { value: "CN" });
    page.rerender(<SettingsBasicPage active server="CN" />);
    expect(await screen.findByText(/已解锁 · 终端识别/)).toBeVisible();
    const control = screen.getByRole("switch", { name: label });
    await user.click(control);
    expect(invoke).toHaveBeenCalledWith("confirm_storm_pod_locked", { serial, locked: true });
    expect(await screen.findByText(/未解锁 · 手动确认/)).toBeVisible();
    expect(control).toBeChecked();
    await user.click(screen.getByRole("button", { name: "重置" }));
    expect(invoke).toHaveBeenCalledWith("confirm_storm_pod_locked", { serial, locked: false });
    expect(await screen.findByText(/尚未确认/)).toBeVisible();
    expect(control).not.toBeChecked();
  });

  it("reopens the guide on demand and provides both tutorial links", async () => {
    vi.mocked(invoke).mockImplementation(async command =>
      command === "get_recognition_settings" ? SETTINGS : null);
    const user = userEvent.setup();
    renderWithTheme(<SettingsBasicPage active />);
    const group = within(screen.getByRole("region", { name: "应用更新与反馈" }));
    expect(group.getByText("新手教程与功能指南")).toBeVisible();
    await user.click(group.getByRole("button", { name: "图文指南 ↗" }));
    expect(openExternalUrl).toHaveBeenCalledWith(forkAttribution.forkGuideUrl);
    await user.click(group.getByRole("button", { name: "视频教程 ↗" }));
    expect(openExternalUrl).toHaveBeenCalledWith(forkAttribution.forkTutorialVideoUrl);
    await user.click(group.getByRole("button", { name: "重新打开引导" }));
    const dialog = await screen.findByRole("dialog", { name: "欢迎使用达·芬奇工房" });
    await user.click(within(dialog).getByRole("button", { name: "稍后再看" }));
    expect(dialog).not.toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("set_welcome_guide_dismissed", expect.anything());
  });

  it("loads the saved skill layout and only updates the app after a successful backend save", async () => {
    let layout = "guided";
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "get_recognition_settings") return SETTINGS;
      if (command === "get_skill_editor_layout") return layout;
      if (command === "set_skill_editor_layout") { layout = (args as {value: string}).value; return layout; }
      return null;
    });
    const change = vi.fn(); const user = userEvent.setup();
    const { unmount } = renderWithTheme(<SettingsBasicPage active onSkillEditorLayoutChange={change} />);
    await user.click(await screen.findByRole("combobox", { name: "技能设置" }));
    await user.click(screen.getByRole("option", { name: "简易模式（Chaldea 模式）" }));
    await waitFor(() => expect(change).toHaveBeenCalledWith("simple"));
    expect(invoke).toHaveBeenCalledWith("set_skill_editor_layout", { value: "simple" });
    unmount();
    renderWithTheme(<SettingsBasicPage active onSkillEditorLayoutChange={change} />);
    await waitFor(() => expect(screen.getByRole("combobox", { name: "技能设置" })).toHaveTextContent("简易模式（Chaldea 模式）"));
    vi.mocked(invoke).mockImplementation(async () => { throw new Error("保存失败"); });
    await user.click(screen.getByRole("combobox", { name: "技能设置" }));
    await user.click(screen.getByRole("option", { name: "经典模式" }));
    expect(await screen.findByText("Error: 保存失败")).toBeInTheDocument();
    expect(screen.getByRole("combobox", { name: "技能设置" })).toHaveTextContent("简易模式（Chaldea 模式）");
    expect(change).toHaveBeenCalledTimes(1);
  });

  it("shows a failed read with a retry action instead of an endless loading placeholder", async () => {
    vi.mocked(invoke).mockImplementation(async (command) => command === "get_recognition_settings" ? SETTINGS : null);
    const retry = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    renderWithTheme(<SettingsBasicPage active colorThemeError="主题配色读取失败，请重试。" onColorThemeReload={retry} />);
    expect(screen.getByRole("combobox", { name: "主题" })).toHaveTextContent("读取失败");
    expect(screen.getByRole("alert")).toHaveTextContent("主题配色读取失败，请重试。");
    expect(screen.queryByText("正在读取…")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "重试" }));
    expect(retry).toHaveBeenCalledOnce();
  });

  it.each([
    ["blue", "琉璃蓝"], ["violet", "星象紫"], ["gold", "香槟金"],
  ] as const)("offers the %s theme in settings", async (value, label) => {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "get_recognition_settings") return SETTINGS;
      return null;
    });
    const change = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    renderWithTheme(<SettingsBasicPage active colorTheme="violet" onColorThemeChange={change} />);
    await user.click(screen.getByRole("combobox", { name: "主题" }));
    await user.click(screen.getByRole("option", { name: label }));
    if (value !== "violet") {
      expect(change).toHaveBeenCalledWith(value);
      expect(await screen.findByText("已保存")).toBeInTheDocument();
    } else {
      expect(screen.getByRole("combobox", { name: "主题" })).toHaveTextContent("星象紫");
    }
  });

  it("blocks repeated changes during saving and retains the selected theme after failure", async () => {
    vi.mocked(invoke).mockImplementation(async (command) => command === "get_recognition_settings" ? SETTINGS : null);
    let fail!: (error: Error) => void;
    const change = vi.fn(() => new Promise<void>((_, reject) => { fail = reject; }));
    const user = userEvent.setup();
    renderWithTheme(<SettingsBasicPage active colorTheme="violet" onColorThemeChange={change} />);
    const select = screen.getByRole("combobox", { name: "主题" });
    await user.click(select);
    await user.click(screen.getByRole("option", { name: "香槟金" }));
    expect(select).toBeDisabled();
    await act(async () => { fail(new Error("无法保存界面设置")); });
    expect(await screen.findByText("Error: 无法保存界面设置")).toBeInTheDocument();
    expect(select).not.toBeDisabled();
    expect(select).toHaveTextContent("星象紫");
  });

  it("keeps the companion enabled on save failure and allows a retry in Appearance", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => cmd === "get_recognition_settings" ? SETTINGS : null);
    const change = vi.fn().mockRejectedValueOnce(new Error("无法保存插画设置")).mockResolvedValueOnce(undefined);
    const user = userEvent.setup();
    const { rerender } = renderWithTheme(<SettingsBasicPage active onShowWorkshopCompanionChange={change} />);
    const toggle = within(screen.getByRole("region", { name: "外观" })).getByRole("switch", { name: "工坊伴侣插画" });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    expect(await screen.findByText("Error: 无法保存插画设置")).toBeVisible();
    expect(toggle).toBeChecked();
    await user.click(toggle);
    expect(change).toHaveBeenLastCalledWith(false);
    expect(await screen.findByText("已保存")).toBeVisible();
    rerender(<SettingsBasicPage active showWorkshopCompanion={false} onShowWorkshopCompanionChange={change} />);
    expect(toggle).not.toBeChecked();
    await user.click(toggle);
    expect(change).toHaveBeenLastCalledWith(true);
  });

  it("shows the Mystic Code gender setting", async () => {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "get_recognition_settings") return SETTINGS;
      if (command === "get_mystic_code_gender") return "female";
      if (command === "get_battle_start_panel") return "operationLog";
      return null;
    });

    renderWithTheme(<SettingsBasicPage active />);

    expect(await screen.findByRole("combobox", {
      name: "御主性别",
    })).toBeInTheDocument();
  });

  it("shows automatic friend requests off by default and reloads the saved setting", async () => {
    let settings = { ...SETTINGS };
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "get_recognition_settings") return settings;
      if (command === "set_auto_friend_request") {
        settings = { ...settings, autoFriendRequest: (args as { value: boolean }).value };
        return settings;
      }
      return null;
    });

    const user = userEvent.setup();
    const { unmount } = renderWithTheme(<SettingsBasicPage active />);
    const runSettings = screen.getByRole("region", { name: "运行" });
    const toggle = await within(runSettings).findByRole("switch", { name: "自动申请好友" });
    expect(toggle).not.toBeChecked();

    await user.click(toggle);
    await waitFor(() => expect(toggle).toBeChecked());
    expect(invoke).toHaveBeenCalledWith("set_auto_friend_request", { value: true });

    unmount();
    renderWithTheme(<SettingsBasicPage active />);
    const reloadedToggle = await screen.findByRole("switch", { name: "自动申请好友", checked: true });
    await user.click(reloadedToggle);
    await waitFor(() => expect(reloadedToggle).not.toBeChecked());
    expect(invoke).toHaveBeenCalledWith("set_auto_friend_request", { value: false });
  });

  it("persists the panel opened after battle automation starts", async () => {
    const user = userEvent.setup();
    const onBattleStartPanelChange = vi.fn();
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "get_recognition_settings") return SETTINGS;
      if (command === "get_battle_start_panel") return "operationLog";
      if (command === "set_battle_start_panel") {
        expect(args).toEqual({ value: "runStatus" });
        return "runStatus";
      }
      return null;
    });

    renderWithTheme(
      <SettingsBasicPage
        active
        onBattleStartPanelChange={onBattleStartPanelChange}
      />
    );

    const panelSelect = await screen.findByRole("combobox", {
      name: "自动展开",
    });
    expect(panelSelect).toHaveTextContent("操作日志");

    await user.click(panelSelect);
    await user.click(await screen.findByText("运行状态"));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_battle_start_panel", {
        value: "runStatus",
      });
    });
    expect(onBattleStartPanelChange).toHaveBeenCalledWith("runStatus");
  });

  it("triggers manual update checks and shows available update install action", async () => {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "get_recognition_settings") return SETTINGS;
      if (command === "get_window_chrome") {
        return { customTitlebar: false, title: "达·芬奇工房", version: "0.36.0", maximized: false };
      }
      return null;
    });

    const releaseUrl = "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/tag/v0.37.0";
    const availableUpdate = {
      currentVersion: "0.36.0", version: "0.37.0", body: "修复说明",
      canInstall: true, source: "updater" as const, releaseUrl,
    };
    const onCheckForUpdates = vi.fn();
    const onInstallUpdate = vi.fn();
    const user = userEvent.setup();
    const { rerender } = renderWithTheme(
      <SettingsBasicPage
        active
        onCheckForUpdates={onCheckForUpdates}
        onInstallUpdate={onInstallUpdate}
      />
    );

    const updateSection = screen.getByRole("region", { name: "应用更新与反馈" });
    expect(await within(updateSection).findByText(/达·芬奇工房 v0\.36\.0/)).toBeInTheDocument();

    await user.click(within(updateSection).getByRole("button", { name: "检查更新" }));
    expect(onCheckForUpdates).toHaveBeenCalledOnce();

    rerender(
      <SettingsBasicPage
        active
        updateChecking
        onCheckForUpdates={onCheckForUpdates}
        onInstallUpdate={onInstallUpdate}
      />
    );
    expect(within(updateSection).getByRole("button", { name: "检测中…" })).toBeDisabled();

    rerender(
      <SettingsBasicPage
        active
        updateCheckNotice={{ kind: "upToDate", message: "当前已是最新版本" }}
        onCheckForUpdates={onCheckForUpdates}
        onInstallUpdate={onInstallUpdate}
      />
    );
    expect(within(updateSection).getByText("当前已是最新版本")).toBeInTheDocument();

    rerender(
      <SettingsBasicPage
        active
        availableUpdate={availableUpdate}
        onCheckForUpdates={onCheckForUpdates}
        onInstallUpdate={onInstallUpdate}
      />
    );
    expect(within(updateSection).getByText("发现新版本 v0.37.0")).toBeInTheDocument();
    await user.click(within(updateSection).getByRole("button", { name: "更新 v0.37.0" }));
    expect(onInstallUpdate).toHaveBeenCalledOnce();
    await user.click(within(updateSection).getByRole("button", { name: "更新 GitHub ↗" }));
    expect(openExternalUrl).toHaveBeenCalledWith(releaseUrl);
    await user.click(within(updateSection).getByRole("button", { name: "重检" }));
    expect(onCheckForUpdates).toHaveBeenCalledTimes(2);

    rerender(
      <SettingsBasicPage
        active
        availableUpdate={availableUpdate}
        updateCheckNotice={{ kind: "error", message: "检查更新失败: network timeout" }}
        onCheckForUpdates={onCheckForUpdates}
        onInstallUpdate={onInstallUpdate}
      />
    );
    expect(within(updateSection).getByRole("alert")).toHaveTextContent(
      "检查更新失败: network timeout"
    );

    rerender(
      <SettingsBasicPage active availableUpdate={{ ...availableUpdate, source: "github", canInstall: false }}
        onCheckForUpdates={onCheckForUpdates} />
    );
    expect(within(updateSection).queryByRole("button", { name: "更新 v0.37.0" })).not.toBeInTheDocument();
    await user.click(within(updateSection).getByRole("button", { name: "前往 GitHub 下载 v0.37.0" }));
    expect(openExternalUrl).toHaveBeenLastCalledWith(releaseUrl);
    await user.click(within(updateSection).getByRole("button", { name: "免登录反馈" }));
    expect(openExternalUrl).toHaveBeenCalledWith(forkAttribution.forkFeedbackFormUrl);
    await user.click(within(updateSection).getByRole("button", { name: "GitHub ↗" }));
    expect(openExternalUrl).toHaveBeenCalledWith(forkAttribution.forkIssuesUrl);
  });
});
