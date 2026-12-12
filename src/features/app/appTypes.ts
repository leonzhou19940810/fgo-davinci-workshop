import {
  type ActionLogMeta,
  type AttackLogMeta,
  type LogLevel
} from "../../operationLog";
import {
  type MysticCodeGender
} from "../../types/appUiSettings";
import type { AutomationStatus } from "../../types/automation";
import type { AppColorTheme, AppTheme, AppThemePreference } from "../../types/theme";

// The battle flow remains 队伍设置 → 指令设置 → 运行设置.
// Home is an optional entry point for battle and the standalone tools;
// `debug` remains an out-of-band view.
export type View =

    | "home"
    | "team"
    | "command"
    | "battle"
    | "enhancement"
    | "craftEssenceEnhancement"
    | "friendPointSummon"
    | "lotteryDraw"
    | "questGuide"
    | "scheduler"
    | "rankUpQuest"
    | "interlude"
    | "packetCapture"
    | "chaldea"
    | "debug"
  ;

export interface AutomationEvent {
  state: string;
  status: AutomationStatus;
  currentScreen: string;
  message: string;
  level: LogLevel;
  attack?: AttackLogMeta | null;
  action?: ActionLogMeta | null;
}

export interface OperationDebugEvent {
  message: string;
}

export interface AppProps {
  theme: AppTheme;
  themePreference: AppThemePreference;
  onThemeChange: (theme: AppThemePreference) => void;
  colorTheme?: AppColorTheme;
  colorThemeError?: string;
  onColorThemeReload?: () => Promise<void>;
  onColorThemeChange?: (value: AppColorTheme) => Promise<void>;
  mysticCodeGender?: MysticCodeGender;
  onMysticCodeGenderChange?: (gender: MysticCodeGender) => void;
  startupReady?: boolean;
}

export function localDateKey(date: Date): string {
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}
