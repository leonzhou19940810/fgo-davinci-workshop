import type { AssetBundleStatus } from "../../../../types/assets";
import type { ExportableConfigs } from "../../../../types/dataManagement";
import type { Project } from "../../../../types/project";
import type { SelfCheckStatus } from "../../../../types/selfCheck";



export const selfCheckStatus: SelfCheckStatus = {
  appVersion: "0.5.4",
  cvRuntimeVersion: "2026.05.08-runtime1",
  cvRuntimeInstalled: true,
  assetVersion: 2,
  appAssetsVersion: 2,
  servants: { entries: 3, hasImage: true, hasJson: true },
  ces: { entries: 5, hasImage: true, hasJson: false },
  templates: [
    { server: "JP", checked: 120, errors: [] },
    { server: "CN", checked: 90, errors: ["模板缺失: button_notification"] },
  ],
};



export const importedProject: Project = {
  id: "imported-1",
  name: "导入配置",
  advancedMode: false,
  slots: [],
};

export const exportableConfigs: ExportableConfigs = {
  sections: [
    {
      groupId: null,
      name: "未分组",
      configs: [
        { id: "project-1", name: "第一套", advancedMode: false, battleSceneCount: 1, advancedBattleSceneCount: 0 },
        { id: "project-2", name: "第二套", advancedMode: true, battleSceneCount: 0, advancedBattleSceneCount: 2 },
      ],
    },
  ],
  catalogWarning: null,
};

export const groupedExportableConfigs: ExportableConfigs = {
  sections: [
    {
      groupId: null,
      name: "未分组",
      configs: [
        { id: "project-4", name: "第四套", advancedMode: false, battleSceneCount: 0, advancedBattleSceneCount: 0 },
      ],
    },
    {
      groupId: "weekly",
      name: "周回",
      configs: [
        { id: "project-2", name: "第二套", advancedMode: true, battleSceneCount: 0, advancedBattleSceneCount: 2 },
        { id: "project-1", name: "第一套", advancedMode: false, battleSceneCount: 1, advancedBattleSceneCount: 0 },
      ],
    },
    {
      groupId: "event",
      name: "活动",
      configs: [
        { id: "project-3", name: "第三套", advancedMode: false, battleSceneCount: 0, advancedBattleSceneCount: 0 },
      ],
    },
  ],
  catalogWarning: null,
};



export function argValue(args: unknown) {
  return typeof args === "object" && args != null && "value" in args
    ? (args as { value?: unknown }).value
    : undefined;
}



export function resourceAssetStatus(version: number): AssetBundleStatus {
  const updateAvailable = version < 2;
  return {
    installed: !updateAvailable,
    importedServants: true,
    importedCraftEssences: true,
    servantFiles: 12,
    craftEssenceFiles: 8,
    installDir: "/tmp/mash-assets",
    currentVersion: version,
    appAssetsVersion: 2,
    remoteLatestVersion: null,
    remoteLatestBaseVersion: null,
    targetVersion: updateAvailable ? 2 : null,
    updateAvailable,
    updateDownloadSize: 0,
    updatePlan: updateAvailable ? "pending" : "none",
    latestUrl: "https://mash.xiaotongx.com/mash/assets/latest.json",
    remoteManifestUrl: null,
    updateCheckError: null,
  };
}
