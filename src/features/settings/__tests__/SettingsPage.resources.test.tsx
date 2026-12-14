
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { listen, type Event } from "@tauri-apps/api/event";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { SettingsPage } from "../SettingsPage";
import type { AssetBundleImportResult, AssetDownloadProgress } from "../../../types/assets";



import { selfCheckStatus } from "./helpers/SettingsPageFixtures";

import { argValue } from "./helpers/SettingsPageFixtures";

import { SettingsHarness } from "./helpers/SettingsPageHarness";

import { resourceAssetStatus } from "./helpers/SettingsPageFixtures";

describe("SettingsPage", () => {

  afterEach(() => {
    vi.mocked(listen).mockImplementation(async () => () => {});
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


  it("switches to resource management from the left navigation", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_self_check_status") return selfCheckStatus;
      if (cmd === "get_runtime_status") return { installed: true, installedRuntimeVersion: "0.2.0" };
      if (cmd === "get_asset_bundle_status") return resourceAssetStatus(2);
      return null;
    });
    renderWithTheme(<SettingsHarness />);

    await user.click(screen.getByRole("button", { name: "资源管理" }));

    const runtime = within(await screen.findByRole("region", { name: "CV 运行时" }));
    expect(await runtime.findByText("已安装 · v0.2.0")).toBeVisible();
    expect(runtime.getByRole("button", { name: "重新下载" })).toBeVisible();
    expect(runtime.getByRole("button", { name: "从本地导入" })).toBeVisible();

    const assets = within(screen.getByRole("region", { name: "素材包" }));
    expect(assets.getByText("已安装 · v2")).toBeVisible();
    expect(assets.getByText("从者 12 个文件 · 礼装 8 个文件")).toBeVisible();
    expect(assets.getByRole("button", { name: "重新下载" })).toBeVisible();
    expect(assets.getByRole("button", { name: "从本地导入" })).toBeVisible();
  });

  it("replaces the asset update action with cancellation and shows progress in the resource row", async () => {
    let reportProgress!: (event: Event<AssetDownloadProgress>) => void;
    vi.mocked(listen).mockImplementation(async (name, handler) => {
      if (name === "asset-download-progress") {
        reportProgress = handler as typeof reportProgress;
      }
      return () => {};
    });
    let rejectDownload!: (reason: unknown) => void;
    const download = new Promise<never>((_resolve, reject) => {
      rejectDownload = reject;
    });
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return { installed: true, installedRuntimeVersion: "0.2.0" };
      if (cmd === "get_asset_bundle_status") {
        return { ...resourceAssetStatus(1), updateDownloadSize: 20 * 1024 * 1024 };
      }
      if (cmd === "download_asset_bundles") return download;
      if (cmd === "cancel_asset_operation") rejectDownload("下载已取消");
      return null;
    });
    const user = userEvent.setup();

    renderWithTheme(<SettingsHarness initialSection="resources" />);
    const assets = within(screen.getByRole("region", { name: "素材包" }));
    expect(await assets.findByText(/v1 → v2 · 20.0 MB/)).toBeVisible();
    await user.click(assets.getByRole("button", { name: "在线更新" }));

    expect(assets.getByRole("button", { name: "取消下载" })).toBeEnabled();
    expect(assets.queryByRole("button", { name: /在线更新|下载中/ })).not.toBeInTheDocument();
    expect(assets.getByRole("progressbar", { name: "素材包下载进度" })).not.toHaveAttribute("value");
    act(() => reportProgress({
      event: "asset-download-progress",
      id: 1,
      payload: {
        kind: "素材包",
        phase: "downloading",
        downloadedBytes: 10 * 1024 * 1024,
        totalBytes: 20 * 1024 * 1024,
        bytesPerSecond: null,
        etaSeconds: null,
      },
    }));
    expect(assets.getByRole("progressbar", { name: "素材包下载进度" })).toHaveAttribute("value", "50");
    expect(assets.getByText("正在下载 素材包：10.0 MB / 20.0 MB")).toBeVisible();
    await user.click(assets.getByRole("button", { name: "取消下载" }));

    expect(invoke).toHaveBeenCalledWith("cancel_asset_operation");
    expect(await assets.findByText("在线更新已取消。")).toBeVisible();
    expect(assets.queryByRole("progressbar")).not.toBeInTheDocument();
    expect(assets.getByRole("button", { name: "在线更新" })).toBeEnabled();
  });

  it("shows CV runtime download progress without a download status button", async () => {
    let finishDownload!: () => void;
    const download = new Promise((resolve) => {
      finishDownload = () => resolve({ installed: [] });
    });
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return { installed: true, installedRuntimeVersion: "0.2.0" };
      if (cmd === "get_asset_bundle_status") return resourceAssetStatus(2);
      if (cmd === "download_runtime_bundles") return download;
      return null;
    });
    const user = userEvent.setup();

    renderWithTheme(<SettingsHarness initialSection="resources" />);
    const runtime = within(screen.getByRole("region", { name: "CV 运行时" }));
    await runtime.findByText("已安装 · v0.2.0");
    await user.click(runtime.getByRole("button", { name: "重新下载" }));

    expect(invoke).toHaveBeenCalledWith("download_runtime_bundles", { force: true });
    expect(runtime.getByRole("progressbar", { name: "CV 运行时下载进度" })).toBeVisible();
    expect(runtime.queryByRole("button", { name: /下载中|重新下载/ })).not.toBeInTheDocument();

    finishDownload();
    expect(await runtime.findByText("CV 运行时已是最新。")).toBeVisible();
    expect(runtime.queryByRole("progressbar")).not.toBeInTheDocument();
    expect(runtime.getByRole("button", { name: "重新下载" })).toBeEnabled();
  });


  it("blocks exit during import and allows leaving with an update pending", async () => {
    const onOpenChange = vi.fn();
    const onSectionChange = vi.fn();
    let installedVersion = 2;
    let finishImport!: () => void;
    const importPromise = new Promise<AssetBundleImportResult>((resolve) => {
      finishImport = () => {
        installedVersion = 1;
        resolve({
          installedVersion: 1,
          importedServants: true,
          importedCraftEssences: true,
          servantFiles: 12,
          craftEssenceFiles: 8,
          installDir: "/tmp/mash-assets",
        });
      };
    });
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return { installed: true };
      if (cmd === "get_asset_bundle_status") return resourceAssetStatus(installedVersion);
      if (cmd === "pick_asset_bundle") return ["/tmp/mash-assets-v1.zip"];
      if (cmd === "import_asset_bundle") return importPromise;
      if (cmd === "download_asset_bundles") {
        installedVersion = 2;
        return {
          installed: true,
          installedVersion: 2,
          plan: "patch",
          servantFiles: 12,
          craftEssenceFiles: 8,
          installDir: "/tmp/mash-assets",
        };
      }
      return null;
    });
    const user = userEvent.setup();

    renderWithTheme(
      <SettingsPage
        open
        section="resources"
        onOpenChange={onOpenChange}
        onSectionChange={onSectionChange}
      />
    );

    const close = await screen.findByRole("button", { name: "关闭设置" });
    await waitFor(() => expect(close).toBeEnabled());
    const assets = within(screen.getByRole("region", { name: "素材包" }));
    await user.click(assets.getByRole("button", { name: "从本地导入" }));

    expect(await assets.findByRole("button", { name: "取消导入" })).toBeInTheDocument();
    expect(close).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(onOpenChange).not.toHaveBeenCalled();

    finishImport();
    expect(await assets.findByText(/v1 → v2/)).toBeInTheDocument();
    await waitFor(() => expect(close).toBeEnabled());
    expect(screen.getByRole("button", { name: "基础设置" })).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "在线更新" }));
    await waitFor(() => expect(close).toBeEnabled());
    await user.click(close);

    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onSectionChange).not.toHaveBeenCalled();
  });
});
