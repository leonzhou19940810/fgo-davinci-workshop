import { createContext, useCallback, useEffect, useRef, useState } from "react";
import { invoke, listen } from "../../tauri";
import { type SettingsSection } from "../settings/SettingsPage";
import { localDateKey } from "./appTypes";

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
  useEffect(() => {
    let cancelled = false;
    const today = localDateKey(new Date());
    invoke<boolean>("should_check_updates_today", { today })
      .then((shouldCheck) => {
        if (!shouldCheck || cancelled) return;
        return checkForUpdates(false).finally(() => {
          if (!cancelled) {
            void invoke("mark_update_checked_today", { date: today });
          }
        });
      })
      .catch((err) => {
        console.error("daily update check failed", err);
      });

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
      cancelled = true;
      unlistenMenu.then((fn) => fn());
      unlistenSelfCheck.then((fn) => fn());
      unlistenSettings.then((fn) => fn());
      unlistenResourceManager.then((fn) => fn());
      unlistenSaveAdbScreenshot.then((fn) => fn());
      unlistenDeviceResolution.then((fn) => fn());
      unlistenPacketCapture.then((fn) => fn());
    };
  }, [checkForUpdates, runSelfCheck, saveAdbScreenshot, isNavigationLocked, setSettingsSection, setSettingsOpen, setDeviceResolutionOpen, handleOpenPacketCapture, handleOpenSettings]);
  return {};
}
