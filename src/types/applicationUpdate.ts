export interface UpdateCheckPreferences {
  autoCheckOnStartup: boolean;
  dismissedVersion: string | null;
  lastCheckedAtMs: number | null;
}

export interface ApplicationUpdateInfo {
  version: string;
  currentVersion: string;
  body?: string;
  source: "updater" | "github";
  canInstall: boolean;
  releaseUrl: string;
}

export interface ApplicationUpdateMetadata extends ApplicationUpdateInfo {
  rid: number | null;
  rawJson: Record<string, unknown>;
}

export type ApplicationUpdateCheckResult =
  | ({ status: "update" } & ApplicationUpdateMetadata)
  | { status: "upToDate" }
  | { status: "cancelled" };

export const UPDATE_CHECK_CANCELLED = Symbol("UPDATE_CHECK_CANCELLED");
