import { Update, type DownloadEvent } from "@tauri-apps/plugin-updater";
import { invoke } from "../../tauri";
import { UPDATE_CHECK_CANCELLED, type ApplicationUpdateCheckResult, type ApplicationUpdateInfo } from "../../types/applicationUpdate";

export { UPDATE_CHECK_CANCELLED };

export interface ApplicationUpdate extends ApplicationUpdateInfo {
  download?: (onEvent?: (event: DownloadEvent) => void) => Promise<void>;
  install?: () => Promise<void>;
  close: () => Promise<void>;
}

export async function checkApplicationUpdate(manual = true): Promise<ApplicationUpdate | null | typeof UPDATE_CHECK_CANCELLED> {
  const result = await invoke<ApplicationUpdateCheckResult>("check_application_update", { manual });
  if (result.status === "cancelled") return UPDATE_CHECK_CANCELLED;
  if (result.status === "upToDate") return null;
  const { rid, rawJson, version, currentVersion, body, source, canInstall, releaseUrl } = result;
  const info = { version, currentVersion, body, source, canInstall, releaseUrl };
  if (rid === null) {
    return { ...info, canInstall: false, close: async () => {} };
  }
  const update = new Update({ ...info, rid, rawJson });
  return {
    ...info,
    body: info.body ?? (typeof rawJson.notes === "string" ? rawJson.notes : undefined),
    download: (onEvent) => update.download(onEvent),
    install: () => update.install(),
    close: () => update.close(),
  };
}
