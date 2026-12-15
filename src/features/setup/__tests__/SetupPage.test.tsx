import { describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { SettingsResourcesPage } from "../../settings/SettingsResourcesPage";
import { SetupPage } from "../SetupPage";
import type { AssetBundleStatus } from "../../../types/assets";
import type { RuntimeStatus } from "../../../types/runtime";

function runtimeStatus(installed: boolean): RuntimeStatus {
  return {
    requiredRuntimeVersion: "2026.05.08-runtime1",
    installedRuntimeVersion: installed ? "2026.05.08-runtime1" : null,
    runtimeInstalled: installed,
    installed,
    platform: "darwin-aarch64",
    runtimeDownloadUrl: "https://cdn.example.com/runtime.zip",
    runtimeExpectedSha256: "runtime-sha",
    runtimeInstallDir: "/tmp/runtime/base",
    executablePath: "/tmp/runtime/base/mash-cv-runtime/mash-cv",
  };
}

function assetStatus(installed: boolean): AssetBundleStatus {
  return {
    installed,
    importedServants: installed,
    importedCraftEssences: installed,
    servantFiles: installed ? 12 : 0,
    craftEssenceFiles: installed ? 8 : 0,
    installDir: "/tmp/mash-assets",
    currentVersion: installed ? 2 : null,
    appAssetsVersion: 2,
    remoteLatestVersion: null,
    remoteLatestBaseVersion: null,
    targetVersion: null,
    updateAvailable: false,
    updateDownloadSize: 0,
    updatePlan: "none",
    latestUrl: "https://mash.xiaotongx.com/mash/assets/latest.json",
    remoteManifestUrl: null,
    updateCheckError: null,
  };
}

function staleAssetStatus(): AssetBundleStatus {
  return {
    ...assetStatus(false),
    importedServants: true,
    importedCraftEssences: true,
    servantFiles: 12,
    craftEssenceFiles: 8,
    currentVersion: 1,
    targetVersion: 2,
    updateAvailable: true,
    updatePlan: "pending",
  };
}

describe("SetupPage", () => {
  it("completes setup after importing the missing runtime locally", async () => {
    const onReady = vi.fn();
    let installed = false;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return runtimeStatus(installed);
      if (cmd === "get_asset_bundle_status") return assetStatus(true);
      if (cmd === "pick_runtime_bundle") return "/tmp/runtime.zip";
      if (cmd === "import_runtime_bundle") {
        installed = true;
        return {
          installedKind: "runtime",
          installedVersion: "2026.05.08-runtime1",
          platform: "darwin-aarch64",
          installDir: "/tmp/runtime",
          executablePath: "/tmp/runtime/mash-cv-runtime/mash-cv",
        };
      }
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<SetupPage onReady={onReady} />);

    await screen.findByText("需要安装 CV 运行时");
    const runtimeSection = screen.getByText("CV 运行时").closest(".setup-requirement");
    await user.click(within(runtimeSection as HTMLElement).getByRole("button", { name: "从本地导入" }));

    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1));
    expect(screen.getByText("CV 运行时已安装")).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("import_runtime_bundle", { zipPath: "/tmp/runtime.zip" });
  });

  it("calls onReady when runtime and assets are installed", async () => {
    const onReady = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return runtimeStatus(true);
      if (cmd === "get_asset_bundle_status") return assetStatus(true);
      return null;
    });

    renderWithTheme(<SetupPage onReady={onReady} />);

    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1));
  });

  it("shows setup requirements when anything is missing", async () => {
    const onReady = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return runtimeStatus(false);
      if (cmd === "get_asset_bundle_status") return assetStatus(false);
      return null;
    });

    renderWithTheme(<SetupPage onReady={onReady} />);

    expect(await screen.findByText("资源管理")).toBeInTheDocument();
    expect(screen.getByText("需要安装 CV 运行时")).toBeInTheDocument();
    expect(
      screen.getByText("需要下载包含 assets/servants 和 assets/ces 的素材包")
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "手动上传" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "手动导入" })).not.toBeInTheDocument();
    expect(onReady).not.toHaveBeenCalled();
  });

  it("keeps setup open when assets need a configured-version update", async () => {
    const onReady = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return runtimeStatus(true);
      if (cmd === "get_asset_bundle_status") return staleAssetStatus();
      return null;
    });

    renderWithTheme(<SetupPage onReady={onReady} />);

    expect(await screen.findByText("需要更新素材包 v1 → v2")).toBeInTheDocument();
    expect(onReady).not.toHaveBeenCalled();
  });

  it("keeps management mode open even when runtime and assets are installed", async () => {
    const onReady = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return runtimeStatus(true);
      if (cmd === "get_asset_bundle_status") return assetStatus(true);
      return null;
    });

    renderWithTheme(<SetupPage mode="manage" onReady={onReady} />);

    expect(await screen.findByText("资源管理")).toBeInTheDocument();
    expect(screen.getByText("CV 运行时已安装")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "手动上传" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "手动导入" })).not.toBeInTheDocument();
    expect(onReady).not.toHaveBeenCalled();
  });

  it("checks each resource status once when management mode mounts", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return runtimeStatus(true);
      if (cmd === "get_asset_bundle_status") return assetStatus(true);
      return null;
    });

    renderWithTheme(<SetupPage mode="manage" />);

    await screen.findByText("CV 运行时已安装");
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "get_runtime_status"))
      .toHaveLength(1);
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "get_asset_bundle_status"))
      .toHaveLength(1);
  });

  it("calls onBack from the management cancel button", async () => {
    const onBack = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return runtimeStatus(true);
      if (cmd === "get_asset_bundle_status") return assetStatus(true);
      return null;
    });
    const user = userEvent.setup();

    renderWithTheme(<SetupPage mode="manage" onBack={onBack} />);

    await user.click(await screen.findByRole("button", { name: "取消" }));

    expect(invoke).toHaveBeenCalledWith("cancel_resource_downloads");
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it("calls onBack from the management done button without cancelling downloads", async () => {
    const onBack = vi.fn();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "get_runtime_status") return runtimeStatus(true);
      if (cmd === "get_asset_bundle_status") return assetStatus(true);
      return null;
    });
    const user = userEvent.setup();

    renderWithTheme(<SetupPage mode="manage" onBack={onBack} />);

    await user.click(await screen.findByRole("button", { name: "完成" }));

    expect(invoke).not.toHaveBeenCalledWith("cancel_resource_downloads");
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it("allows management exit when an update is available but idle", async () => {
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "get_runtime_status") return Promise.resolve(runtimeStatus(true));
      if (cmd === "get_asset_bundle_status") return Promise.resolve(staleAssetStatus());
      return Promise.resolve(null);
    });

    renderWithTheme(<SetupPage mode="manage" onBack={vi.fn()} />);

    const done = await screen.findByRole("button", { name: "完成" });
    await waitFor(() => expect(done).toBeEnabled());
    expect(screen.getByRole("button", { name: "取消" })).toBeEnabled();
  });

  it("disables management exit while a resource download is running", async () => {
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    vi.mocked(invoke).mockImplementation((cmd: string) => {
      if (cmd === "get_runtime_status") return Promise.resolve(runtimeStatus(true));
      if (cmd === "get_asset_bundle_status") return Promise.resolve(assetStatus(true));
      if (cmd === "download_asset_bundles") return new Promise(() => {});
      return Promise.resolve(null);
    });
    const user = userEvent.setup();

    renderWithTheme(<SetupPage mode="manage" onBack={vi.fn()} />);

    const done = await screen.findByRole("button", { name: "完成" });
    expect(done).toBeEnabled();
    const assetSection = screen.getByText("素材包").closest(".setup-requirement");
    expect(assetSection).not.toBeNull();
    await user.click(within(assetSection as HTMLElement).getByRole("button", { name: "重新下载" }));

    expect(done).toBeDisabled();
    expect(screen.getByRole("button", { name: "取消" })).toBeDisabled();
    confirmSpy.mockRestore();
  });
});

