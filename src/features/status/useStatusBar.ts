import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke, listen } from "../../tauri";
import { isAutomationRunning } from "../../types/automation";
import type { Servant } from "../../types/servant";
import { isServer, type Server } from "../../types/server";
import {
  useServantSkillIcons
} from "../team/useServantSkillIcons";
import type { AdbDevicePreview, AdbResetResult, AdbStatus, AutomationStatusEvent, StatusBarProps } from "./statusBarTypes";
import { POLL_INTERVAL_MS } from "./statusBarTypes";
import { useOperationLogFaces } from "./useOperationLogFaces";

export function useStatusBar({
  navigationDisabled = false,
  onOpenSettings,
  onOpenDebug,
  theme,
  themePreference,
  onThemeChange,
  onServerChange,
  operationLogs = [],
  servants = [],
  operationLogOpen = false,
  onOperationLogOpenChange,
  battleRunStatus = null,
  battleDailyStatistics = null,
  battleRunStatusOpen = false,
  onBattleRunStatusOpenChange,
  onStopBattle,
  availableUpdate,
  updateLogOpen = false,
  onUpdateLogOpenChange,
  updateInstallError,
  updateChecking = false,
  updateInstalling = false,
  updateProgressText,
  onInstallUpdate,
  onLogEntry
}: StatusBarProps = {}) {
  const [status, setStatus] = useState<AdbStatus>({ connected: false, deviceName: null });
  const [checking, setChecking] = useState(false);
  const [resettingAdb, setResettingAdb] = useState(false);
  const [deviceDialogOpen, setDeviceDialogOpen] = useState(false);
  const [emulatorDialogOpen, setEmulatorDialogOpen] = useState(false);
  const [emulatorSupported, setEmulatorSupported] = useState(false);
  const [deviceScanState, setDeviceScanState] = useState<"idle" | "loading" | "ready" | "empty" | "error">("idle");
  const [deviceScanError, setDeviceScanError] = useState<string | null>(null);
  const [devicePreviews, setDevicePreviews] = useState<AdbDevicePreview[]>([]);
  const [selectingSerial, setSelectingSerial] = useState<string | null>(null);
  const [manualDeviceOpen, setManualDeviceOpen] = useState(false);
  const [manualHost, setManualHost] = useState("127.0.0.1");
  const [manualPort, setManualPort] = useState("5555");
  const [manualDeviceBusy, setManualDeviceBusy] = useState(false);
  const [manualDeviceError, setManualDeviceError] = useState<string | null>(null);
  const manualDeviceDismissedRef = useRef(false);
  const [server, setServer] = useState<Server>("JP");
  // The server selector must be locked while the runner is mid-run: the
  // sidecar already pinned templates / OCR for the previous server when
  // it spawned, so flipping the global setting now would silently
  // desync. Every automation runner pins server-specific OCR/templates,
  // so any active runner should lock the selector until it exits.
  const [battleRunnerRunning, setBattleRunnerRunning] = useState(false);
  const [enhancementRunnerRunning, setEnhancementRunnerRunning] = useState(false);
  const [ceEnhancementRunnerRunning, setCeEnhancementRunnerRunning] = useState(false);
  const [friendPointSummonRunnerRunning, setFriendPointSummonRunnerRunning] =
    useState(false);
  // Debug entries (CV anchor positions, swipe distances, …) are
  // hidden by default to keep the operation log readable during a
  // normal run; flip this toggle to surface them for triage.
  const [showDebugLogs, setShowDebugLogs] = useState(false);
  const logEndRef = useRef<HTMLDivElement>(null);
  const adbPollRef = useRef<Promise<void> | null>(null);
  const adbStatusRevisionRef = useRef(0);
  const runnerRunning =
    battleRunnerRunning ||
    enhancementRunnerRunning ||
    ceEnhancementRunnerRunning ||
    friendPointSummonRunnerRunning;
  const servantById = useMemo(() => {
    const byId = new Map<number, Servant>();
    for (const servant of servants) {
      if (!byId.has(servant.id)) byId.set(servant.id, servant);
    }
    return byId;
  }, [servants]);
  const operationLogFaces = useOperationLogFaces(operationLogs, servantById);
  const operationLogSkillServants = useMemo(() => {
    const ids = new Set<number>();
    for (const entry of operationLogs) {
      if (entry.action?.kind === "servantSkill" && entry.action.servantId != null) {
        ids.add(entry.action.servantId);
      }
    }
    return Array.from(ids)
      .map((id) => servantById.get(id) ?? null)
      .filter((servant): servant is Servant => servant != null);
  }, [operationLogs, servantById]);
  const operationLogSkillIcons = useServantSkillIcons(operationLogSkillServants);

  const visibleOperationLogs = useMemo(
    () => {
      const localDebugVisible = import.meta.env.DEV;
      return operationLogs.filter((entry) => {
        if (entry.level === "localDebug") return showDebugLogs && localDebugVisible;
        if (entry.level === "debug") return showDebugLogs;
        return true;
      });
    },
    [operationLogs, showDebugLogs],
  );
  const reportedServer = useRef<Server | null>(null);
  const applyServer = useCallback((value: Server) => {
    if (reportedServer.current === value) return;
    reportedServer.current = value;
    setServer(value);
    onServerChange?.(value);
  }, [onServerChange]);

  useEffect(() => {
    let active = true;
    let receivedChange = false;
    const unlisten = listen<Server>("server-changed", ({ payload }) => {
      if (!active || !isServer(payload)) return;
      receivedChange = true;
      applyServer(payload);
    });
    invoke<Server>("get_server").then((value) => {
      if (!active || receivedChange) return;
      applyServer(value);
    }).catch(() => { });
    return () => {
      active = false;
      void unlisten.then(stop => stop());
    };
  }, [applyServer]);

  const pollAdb = useCallback(() => {
    if (adbPollRef.current) return adbPollRef.current;
    const revision = adbStatusRevisionRef.current;
    const request = invoke<AdbStatus | null>("check_adb")
      .then((nextStatus) => {
        if (nextStatus && revision === adbStatusRevisionRef.current) setStatus(nextStatus);
      })
      .catch(() => {
        if (revision === adbStatusRevisionRef.current) {
          setStatus({ connected: false, deviceName: null });
        }
      })
      .finally(() => { adbPollRef.current = null; });
    adbPollRef.current = request;
    return request;
  }, []);

  useEffect(() => {
    pollAdb();
    const id = setInterval(pollAdb, POLL_INTERVAL_MS);
    return () => clearInterval(id);
  }, [pollAdb]);

  useEffect(() => {
    const unlistenBattle = listen<AutomationStatusEvent>(
      "automation-status",
      (event) => {
        setBattleRunnerRunning(isAutomationRunning(event.payload));
      }
    );
    const unlistenEnhancement = listen<AutomationStatusEvent>(
      "enhancement-automation-status",
      (event) => {
        setEnhancementRunnerRunning(isAutomationRunning(event.payload));
      }
    );
    const unlistenCeEnhancement = listen<AutomationStatusEvent>(
      "craft-essence-enhancement-automation-status",
      (event) => {
        setCeEnhancementRunnerRunning(isAutomationRunning(event.payload));
      }
    );
    const unlistenFriendPointSummon = listen<AutomationStatusEvent>(
      "friend-point-summon-automation-status",
      (event) => {
        setFriendPointSummonRunnerRunning(isAutomationRunning(event.payload));
      }
    );
    return () => {
      unlistenBattle.then((fn) => fn());
      unlistenEnhancement.then((fn) => fn());
      unlistenCeEnhancement.then((fn) => fn());
      unlistenFriendPointSummon.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    const unlisten = listen<string>("adb-reset-status", (event) => {
      onLogEntry?.(event.payload);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [onLogEntry]);

  const handleConnect = useCallback(() => {
    setChecking(true);
    pollAdb()
      .finally(() => setChecking(false));
  }, [pollAdb]);

  const refreshDevicePreviews = useCallback(() => {
    setDeviceScanState("loading");
    setDeviceScanError(null);
    setDevicePreviews([]);
    invoke<AdbDevicePreview[]>("refresh_adb_devices_with_previews")
      .then((devices) => {
        setDevicePreviews(devices);
        setDeviceScanState(devices.length > 0 ? "ready" : "empty");
        const selected = devices.find((device) => device.selected);
        if (selected) {
          adbStatusRevisionRef.current += 1;
          setStatus({ connected: true, deviceName: selected.serial });
        }
      })
      .catch((err) => {
        setDeviceScanError(String(err));
        setDeviceScanState("error");
      });
  }, []);

  const handleSelectDevice = useCallback((serial: string) => {
    setSelectingSerial(serial);
    invoke<AdbStatus>("select_adb_device", { serial })
      .then((nextStatus) => {
        adbStatusRevisionRef.current += 1;
        setStatus(nextStatus);
        setDeviceDialogOpen(false);
      })
      .catch((err) => {
        setDeviceScanError(String(err));
        setDeviceScanState("error");
      })
      .finally(() => setSelectingSerial(null));
  }, []);

  const handleManualDeviceOpenChange = useCallback((open: boolean) => {
    if (!open) manualDeviceDismissedRef.current = true;
    setManualDeviceOpen(open);
  }, []);

  const handleManualAddDevice = useCallback(() => {
    if (manualDeviceBusy) return;
    manualDeviceDismissedRef.current = false;
    setManualDeviceBusy(true);
    setManualDeviceError(null);
    invoke<string>("connect_adb_device", { host: manualHost, port: manualPort })
      .then(() => {
        if (manualDeviceDismissedRef.current) return;
        setManualDeviceOpen(false);
        refreshDevicePreviews();
      })
      .catch((err) => {
        if (!manualDeviceDismissedRef.current) setManualDeviceError(String(err));
      })
      .finally(() => setManualDeviceBusy(false));
  }, [manualDeviceBusy, manualHost, manualPort, refreshDevicePreviews]);

  useEffect(() => {
    const unlisten = listen("adb-selection-cleared", () => {
      adbStatusRevisionRef.current += 1;
      setStatus({ connected: false, deviceName: null });
    });
    return () => { void unlisten.then(stop => stop()); };
  }, []);

  const maintainAdb = useCallback(async (command: "clear_selected_adb_device" | "restart_adb_server") => {
    setResettingAdb(true);
    setDeviceScanError(null);
    try {
      await invoke(command);
      adbStatusRevisionRef.current += 1;
      setStatus({ connected: false, deviceName: null });
      refreshDevicePreviews();
      void pollAdb();
    } catch (error) {
      setDeviceScanState("error");
      setDeviceScanError(String(error));
    } finally {
      setResettingAdb(false);
    }
  }, [pollAdb, refreshDevicePreviews]);

  const handleResetAdb = useCallback(() => {
    const revision = adbStatusRevisionRef.current;
    setResettingAdb(true);
    onOperationLogOpenChange?.(true);
    invoke<AdbResetResult>("reset_adb_connection")
      .then(({ message }) => {
        onLogEntry?.(message);
        if (revision === adbStatusRevisionRef.current) pollAdb();
      })
      .catch((err) => {
        onLogEntry?.(`ADB 连接重置失败：${String(err)}`);
      })
      .finally(() => setResettingAdb(false));
  }, [onLogEntry, onOperationLogOpenChange, pollAdb]);

  const handleServerChange = useCallback((value: string) => {
    if (!isServer(value) || value === server) return;
    invoke("set_server", { value }).then(() => {
      applyServer(value);
    }).catch((err) => {
      console.error("set_server failed", err);
    });
  }, [applyServer, server]);

  const handleThemeToggle = useCallback(() => {
    if (!theme || !onThemeChange) return;
    const currentPreference = themePreference ?? theme;
    const nextPreference =
      currentPreference === "light"
        ? "dark"
        : currentPreference === "dark"
          ? "system"
          : "light";
    onThemeChange(nextPreference);
  }, [theme, themePreference, onThemeChange]);

  useEffect(() => {
    if (!operationLogOpen) return;
    logEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [visibleOperationLogs, operationLogOpen]);

  return {
    availableUpdate,
    battleDailyStatistics,
    battleRunStatus,
    battleRunStatusOpen,
    checking,
    deviceDialogOpen,
    devicePreviews,
    deviceScanError,
    deviceScanState,
    emulatorDialogOpen,
    emulatorSupported,
    handleConnect,
    handleManualAddDevice,
    handleManualDeviceOpenChange,
    handleResetAdb,
    maintainAdb,
    handleSelectDevice,
    handleServerChange,
    handleThemeToggle,
    logEndRef,
    manualDeviceBusy,
    manualDeviceError,
    manualDeviceOpen,
    manualHost,
    manualPort,
    navigationDisabled,
    onBattleRunStatusOpenChange,
    onInstallUpdate,
    onOpenDebug,
    onOpenSettings,
    onOperationLogOpenChange,
    onStopBattle,
    onThemeChange,
    onUpdateLogOpenChange,
    operationLogFaces,
    operationLogOpen,
    operationLogSkillIcons,
    operationLogs,
    refreshDevicePreviews,
    resettingAdb,
    runnerRunning,
    selectingSerial,
    servantById,
    server,
    setDeviceDialogOpen,
    setEmulatorDialogOpen,
    setEmulatorSupported,
    setManualDeviceError,
    setManualDeviceOpen,
    setManualHost,
    setManualPort,
    setShowDebugLogs,
    showDebugLogs,
    status,
    theme,
    themePreference,
    updateChecking,
    updateInstallError,
    updateInstalling,
    updateLogOpen,
    updateProgressText,
    visibleOperationLogs
  };
}
