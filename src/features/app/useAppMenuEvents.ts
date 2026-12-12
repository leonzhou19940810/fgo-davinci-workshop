import { useEffect } from "react";
import { invoke, listen } from "../../tauri";
import { type SettingsSection } from "../settings/SettingsPage";
import { localDateKey } from "./appTypes";

export function useAppMenuEvents({
  checkForUpdates,
  handleOpenPacketCapture,
  isNavigationLocked,
  runSelfCheck,
  saveAdbScreenshot,
  setDeviceResolutionOpen,
  setSettingsOpen,
  setSettingsSection,
}: {
  checkForUpdates: (manual: boolean) => Promise<void>;
  handleOpenPacketCapture: () => void;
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
      unlistenResourceManager.then((fn) => fn());
      unlistenSaveAdbScreenshot.then((fn) => fn());
      unlistenDeviceResolution.then((fn) => fn());
      unlistenPacketCapture.then((fn) => fn());
    };
  }, [checkForUpdates, runSelfCheck, saveAdbScreenshot, isNavigationLocked, setSettingsSection, setSettingsOpen, setDeviceResolutionOpen, handleOpenPacketCapture]);
  return {};
}