describe("资源存储位置", () => {
  const defaults = {
    effectiveRoot: "/app/data", defaultRoot: "/app/data", isCustom: false,
    installDir: null, assetsBytes: 2 ** 30, runtimeBytes: 2 ** 20,
  };

  it("lets first launch pick a folder before downloading and cancel without changing paths", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_resource_storage_info") return defaults;
      if (cmd === "get_runtime_status") return runtimeStatus(false);
      if (cmd === "get_asset_bundle_status") return assetStatus(false);
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<SetupPage />);
    expect(await screen.findByText("/app/data")).toBeVisible();
    expect(screen.getByText(/1.00 GB.*1.0 MB/)).toBeVisible();
    expect(screen.queryByText("放到安装目录")).toBeNull();
    expect(screen.queryByText("恢复默认位置")).toBeNull();
    await user.click(screen.getByRole("button", { name: "选择文件夹" }));
    expect(invoke).toHaveBeenCalledWith("set_resource_storage_root", { mode: "custom", migrateExisting: true });
    expect(screen.getByText("/app/data")).toBeVisible();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd.startsWith("download_"))).toBe(false);
  });

  it("shows the portable option only when available and refreshes after changing back", async () => {
    const installDir = "D:/DaVinci/resources-data";
    let effectiveRoot = defaults.defaultRoot;
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_runtime_status") return runtimeStatus(true);
      if (cmd === "get_asset_bundle_status") return assetStatus(true);
      if (cmd === "set_resource_storage_root") {
        effectiveRoot = (args as { mode: string }).mode === "installDir" ? installDir : defaults.defaultRoot;
      }
      return { ...defaults, effectiveRoot, installDir, isCustom: effectiveRoot !== defaults.defaultRoot };
    });
    const user = userEvent.setup();
    renderWithTheme(<SettingsResourcesPage />);
    await user.click(await screen.findByText("放到安装目录"));
    expect(invoke).toHaveBeenCalledWith("set_resource_storage_root", { mode: "installDir", migrateExisting: true });
    expect(await screen.findByText(installDir)).toBeVisible();
    await user.click(screen.getByRole("checkbox", { name: "迁移已有资源" }));
    await user.click(screen.getByText("恢复默认位置"));
    expect(invoke).toHaveBeenCalledWith("set_resource_storage_root", { mode: "default", migrateExisting: false });
    expect(await screen.findByText("/app/data")).toBeVisible();
  });

  it("shows the dedicated directory returned by the native picker without accepting an IPC path", async () => {
    let effectiveRoot = defaults.defaultRoot;
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_runtime_status") return runtimeStatus(true);
      if (cmd === "get_asset_bundle_status") return assetStatus(true);
      if (cmd === "set_resource_storage_root") effectiveRoot = "/projects/davinci-resources";
      return { ...defaults, effectiveRoot, isCustom: effectiveRoot !== defaults.defaultRoot };
    });
    const user = userEvent.setup();
    renderWithTheme(<SettingsResourcesPage />);
    await screen.findByText("/app/data");
    expect(screen.getByText(/davinci-resources/)).toBeVisible();
    await user.click(screen.getByRole("checkbox", { name: "迁移已有资源" }));
    await user.click(screen.getByText("选择文件夹"));
    expect(invoke).toHaveBeenCalledWith("set_resource_storage_root", { mode: "custom", migrateExisting: false });
    expect(await screen.findByText("/projects/davinci-resources")).toBeVisible();
  });

  it("leaves failed moves recoverable from the original location", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_resource_storage_info") return defaults;
      if (cmd === "set_resource_storage_root") throw new Error("目标不可写");
      return null;
    });
    const user = userEvent.setup();
    renderWithTheme(<SettingsResourcesPage />);
    await screen.findByText("/app/data");
    await user.click(screen.getByText("选择文件夹"));
    expect(await screen.findByRole("alert")).toHaveTextContent("目标不可写");
    expect(screen.getByText("/app/data")).toBeVisible();
    expect(screen.getByRole("button", { name: "选择文件夹" })).toBeEnabled();
  });
});
