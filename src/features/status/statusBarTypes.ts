import type { ApplicationUpdateInfo } from "../../types/applicationUpdate";
import type {
  OperationLogEntry
} from "../../operationLog";
import { type AutomationStatus } from "../../types/automation";
import type {
  BattleDailyStatistics,
  BattleRunStatus,
} from "../../types/battleRunStatus";
import type { Servant } from "../../types/servant";
import { type Server } from "../../types/server";
import type { AppTheme, AppThemePreference } from "../../types/theme";

type LogLevel = "info" | "warn" | "debug" | "localDebug";

export interface AdbStatus {
  connected: boolean;
  deviceName: string | null;
  issue?: "multiple_devices" | "selected_offline" | "ldplayer_adb_disabled" | null;
  availableCount?: number;
  selectedSerial?: string | null;
  hint?: string | null;
}

export interface AdbDevicePreview {
  serial: string;
  description: string;
  previewPath: string;
  blackScreen?: boolean;
  selected: boolean;
  emulatorKind?: "mumu" | "ldplayer" | "bluestacks" | "other";
  emulatorLabel?: string | null;
  selectedMumu: boolean;
}

export interface AdbResetResult {
  serial: string;
  ok: boolean;
  message: string;
}

export interface AutomationStatusEvent {
  state: string;
  status: AutomationStatus;
}

export const POLL_INTERVAL_MS = 3000;

export interface StatusBarProps {
  navigationDisabled?: boolean;
  onOpenSettings?: () => void;
  /** Wired by `App.tsx` to switch the main view to the CV debug page.
   * Optional so existing tests (and any callers that don't need the
   * shortcut) can still mount `<StatusBar />` with no props. */
  onOpenDebug?: () => void;
  theme?: AppTheme;
  themePreference?: AppThemePreference;
  onThemeChange?: (theme: AppThemePreference) => void;
  onServerChange?: (server: Server) => void;
  operationLogs?: OperationLogEntry[];
  servants?: Servant[];
  operationLogOpen?: boolean;
  onOperationLogOpenChange?: (open: boolean) => void;
  battleRunStatus?: BattleRunStatus | null;
  battleDailyStatistics?: BattleDailyStatistics | null;
  battleRunStatusOpen?: boolean;
  onBattleRunStatusOpenChange?: (open: boolean) => void;
  onStopBattle?: () => void;
  availableUpdate?: ApplicationUpdateInfo | null;
  updateLogOpen?: boolean;
  onUpdateLogOpenChange?: (open: boolean) => void;
  updateInstallError?: string | null;
  updateChecking?: boolean;
  updateInstalling?: boolean;
  updateProgressText?: string | null;
  onInstallUpdate?: () => void;
  onLogEntry?: (message: string, level?: LogLevel) => void;
}
