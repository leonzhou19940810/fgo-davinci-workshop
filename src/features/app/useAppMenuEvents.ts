import { createContext, useCallback, useEffect, useRef, useState } from "react";
import { invoke, listen } from "../../tauri";
import { type SettingsSection } from "../settings/SettingsPage";
import type { UpdateCheckPreferences } from "../../types/applicationUpdate";

const UPDATE_INTERVAL_MS = 4 * 60 * 60 * 1000;

export const SettingsLockedReasonContext = createContext<string | undefined>(undefined);

export function useNavigationLocks() {
  const navigationLocksRef = useRef({ packetCapture: false, setupResources: false, settingsResources: false });
  const [settingsLockedReason, setSettingsLockedReason] = useState<string>();
  const setLock = useCallback((source: keyof typeof navigationLocksRef.current, locked: boolean) => {
    const locks = navigationLocksRef.current;
    locks[source] = locked;
    setSettingsLockedReason(locks.packetCapture
      ? "正在同步或抓包，停止后可打开设置"
      : locks.setupResources || locks.settingsResources
        ? "正在检查或下载资源，完成后可打开设置"
        : undefined);
  }, []);
  const isNavigationLocked = useCallback(() => Object.values(navigationLocksRef.current).some(Boolean), []);
  const isCaptureLocked = useCallback(() => navigationLocksRef.current.packetCapture, []);
  const handlePacketCaptureNavigationLockChange = useCallback((locked: boolean) => setLock("packetCapture", locked), [setLock]);
  const handleSetupNavigationLockChange = useCallback((locked: boolean) => setLock("setupResources", locked), [setLock]);
  const handleSettingsNavigationLockChange = useCallback((locked: boolean) => setLock("settingsResources", locked), [setLock]);
  return {
    settingsLockedReason, isNavigationLocked, isCaptureLocked,
    handlePacketCaptureNavigationLockChange, handleSetupNavigationLockChange, handleSettingsNavigationLockChange,
  };
}

export function useAppMenuEvents({
  appendOperationLog,
  retryWhenOnlineRef,
  clearManualReminder,
  checkForUpdates,
  handleOpenPacketCapture,
  handleOpenSettings,
  isNavigationLocked,
  runSelfCheck,
  saveAdbScreenshot,
  setDeviceResolutionOpen,
  setSettingsOpen,
  setSettingsSection,
}: {
  appendOperationLog: (message: string, level: "warn") => void;
  retryWhenOnlineRef: React.MutableRefObject<boolean>;
  clearManualReminder: (version: string | null) => void;
  checkForUpdates: (manual: boolean) => Promise<void>;
  handleOpenPacketCapture: () => void;
  handleOpenSettings: () => void;
  isNavigationLocked: () => boolean;
  runSelfCheck: () => Promise<void>;
  saveAdbScreenshot: () => Promise<void>;
  setDeviceResolutionOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setSettingsOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setSettingsSection: React.Dispatch<React.SetStateAction<SettingsSection>>;
}) {
  const [preferences, setPreferences] = useState<UpdateCheckPreferences | null>(null);

  useEffect(() => {
    let cancelled = false;
    const unlisten = listen<UpdateCheckPreferences>("update-check-preferences-changed", ({ payload }) => {
      if (cancelled) return;
      if (!payload.autoCheckOnStartup) retryWhenOnlineRef.current = false;
      clearManualReminder(payload.dismissedVersion);
      setPreferences(payload);
    }).catch((err) => {
      if (!cancelled) appendOperationLog(`监听更新偏好失败：${String(err)}`, "warn");
    });
    // Subscribe first. An event or explicit save takes precedence over a late startup read.
    void unlisten.then(async () => {
      if (cancelled) return;
      const saved = await invoke<UpdateCheckPreferences>("get_update_check_preferences");
      if (!cancelled) setPreferences((current) => current ?? saved);
    }).catch((err) => {
      if (!cancelled) appendOperationLog(`读取更新检查设置失败：${String(err)}`, "warn");
    });
    return () => {
      cancelled = true;
      void unlisten.then((fn) => fn?.());
    };
  }, [appendOperationLog, clearManualReminder, retryWhenOnlineRef]);

  useEffect(() => {
    retryWhenOnlineRef.current = false;
    if (!preferences?.autoCheckOnStartup) return;
    const check = () => { void checkForUpdates(false); };
    check();
    const interval = window.setInterval(check, UPDATE_INTERVAL_MS);
    let debounce: number | undefined;
    const onOnline = () => {
      if (!retryWhenOnlineRef.current) return;
      window.clearTimeout(debounce);
      debounce = window.setTimeout(() => {
        if (retryWhenOnlineRef.current) check();
      }, 500);
    };
    window.addEventListener("online", onOnline);
    return () => {
      retryWhenOnlineRef.current = false;
      window.removeEventListener("online", onOnline);
      window.clearTimeout(debounce);
      window.clearInterval(interval);
    };
  }, [preferences?.autoCheckOnStartup, checkForUpdates, retryWhenOnlineRef]);

  useEffect(() => {
    const unlistenMenu = listen("updater-check-requested", () => {
      void checkForUpdates(true);
    });
    const unlistenSelfCheck = listen("self-check-requested", () => {
      void runSelfCheck();
    });
    const unlistenSettings = listen("settings-requested", handleOpenSettings);
    const unlistenResourceManager = listen("resource-manager-requested", () => {
      if (isNavigationLocked()) return;
      setSettingsSection("resources");
      setSettingsOpen(true);
    });
    const unlistenSaveAdbScreenshot = listen("save-adb-screenshot-requested", () => {
      void saveAdbScreenshot();
    });
    const unlistenDeviceResolution = listen("device-resolution-requested", () => {
      setDeviceResolutionOpen(true);
    });
    const unlistenPacketCapture = listen("packet-capture-requested", handleOpenPacketCapture);

    return () => {
      unlistenMenu.then((fn) => fn());
      unlistenSelfCheck.then((fn) => fn());
      unlistenSettings.then((fn) => fn());
      unlistenResourceManager.then((fn) => fn());
      unlistenSaveAdbScreenshot.then((fn) => fn());
      unlistenDeviceResolution.then((fn) => fn());
      unlistenPacketCapture.then((fn) => fn());
    };
  }, [checkForUpdates, runSelfCheck, saveAdbScreenshot, isNavigationLocked, setSettingsSection, setSettingsOpen, setDeviceResolutionOpen, handleOpenPacketCapture, handleOpenSettings]);
  return { preferences, setPreferences };
}
