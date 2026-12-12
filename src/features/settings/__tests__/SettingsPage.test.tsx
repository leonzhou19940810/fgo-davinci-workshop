import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderWithTheme } from "../../../test/renderWithTheme";

import { SettingsPage } from "../SettingsPage";




import { selfCheckStatus } from "./helpers/SettingsPageFixtures";

import { argValue } from "./helpers/SettingsPageFixtures";

import { SettingsHarness } from "./helpers/SettingsPageHarness";


describe("SettingsPage", () => {

  afterEach(() => {
    vi.mocked(listen).mockImplementation(async () => () => {});
    vi.unstubAllEnvs();
    vi.doUnmock("../../../../src-tauri/tauri.conf.json");
  });


  beforeEach(() => {
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "get_self_check_status") return selfCheckStatus;
      if (cmd === "get_runtime_status") return { installed: true };
      if (cmd === "get_asset_bundle_status") return { installed: true };
      if (cmd === "get_battle_start_panel") return "operationLog";
      if (cmd === "get_recognition_settings") {
        return {
          noblePhantasmDetectionMode: "card",
          supportCeThreshold: 0.7,
          supportCeFullGateThreshold: 0.6,
          supportMlbIconThreshold: 0.7,
          supportBondIconThreshold: 0.7,
          stopOnBondLevelUp: false,
          stopOnBondMaxLevel: false,
          autoCaptureBondLevelUp: false,
          verifySkillActivation: false,
          unknownScreenTimeoutCount: 100,
        };
      }
      if (cmd === "get_debug_settings") {
        return {
          imageRecognitionDebugMode: "disabled",
          sequenceRecognitionDebugMode: "disabled",
          autoCaptureBattleBeforeAttack: false,
          autoCaptureBattleResultLoot: false,
          autoCaptureSkillUseProbe: false,
          autoCaptureUnrecognizedCriticalChance: false,
          simulateStuckAttackSelection: false,
        };
      }
      if (cmd === "set_noble_phantasm_detection_mode") {
        return {
          noblePhantasmDetectionMode:
            argValue(args) === "gaugeBeforeAttack" ? "gaugeBeforeAttack" : "gauge",
          supportCeThreshold: 0.7,
          supportCeFullGateThreshold: 0.6,
          supportMlbIconThreshold: 0.7,
          supportBondIconThreshold: 0.7,
          stopOnBondLevelUp: false,
          stopOnBondMaxLevel: false,
          verifySkillActivation: false,
        };
      }
      if (cmd === "set_support_ce_threshold") {
        return {
          noblePhantasmDetectionMode: "card",
          supportCeThreshold: 0.65,
          supportCeFullGateThreshold: 0.6,
          supportMlbIconThreshold: 0.7,
          supportBondIconThreshold: 0.7,
          stopOnBondLevelUp: false,
          stopOnBondMaxLevel: false,
          verifySkillActivation: false,
        };
      }
      if (cmd === "set_support_ce_full_gate_threshold") {
        return {
          noblePhantasmDetectionMode: "card",
          supportCeThreshold: 0.7,
          supportCeFullGateThreshold: 0.55,
          supportMlbIconThreshold: 0.7,
          supportBondIconThreshold: 0.7,
          stopOnBondLevelUp: false,
          stopOnBondMaxLevel: false,
          verifySkillActivation: false,
        };
      }
      if (cmd === "set_support_mlb_icon_threshold") {
        return {
          noblePhantasmDetectionMode: "card",
          supportCeThreshold: 0.7,
          supportCeFullGateThreshold: 0.6,
          supportMlbIconThreshold: 0.76,
          supportBondIconThreshold: 0.7,
          stopOnBondLevelUp: false,
          stopOnBondMaxLevel: false,
          verifySkillActivation: false,
        };
      }
      if (cmd === "set_support_bond_icon_threshold") {
        return {
          noblePhantasmDetectionMode: "card",
          supportCeThreshold: 0.7,
          supportCeFullGateThreshold: 0.6,
          supportMlbIconThreshold: 0.7,
          supportBondIconThreshold: 0.78,
          stopOnBondLevelUp: false,
          stopOnBondMaxLevel: false,
          verifySkillActivation: false,
        };
      }
      if (cmd === "set_stop_on_bond_level_up") {
        return {
          noblePhantasmDetectionMode: "card",
          supportCeThreshold: 0.7,
          supportCeFullGateThreshold: 0.6,
          supportMlbIconThreshold: 0.7,
          supportBondIconThreshold: 0.7,
          stopOnBondLevelUp: Boolean(argValue(args)),
          stopOnBondMaxLevel: false,
          verifySkillActivation: false,
        };
      }
      if (cmd === "set_stop_on_bond_max_level") {
        return {
          noblePhantasmDetectionMode: "card",
          supportCeThreshold: 0.7,
          supportCeFullGateThreshold: 0.6,
          supportMlbIconThreshold: 0.7,
          supportBondIconThreshold: 0.7,
          stopOnBondLevelUp: false,
          stopOnBondMaxLevel: Boolean(argValue(args)),
          verifySkillActivation: false,
        };
      }
      if (cmd === "set_auto_capture_bond_level_up") {
        return {
          autoCaptureBondLevelUp: Boolean(argValue(args)),
        };
      }
      if (cmd === "set_verify_skill_activation") {
        return {
          noblePhantasmDetectionMode: "card",
          supportCeThreshold: 0.7,
          supportCeFullGateThreshold: 0.6,
          supportMlbIconThreshold: 0.7,
          supportBondIconThreshold: 0.7,
          stopOnBondLevelUp: false,
          stopOnBondMaxLevel: false,
          verifySkillActivation: Boolean(argValue(args)),
        };
      }
      if (cmd === "set_enable_extra_class_filter") {
        return {
          enableExtraClassFilter: Boolean(argValue(args)),
        };
      }
      if (cmd === "set_unknown_screen_timeout_count") {
        return {
          unknownScreenTimeoutCount: Number(argValue(args)),
        };
      }
      if (cmd === "set_auto_capture_battle_result_loot") {
        return {
          imageRecognitionDebugMode: "disabled",
          autoCaptureBattleBeforeAttack: false,
          autoCaptureBattleResultLoot: Boolean(argValue(args)),
          autoCaptureSkillUseProbe: false,
          autoCaptureUnrecognizedCriticalChance: false,
          simulateStuckAttackSelection: false,
        };
      }
      if (cmd === "set_auto_capture_skill_use_probe") {
        return {
          imageRecognitionDebugMode: "disabled",
          autoCaptureBattleBeforeAttack: false,
          autoCaptureBattleResultLoot: false,
          autoCaptureSkillUseProbe: Boolean(argValue(args)),
          autoCaptureUnrecognizedCriticalChance: false,
          simulateStuckAttackSelection: false,
        };
      }
      if (cmd === "set_auto_capture_unrecognized_critical_chance") {
        return {
          imageRecognitionDebugMode: "disabled",
          autoCaptureBattleBeforeAttack: false,
          autoCaptureBattleResultLoot: false,
          autoCaptureSkillUseProbe: false,
          autoCaptureUnrecognizedCriticalChance: Boolean(argValue(args)),
          simulateStuckAttackSelection: false,
        };
      }
      if (cmd === "set_simulate_stuck_attack_selection") {
        return {
          imageRecognitionDebugMode: "disabled",
          autoCaptureBattleBeforeAttack: false,
          autoCaptureBattleResultLoot: false,
          autoCaptureSkillUseProbe: false,
          autoCaptureUnrecognizedCriticalChance: false,
          simulateStuckAttackSelection: Boolean(argValue(args)),
        };
      }
      if (cmd === "set_auto_capture_battle_before_attack") {
        return {
          imageRecognitionDebugMode: "disabled",
          autoCaptureBattleBeforeAttack: Boolean(argValue(args)),
          autoCaptureBattleResultLoot: false,
          autoCaptureSkillUseProbe: false,
          autoCaptureUnrecognizedCriticalChance: false,
          simulateStuckAttackSelection: false,
        };
      }
      if (cmd === "set_image_recognition_debug_mode") {
        return {
          imageRecognitionDebugMode: argValue(args),
          sequenceRecognitionDebugMode: "disabled",
          autoCaptureBattleBeforeAttack: false,
          autoCaptureBattleResultLoot: false,
          autoCaptureSkillUseProbe: false,
          autoCaptureUnrecognizedCriticalChance: false,
          simulateStuckAttackSelection: false,
        };
      }
      if (cmd === "set_sequence_recognition_debug_mode") {
        return {
          imageRecognitionDebugMode: "disabled",
          sequenceRecognitionDebugMode: argValue(args),
          autoCaptureBattleBeforeAttack: false,
          autoCaptureBattleResultLoot: false,
          autoCaptureSkillUseProbe: false,
          autoCaptureUnrecognizedCriticalChance: false,
          simulateStuckAttackSelection: false,
        };
      }
      return null;
    });
  });


  it("closes a dropdown with Escape before exiting the page", async () => {
    const onOpenChange = vi.fn();
    const user = userEvent.setup();
    renderWithTheme(<SettingsPage open section="basic" onOpenChange={onOpenChange} onSectionChange={vi.fn()} />);
    expect(screen.getByRole("button", { name: "关闭设置" })).toHaveFocus();
    await user.click(await screen.findByRole("combobox", { name: "御主性别" }));
    expect(screen.getByRole("listbox")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(onOpenChange).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });


  it("hides application debug settings in a stable release", async () => {
    vi.stubEnv("DEV", false);
    vi.doMock("../../../../src-tauri/tauri.conf.json", () => ({ version: "0.33.0" }));
    vi.resetModules();
    const { SettingsPage: ProductionSettingsPage } = await import("../SettingsPage");

    renderWithTheme(
      <ProductionSettingsPage
        open
        section="debug"
        onOpenChange={vi.fn()}
        onSectionChange={vi.fn()}
      />
    );

    expect(screen.queryByRole("button", { name: "应用调试" })).not.toBeInTheDocument();
    expect(screen.queryByText("点击攻击前自动截图")).not.toBeInTheDocument();
    expect(screen.queryByText("自动截图战利品页面")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "基础设置" })).toBeInTheDocument();
    expect(await screen.findByRole("heading", { name: "外观" })).toBeInTheDocument();
  });

  it("shows the application debug warning and reloads a saved setting in Beta", async () => {
    vi.stubEnv("DEV", false);
    vi.doMock("../../../../src-tauri/tauri.conf.json", () => ({ version: "0.33.0-beta.148" }));
    vi.resetModules();
    const { SettingsPage: BetaSettingsPage } = await import("../SettingsPage");
    const defaultInvoke = vi.mocked(invoke).getMockImplementation()!;
    let autoCaptureBattleBeforeAttack = false;
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "set_auto_capture_battle_before_attack") {
        autoCaptureBattleBeforeAttack = Boolean(argValue(args));
      }
      if (command === "get_debug_settings" || command === "set_auto_capture_battle_before_attack") {
        return { autoCaptureBattleBeforeAttack };
      }
      return defaultInvoke(command, args);
    });
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness Page={BetaSettingsPage} />);

    const openDebug = screen.getByRole("button", { name: "应用调试" });
    await user.click(openDebug);
    const page = within(screen.getByRole("region", { name: "应用调试内容" }));
    const capture = page.getByRole("switch", { name: "点击攻击前自动截图" });
    expect(capture).not.toBeChecked();
    const warning = page.getByRole("note");
    expect(warning).toHaveTextContent("此处为开发者选项，请勿更改。");
    expect(capture.compareDocumentPosition(warning) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    await user.click(capture);
    expect(await page.findByText("已保存")).toBeInTheDocument();
    expect(capture).toBeChecked();

    await user.click(screen.getByRole("button", { name: "基础设置" }));
    await user.click(openDebug);
    await waitFor(() => expect(screen.getByRole("switch", { name: "点击攻击前自动截图" })).toBeChecked());
  });

  it("loads and saves debug settings from the debug page", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="debug" />);

    expect(await screen.findByText("自动截图战利品页面")).toBeInTheDocument();
    expect(screen.getByText("图像识别调试")).toBeInTheDocument();
    expect(screen.getByText("完整数字识别调试")).toBeInTheDocument();
    expect(screen.getByText("点击攻击前自动截图")).toBeInTheDocument();
    expect(screen.queryByRole("switch", { name: "无法识别画面超时时截图" })).not.toBeInTheDocument();
    expect(screen.getByText("保存技能确认 probe 截图")).toBeInTheDocument();
    expect(screen.getByText("暴击率无法识别时截图")).toBeInTheDocument();
    expect(screen.getByText("测试选卡卡住恢复")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("get_debug_settings");

    await user.click(screen.getByRole("combobox", { name: "图像识别调试" }));
    await user.click(await screen.findByRole("option", { name: "影子模式" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_image_recognition_debug_mode", {
        value: "shadow",
      });
    });

    await user.click(screen.getByRole("combobox", { name: "完整数字识别调试" }));
    await user.click(await screen.findByRole("option", { name: "影子模式" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_sequence_recognition_debug_mode", {
        value: "shadow",
      });
    });

    await user.click(screen.getByRole("switch", { name: "点击攻击前自动截图" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_auto_capture_battle_before_attack", {
        value: true,
      });
    });

    await user.click(screen.getByRole("switch", { name: "自动截图战利品页面" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_auto_capture_battle_result_loot", {
        value: true,
      });
    });

    await user.click(screen.getByRole("switch", { name: "保存技能确认 probe 截图" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_auto_capture_skill_use_probe", {
        value: true,
      });
    });

    await user.click(screen.getByRole("switch", { name: "暴击率无法识别时截图" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_auto_capture_unrecognized_critical_chance", {
        value: true,
      });
    });

    await user.click(screen.getByRole("switch", { name: "测试选卡卡住恢复" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_simulate_stuck_attack_selection", {
        value: true,
      });
    });
    expect(await screen.findByText("已保存")).toBeInTheDocument();
  });


  it("loads and saves the support CE recognition threshold", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="recognition" />);

    expect(
      await screen.findByText("此处为全局设置；若只想针对某个队伍进行设置，请前往队伍设置页面。")
    ).toBeInTheDocument();

    const input = await screen.findByRole("spinbutton", {
      name: "助战礼装匹配阈值数值",
    });
    expect(input).toHaveValue(0.7);
    expect(screen.getAllByRole("spinbutton")).toHaveLength(4);
    expect(screen.queryByRole("slider")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "保存" })).not.toBeInTheDocument();

    await user.clear(input);
    await user.type(input, "0.65");

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_support_ce_threshold", {
        value: 0.65,
      });
    });
    expect(await screen.findByText("已保存")).toBeInTheDocument();
  });


  it("keeps NP-card detection as the default and can opt into gauge detection", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="advanced" />);

    const modeSelect = await screen.findByRole("combobox", { name: "宝具识别" });
    expect(modeSelect).toHaveTextContent("指令卡识别");
    expect(screen.getByText("控制达·芬奇工房使用的宝具状态识别方式"))
      .toBeInTheDocument();

    await user.click(modeSelect);
    const options = await screen.findAllByRole("option");
    expect(options.map((option) => option.textContent?.trim())).toEqual([
      "指令卡识别",
      "宝具条识别（选卡前）",
      "宝具条识别（选卡时）",
    ]);

    await user.click(screen.getByText("宝具条识别（选卡时）"));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_noble_phantasm_detection_mode", {
        value: "gauge",
      });
    });
  });


  it("loads bond auto-stop switches disabled by default", async () => {
    renderWithTheme(<SettingsHarness initialSection="basic" />);

    expect(await screen.findByRole("switch", { name: "升级自动停止" })).not.toBeChecked();
    expect(screen.getByRole("switch", { name: "满级自动停止" })).not.toBeChecked();
    expect(screen.getByRole("switch", { name: "自动截图" })).not.toBeChecked();
  });


  it("saves automatic bond level-up screenshots", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="basic" />);

    const captureSwitch = await screen.findByRole("switch", { name: "自动截图" });
    await user.click(captureSwitch);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_auto_capture_bond_level_up", { value: true });
    });
    expect(screen.getByRole("switch", { name: "自动截图" })).toBeChecked();
  });


  it("opens the bond level-up screenshot folder", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="basic" />);

    await user.click(await screen.findByRole("button", { name: "打开截图文件夹" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("open_bond_level_up_screenshot_folder");
    });
    expect(await screen.findByText("已打开截图文件夹")).toBeInTheDocument();
  });


  it("enabling bond max auto-stop disables bond level-up auto-stop with a tooltip", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="basic" />);

    await screen.findByRole("switch", { name: "升级自动停止" });
    const maxSwitch = screen.getByRole("switch", { name: "满级自动停止" });

    await user.click(maxSwitch);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_stop_on_bond_max_level", {
        value: true,
      });
    });
    const levelUpSwitch = screen.getByRole("switch", { name: "升级自动停止" });
    expect(levelUpSwitch).not.toBeChecked();
    expect(levelUpSwitch).toBeDisabled();
    expect(screen.getByRole("switch", { name: "满级自动停止" })).toBeChecked();

    await user.hover(levelUpSwitch.parentElement ?? levelUpSwitch);

    expect(
      await screen.findAllByText("牵绊满级自动停止已开启；关闭满级开关后可修改此项")
    ).not.toHaveLength(0);
  });


  it("saves bond level-up auto-stop without changing bond max auto-stop", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="basic" />);

    const levelUpSwitch = await screen.findByRole("switch", { name: "升级自动停止" });
    const maxSwitch = screen.getByRole("switch", { name: "满级自动停止" });
    expect(levelUpSwitch).not.toBeChecked();
    expect(maxSwitch).not.toBeChecked();

    await user.click(levelUpSwitch);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_stop_on_bond_level_up", {
        value: true,
      });
    });
    expect(screen.getByRole("switch", { name: "升级自动停止" })).toBeChecked();
    expect(screen.getByRole("switch", { name: "满级自动停止" })).not.toBeChecked();
  });


  it("saves support CE icon recognition thresholds", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="recognition" />);

    const mlbInput = await screen.findByRole("spinbutton", {
      name: "满破图标匹配阈值数值",
    });
    await user.clear(mlbInput);
    await user.type(mlbInput, "0.76");

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_support_mlb_icon_threshold", {
        value: 0.76,
      });
    });

    const bondInput = screen.getByRole("spinbutton", {
      name: "牵绊图标匹配阈值数值",
    });
    await user.clear(bondInput);
    await user.type(bondInput, "0.78");

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_support_bond_icon_threshold", {
        value: 0.78,
      });
    });
  });


  it("saves the support CE full-match gate threshold", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="recognition" />);

    const input = await screen.findByRole("spinbutton", {
      name: "完整匹配兜底阈值数值",
    });
    expect(input).toHaveValue(0.6);

    await user.clear(input);
    await user.type(input, "0.55");

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_support_ce_full_gate_threshold", {
        value: 0.55,
      });
    });
  });


  it("saves the global skill activation verification toggle", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="advanced" />);

    const toggle = await screen.findByRole("switch", { name: "技能使用确认" });
    expect(toggle).not.toBeChecked();

    await user.click(toggle);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_verify_skill_activation", {
        value: true,
      });
    });
    expect(screen.getByRole("switch", { name: "技能使用确认" })).toBeChecked();
  });
});
