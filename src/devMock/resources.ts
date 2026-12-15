import { devState } from "./state";

export async function invokeResourcesMock<T>(cmd: string): Promise<T> {
  switch (cmd) {
    case "get_resource_storage_info":
      return { effectiveRoot: "/dev", defaultRoot: "/dev", isCustom: false, installDir: null,
        assetsBytes: 0, runtimeBytes: 0 } as T;
    case "set_resource_storage_root":
      return null as T;
    case "pick_asset_bundle":
    case "pick_runtime_bundle":
    case "get_servant_portrait_path":
    case "get_servant_face_path":
    case "get_craft_essence_card_path":
    case "get_template_asset_path":
      return null as T;
    case "get_skill_icon_paths":
      return [{ path: null, name: "" }, { path: null, name: "" }, { path: null, name: "" }] as T;
    case "get_append_skill_icon_paths":
      return Array.from({ length: 5 }, () => ({ path: null, name: "" })) as T;
    case "get_command_spell_icon_paths":
      return [{ path: null, name: "宝具解放" }, { path: null, name: "灵基修复" }] as T;
    case "get_attack_card_icon_paths":
      return ["宝具", "红卡", "蓝卡", "绿卡", "任意"].map(name => ({ path: null, name })) as T;
    case "get_runtime_status":
      return {
        requiredRuntimeVersion: "2026.05.08-runtime1",
        installedRuntimeVersion: null,
        runtimeInstalled: devState.commandPreview,
        installed: devState.commandPreview,
        platform: "darwin-aarch64",
        runtimeDownloadUrl:
          "https://cdn.example.com/mash-cv-runtime-darwin-aarch64-v2026.05.08-runtime1.zip",
        runtimeExpectedSha256:
          "0000000000000000000000000000000000000000000000000000000000000000",
        runtimeInstallDir: "/dev/runtime/mash-cv/runtime/2026.05.08-runtime1",
        executablePath:
          "/dev/runtime/mash-cv/runtime/2026.05.08-runtime1/mash-cv-runtime/mash-cv",
      } as T;
    case "get_asset_bundle_status":
      return {
        installed: devState.commandPreview,
        importedServants: false,
        importedCraftEssences: false,
        servantFiles: 0,
        craftEssenceFiles: 0,
        installDir: "/dev/mash-assets",
        currentVersion: null,
        appAssetsVersion: 2,
        remoteLatestVersion: null,
        remoteLatestBaseVersion: null,
        targetVersion: 2,
        updateAvailable: true,
        updateDownloadSize: 0,
        updatePlan: "pending",
        latestUrl: "https://mash.xiaotongx.com/mash/assets/latest.json",
        remoteManifestUrl: null,
        updateCheckError: null,
      } as T;
    case "get_self_check_status":
      return {
        appVersion: "0.5.4",
        cvRuntimeVersion: "2026.05.08-runtime1",
        templates: [
          { server: "JP", checked: 180, errors: [] },
          { server: "CN", checked: 150, errors: [] },
        ],
        cvRuntimeInstalled: false,
        assetVersion: null,
        appAssetsVersion: 2,
        servants: { entries: 0, hasImage: false, hasJson: false },
        ces: { entries: 0, hasImage: false, hasJson: false },
      } as T;
    case "import_asset_bundle":
      return {
        importedServants: false,
        importedCraftEssences: false,
        servantFiles: 0,
        craftEssenceFiles: 0,
        installDir: "/dev/mash-assets",
      } as T;
    case "download_asset_bundles":
      return {
        installed: true,
        installedVersion: 2,
        plan: "base",
        servantFiles: 0,
        craftEssenceFiles: 0,
        installDir: "/dev/mash-assets",
      } as T;
    case "cancel_asset_operation":
      return null as T;
    case "import_runtime_bundle":
      return {
        installedKind: "runtime",
        installedVersion: "2026.05.08-runtime1",
        platform: "darwin-aarch64",
        installDir: "/dev/runtime/mash-cv/runtime/2026.05.08-runtime1",
        executablePath:
          "/dev/runtime/mash-cv/runtime/2026.05.08-runtime1/mash-cv-runtime/mash-cv",
      } as T;
    case "download_runtime_bundles":
      return {
        installed: [
          {
            installedKind: "runtime",
            installedVersion: "2026.05.08-runtime1",
            platform: "darwin-aarch64",
            installDir: "/dev/runtime/mash-cv/runtime/2026.05.08-runtime1",
            executablePath:
              "/dev/runtime/mash-cv/runtime/2026.05.08-runtime1/mash-cv-runtime/mash-cv",
          },
        ],
      } as T;
    case "debug_list_servant_assets":
      return devState.servants.map((servant) => servant.id) as T;
    default: throw new Error(`开发模式暂未模拟 Tauri 命令：${cmd}`);
  }
}
