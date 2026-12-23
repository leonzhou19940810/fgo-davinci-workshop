
import { afterEach,beforeEach,describe,expect,it,vi } from "vitest";

import { screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { renderWithTheme } from "../../../test/renderWithTheme";





import type { ExportableConfigs } from "../../../types/dataManagement";
import { argValue, exportableConfigs, groupedExportableConfigs, importedProject, selfCheckStatus } from "./helpers/SettingsPageFixtures";
import { SettingsHarness } from "./helpers/SettingsPageHarness";
describe("SettingsPage", () => {

  afterEach(() => {
    vi.unstubAllEnvs();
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


  it("runs self-check on entry and can run it again", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness />);

    expect(await screen.findByText("0.5.4")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("get_self_check_status");

    await user.click(screen.getByRole("button", { name: "重新自检" }));

    await waitFor(() => {
      expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "get_self_check_status"))
        .toHaveLength(2);
    });
  });


  it("shows template health and the failing template names", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness />);
    expect(await screen.findByText("识别模板")).toBeInTheDocument();
    expect(screen.getByText("日服 · 已检查 120 张")).toBeInTheDocument();
    expect(screen.getByText("国服 · 已检查 90 张")).toBeInTheDocument();
    expect(screen.getByText("正常")).toBeInTheDocument();
    expect(screen.getByText("1 项异常")).toBeInTheDocument();
    await user.click(screen.getByText("查看模板异常"));
    expect(screen.getByText("模板缺失: button_notification")).toBeVisible();
  });


  it("groups settings navigation and switches to data management", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness />);

    expect(screen.getByText("游戏")).toBeInTheDocument();
    expect(screen.getByText("应用")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "基础设置" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "阈值设置" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "应用调试" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "队伍管理" }));

    expect(await screen.findByRole("button", { name: "导入队伍" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "导出队伍" })).toBeInTheDocument();
  });


  it("opens account management from settings navigation", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness />);

    await user.click(screen.getByRole("button", { name: "账号管理" }));

    expect(screen.getByRole("button", { name: "账号管理", current: "page" })).toBeVisible();
    const content = screen.getByRole("region", { name: "账号管理内容" });
    expect(within(content).getByRole("button", { name: "新建账号配置" })).toBeVisible();
  });


  it("groups basic settings and opens advanced settings in the requested order", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="basic" />);

    const appearance = screen.getByRole("region", { name: "外观" });
    expect(within(appearance).getAllByRole("combobox").map((control) => control.getAttribute("aria-label")))
      .toEqual(["主题", "技能设置", "御主性别"]);
    const runtime = screen.getByRole("region", { name: "运行" });
    expect(within(runtime).getByRole("combobox", { name: "触控方式" })).toBeInTheDocument();
    expect(within(runtime).getByRole("combobox", { name: "自动展开" })).toBeInTheDocument();
    expect(within(runtime).getByRole("switch", { name: "额外职阶筛选" })).toBeInTheDocument();
    expect(within(runtime).getByText("此为国服特有功能").tagName).toBe("STRONG");
    const bond = screen.getByRole("region", { name: "牵绊" });
    expect(within(bond).getAllByRole("switch").map((control) => control.getAttribute("aria-label")))
      .toEqual(["自动截图", "升级自动停止", "满级自动停止"]);
    expect(screen.queryByRole("combobox", { name: "宝具识别" })).not.toBeInTheDocument();
    expect(screen.queryByRole("spinbutton", { name: "回复道具等待时长" })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "高级设置" }));
    const advanced = screen.getByRole("region", { name: "高级设置内容" });
    expect(within(advanced).getAllByRole("spinbutton").map((control) => control.getAttribute("aria-label")))
      .toEqual(["回复道具等待时长", "识别超时次数"]);
    expect(within(advanced).getByRole("combobox", { name: "宝具识别" })).toBeInTheDocument();
    expect(within(advanced).getAllByRole("switch").map((control) => control.getAttribute("aria-label")))
      .toEqual(["画面识别超时", "技能使用确认", "跳过出击前编队核对", "使用全列表 OCR"]);
    expect(screen.queryByRole("region", { name: "外观" })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "基础设置" }));
    expect(screen.getByRole("region", { name: "外观" })).toBeInTheDocument();
  });


  it("offers gauge detection before attack with a dialogue warning", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="advanced" />);

    const modeSelect = await screen.findByRole("combobox", { name: "宝具识别" });
    await user.click(modeSelect);
    await user.click(await screen.findByText("宝具条识别（选卡前）"));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_noble_phantasm_detection_mode", {
        value: "gaugeBeforeAttack",
      });
    });
    expect(await screen.findByText("当前模式宝具条可能被从者台词遮挡，请在设置中关闭台词")).toBeInTheDocument();
    expect(
      await screen.findByRole("img", { name: "关闭战斗中宝具语音字幕的设置示例" })
    ).toBeInTheDocument();
  });


  it("saves the global Extra class filter toggle", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="basic" />);

    const toggle = await screen.findByRole("switch", {
      name: "额外职阶筛选",
    });
    expect(toggle).toBeChecked();

    await user.click(toggle);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_enable_extra_class_filter", {
        value: false,
      });
    });
    expect(
      screen.getByRole("switch", { name: "额外职阶筛选" })
    ).not.toBeChecked();
  });


  it("auto-saves the shared timeout count and disables the limit with a toggle", async () => {
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="advanced" />);

    const timeoutInput = await screen.findByRole("spinbutton", {
      name: "识别超时次数",
    });
    expect(timeoutInput).toHaveValue(100);
    expect(timeoutInput).toHaveAttribute("min", "50");
    expect(timeoutInput).toHaveAttribute("max", "1000");
    expect(
      screen.queryByRole("button", { name: "保存识别超时" })
    ).not.toBeInTheDocument();

    await user.clear(timeoutInput);
    await user.type(timeoutInput, "120");

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_unknown_screen_timeout_count", {
        value: 120,
      });
    });

    const timeoutLimit = screen.getByRole("switch", {
      name: "画面识别超时",
    });
    expect(timeoutLimit).toBeChecked();

    await user.click(timeoutLimit);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_unknown_screen_timeout_count", {
        value: 9999,
      });
    });
    expect(timeoutInput).toBeDisabled();

    await user.click(timeoutLimit);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("set_unknown_screen_timeout_count", {
        value: 120,
      });
    });
    expect(timeoutInput).toBeEnabled();
  });


  it("shows export configs and disables export after deselecting all", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "list_exportable_configs") {
        return exportableConfigs;
      }
      return null;
    });
    renderWithTheme(<SettingsHarness initialSection="dataManagement" />);

    await user.click(screen.getByRole("button", { name: "导出队伍" }));

    const ungroupedToggle = await screen.findByRole("button", { name: "展开 未分组" });
    expect(ungroupedToggle).toHaveAttribute("aria-expanded", "false");
    await user.click(ungroupedToggle);
    expect(await screen.findByText("第一套")).toBeInTheDocument();
    expect(screen.getByText("第二套")).toBeInTheDocument();
    expect(screen.queryByText(/普通指令/)).not.toBeInTheDocument();
    expect(screen.queryByText(/高级指令/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "导出" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "折叠 未分组" })).toHaveAttribute("aria-expanded", "true");

    await user.click(screen.getByRole("checkbox", { name: "全选" }));

    expect(screen.getByRole("button", { name: "导出" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "关闭" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    await user.click(screen.getByRole("button", { name: "导出队伍" }));
    expect(await screen.findByRole("button", { name: "展开 未分组" }))
      .toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("checkbox", { name: "第一套" })).not.toBeInTheDocument();
  });

  it("shows groups vertically in catalog order and lets each group collapse and expand", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "list_exportable_configs") return groupedExportableConfigs;
      return null;
    });
    renderWithTheme(<SettingsHarness initialSection="dataManagement" />);

    await user.click(screen.getByRole("button", { name: "导出队伍" }));
    const dialog = await screen.findByRole("dialog", { name: "导出队伍" });
    expect(
      Array.from(
        dialog.querySelectorAll(".settings-export-section[data-export-section]"),
        (section) => section.getAttribute("data-export-section"),
      ),
    ).toEqual(["ungrouped", "group:weekly", "group:event"]);
    for (const groupName of ["未分组", "周回", "活动"]) {
      expect(within(dialog).getByRole("button", { name: `展开 ${groupName}` }))
        .toHaveAttribute("aria-expanded", "false");
    }

    const weeklySection = dialog.querySelector<HTMLElement>('[data-export-section="group:weekly"]');
    expect(weeklySection).not.toBeNull();
    expect(
      within(weeklySection!).getAllByRole("checkbox").map((checkbox) => checkbox.getAttribute("aria-label")),
    ).toEqual(["周回 全选"]);
    const weeklySelection = within(dialog).getByRole("checkbox", { name: "周回 全选" });
    const weeklyToggle = within(dialog).getByRole("button", { name: "展开 周回" });
    expect(weeklySelection.compareDocumentPosition(weeklyToggle) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    const weeklyTeams = weeklySection!.querySelector(".settings-export-section-configs");
    expect(weeklyTeams).toHaveAttribute("hidden");
    await user.click(weeklyToggle);
    expect(within(dialog).getByRole("button", { name: "折叠 周回" })).toHaveAttribute("aria-expanded", "true");
    expect(within(weeklySection!).getAllByRole("checkbox").map((checkbox) => checkbox.getAttribute("aria-label")))
      .toEqual(["周回 全选", "第二套", "第一套"]);
    expect(within(weeklySection!).getByText("高级")).toBeInTheDocument();
    expect(within(dialog).getByRole("checkbox", { name: "第二套" })).toBeChecked();
    expect(within(dialog).getByRole("checkbox", { name: "第一套" })).toBeChecked();

    await user.click(within(dialog).getByRole("button", { name: "折叠 周回" }));
    expect(within(dialog).getByRole("button", { name: "展开 周回" })).toHaveAttribute("aria-expanded", "false");
    expect(weeklyTeams).toHaveAttribute("hidden");
    expect(within(dialog).queryByRole("checkbox", { name: "第二套" })).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "展开 周回" }));
    expect(within(dialog).getByRole("checkbox", { name: "第二套" })).toBeChecked();

    expect(within(dialog).queryByRole("checkbox", { name: "第三套" })).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "展开 活动" }));
    expect(within(dialog).getByRole("checkbox", { name: "第三套" })).toBeChecked();
    await user.click(within(dialog).getByRole("button", { name: "展开 未分组" }));
    expect(within(dialog).getByRole("checkbox", { name: "第四套" })).toBeChecked();
  });

  it("keeps teams selectable and reports when the group catalog cannot be read", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "list_exportable_configs") {
        return {
          sections: [{ groupId: null, name: "未分组", configs: exportableConfigs.sections[0].configs }],
          catalogWarning: "队伍分组读取失败，已暂按未分组显示。",
        } satisfies ExportableConfigs;
      }
      return null;
    });
    renderWithTheme(<SettingsHarness initialSection="dataManagement" />);

    await user.click(screen.getByRole("button", { name: "导出队伍" }));
    const dialog = await screen.findByRole("dialog", { name: "导出队伍" });

    expect(within(dialog).getByRole("status")).toHaveTextContent("队伍分组读取失败");
    await user.click(within(dialog).getByRole("button", { name: "展开 未分组" }));
    expect(within(dialog).getByRole("checkbox", { name: "第一套" })).toBeChecked();
    expect(within(dialog).getByRole("button", { name: "导出" })).toBeEnabled();
    await user.click(within(dialog).getByRole("checkbox", { name: "第一套" }));
    await user.click(within(dialog).getByRole("button", { name: "导出" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("export_configs", { projectIds: ["project-2"] });
    });
  });

  it("selects groups, reports partial selection, preserves choices, and exports only selected teams", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "list_exportable_configs") return groupedExportableConfigs;
      if (cmd === "export_configs") return { filePath: "/tmp/config.zip", exportedCount: 2 };
      return null;
    });
    renderWithTheme(<SettingsHarness initialSection="dataManagement" />);

    await user.click(screen.getByRole("button", { name: "导出队伍" }));
    const dialog = await screen.findByRole("dialog", { name: "导出队伍" });
    const globalSelection = within(dialog).getByRole("checkbox", { name: "全选" });
    expect(globalSelection).toBeChecked();
    await user.click(globalSelection);
    expect(within(dialog).getByRole("button", { name: "导出" })).toBeDisabled();

    await user.click(within(dialog).getByRole("checkbox", { name: "周回 全选" }));
    expect(within(dialog).queryByRole("checkbox", { name: "第二套" })).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "展开 周回" }));
    expect(within(dialog).getByRole("checkbox", { name: "第二套" })).toBeChecked();
    expect(within(dialog).getByRole("checkbox", { name: "周回 全选" })).toBeChecked();
    await user.click(within(dialog).getByRole("button", { name: "折叠 周回" }));
    expect(within(dialog).queryByRole("checkbox", { name: "第二套" })).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "展开 周回" }));
    expect(within(dialog).getByRole("checkbox", { name: "第二套" })).toBeChecked();
    await user.click(within(dialog).getByRole("checkbox", { name: "第二套" }));
    expect(within(dialog).getByRole("checkbox", { name: "周回 全选" })).toHaveAttribute("aria-checked", "mixed");

    await user.click(within(dialog).getByRole("button", { name: "展开 活动" }));
    await user.click(within(dialog).getByRole("checkbox", { name: "第三套" }));
    expect(within(dialog).getByRole("checkbox", { name: "第二套" })).not.toBeChecked();
    expect(within(dialog).getByRole("checkbox", { name: "第一套" })).toBeChecked();

    await user.click(within(dialog).getByRole("button", { name: "导出" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("export_configs", {
        projectIds: ["project-1", "project-3"],
      });
    });
  });


  it.each(["cancelled", "failed"] as const)("shows %s import feedback below the management actions", async (outcome) => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "pick_config_import_file") {
        if (outcome === "failed") throw new Error("文件读取失败");
        return null;
      }
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="dataManagement" />);
    await user.click(screen.getByRole("button", { name: "导入队伍" }));
    const feedback = await screen.findByRole(outcome === "failed" ? "alert" : "status");
    expect(feedback).toHaveTextContent(outcome === "failed" ? "导入失败：Error: 文件读取失败" : "已取消导入");
    const lastAction = screen.getByRole("button", { name: "导出队伍" });
    expect(lastAction.compareDocumentPosition(feedback) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });


  it.each([null, { exportedCount: 1, filePath: "/tmp/config.mashconfig.json" }])("shows export results in the footer", async (result) => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "list_exportable_configs") return exportableConfigs;
      if (cmd === "export_configs") return result;
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<SettingsHarness initialSection="dataManagement" />);
    await user.click(screen.getByRole("button", { name: "导出队伍" }));
    await user.click(await screen.findByRole("button", { name: "导出" }));
    const feedback = await screen.findByRole("status");
    expect(feedback).toHaveTextContent(result ? "已导出 1 个配置：/tmp/config.mashconfig.json" : "已取消导出");
    expect(screen.getByRole("button", { name: "导出队伍" }).compareDocumentPosition(feedback) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });


  it("previews import results and imports only selected configs", async () => {
    const user = userEvent.setup();
    const onProjectsImported = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "pick_config_import_file") return "/tmp/config.mashconfig.json";
      if (cmd === "preview_config_import") {
        return {
          fileName: "config.mashconfig.json",
          validConfigs: [
            {
              importKey: "0",
              sourceName: "第一套",
              targetName: "第一套（导入）",
              advancedMode: false,
              battleSceneCount: 1,
              advancedBattleSceneCount: 0,
            },
            {
              importKey: "1",
              sourceName: "第二套",
              targetName: "第二套（导入）",
              advancedMode: true,
              battleSceneCount: 0,
              advancedBattleSceneCount: 2,
            },
          ],
          invalidItems: [{ label: "第 2 项", reason: "配置结构无法识别" }],
        };
      }
      if (cmd === "import_configurations") {
        return { importedProjects: [importedProject] };
      }
      return null;
    });
    renderWithTheme(
      <SettingsHarness
        initialSection="dataManagement"
        onProjectsImported={onProjectsImported}
      />,
    );

    await user.click(screen.getByRole("button", { name: "导入队伍" }));

    expect(await screen.findByText("第一套 → 第一套（导入）")).toBeInTheDocument();
    expect(screen.getByText("第二套 → 第二套（导入）")).toBeInTheDocument();
    expect(screen.queryByText(/普通指令/)).not.toBeInTheDocument();
    expect(screen.queryByText(/高级指令/)).not.toBeInTheDocument();
    expect(screen.getByText("配置结构无法识别")).toBeInTheDocument();

    await user.click(screen.getByRole("checkbox", { name: /第二套/ }));
    await user.click(screen.getByRole("button", { name: "导入" }));

    await waitFor(() => {
      expect(onProjectsImported).toHaveBeenCalledWith([importedProject]);
    });
    expect(screen.queryByRole("button", { name: "导入" })).not.toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("已导入 1 个配置");
    expect(invoke).toHaveBeenCalledWith("import_configurations", {
      filePath: "/tmp/config.mashconfig.json",
      importKeys: ["0"],
    });
  });


  it("disables import when preview has no valid configs", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "pick_config_import_file") return "/tmp/config.mashconfig.json";
      if (cmd === "preview_config_import") {
        return {
          fileName: "config.mashconfig.json",
          validConfigs: [],
          invalidItems: [{ label: "第 1 项", reason: "配置结构无法识别" }],
        };
      }
      return null;
    });
    renderWithTheme(<SettingsHarness initialSection="dataManagement" />);

    await user.click(screen.getByRole("button", { name: "导入队伍" }));

    expect(await screen.findByText("没有可导入的配置。")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "导入" })).toBeDisabled();
  });
});
