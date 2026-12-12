import type { Update } from "@tauri-apps/plugin-updater";
import { useCallback, useEffect } from "react";
import {
  appendCoalescedOperationLog,
  type ActionLogMeta,
  type AttackLogMeta,
  type LogLevel,
  type OperationLogEntry
} from "../../operationLog";
import { invoke, listen } from "../../tauri";
import {
  type BattleStartPanel
} from "../../types/appUiSettings";
import {
  EMPTY_AP_RECOVERY_USAGE,
  localBattleDayBounds,
  localBattleReliabilityStartMs,
  type BattleDailyStatistics,
  type BattleRunStatus
} from "../../types/battleRunStatus";

export function useAppRunEvents({
  availableUpdate,
  battleStartPanel,
  setBattleDailyStatistics,
  setBattleRunStatus,
  setBottomPanel,
  setOperationLogs,
  startupReady
}: {
  availableUpdate: Update | null;
  battleStartPanel: BattleStartPanel;
  setBattleDailyStatistics: React.Dispatch<React.SetStateAction<BattleDailyStatistics | null>>;
  setBattleRunStatus: React.Dispatch<React.SetStateAction<BattleRunStatus | null>>;
  setBottomPanel: React.Dispatch<React.SetStateAction<BattleStartPanel | "updateLog">>;
  setOperationLogs: React.Dispatch<React.SetStateAction<OperationLogEntry[]>>;
  startupReady: boolean;
}) {
  const appendOperationLog = useCallback(
    (
      message: string,
      level: LogLevel = "info",
      attack?: AttackLogMeta | null,
      action?: ActionLogMeta | null,
    ) => {
      const d = new Date();
      const time = [d.getHours(), d.getMinutes(), d.getSeconds()]
        .map((n) => String(n).padStart(2, "0"))
        .join(":");
      setOperationLogs((prev) =>
        appendCoalescedOperationLog(prev, { time, message, level, attack, action })
      );
    },
    [setOperationLogs],
  );

  const refreshBattleDailyStatistics = useCallback(async () => {
    if (!startupReady) return;
    const nowMs = Date.now();
    const { dayStartMs, dayEndMs } = localBattleDayBounds(nowMs);
    const reliabilityStartMs = localBattleReliabilityStartMs(nowMs);
    try {
      const statistics = await invoke<BattleDailyStatistics>(
        "get_battle_daily_statistics",
        { dayStartMs, dayEndMs, reliabilityStartMs },
      );
      setBattleDailyStatistics(statistics);
    } catch (err) {
      console.error("failed to load daily battle statistics", err);
    }
  }, [setBattleDailyStatistics, startupReady]);

  const handleAutomationStart = useCallback(() => {
    setOperationLogs([]);
    setBottomPanel("operationLog");
  }, [setBottomPanel, setOperationLogs]);

  const handleBattleAutomationStart = useCallback(
    (maxRuns: number | null) => {
      const startedAtMs = Date.now();
      setBattleRunStatus({
        phase: "starting",
        startedAtMs,
        endedAtMs: null,
        lastCompletedAtMs: null,
        completedRuns: 0,
        maxRuns,
        apRecoveryUsage: { ...EMPTY_AP_RECOVERY_USAGE },
      });
      setOperationLogs([]);
      setBottomPanel(battleStartPanel);
    },
    [battleStartPanel, setBattleRunStatus, setBottomPanel, setOperationLogs]
  );

  const handleStopBattle = useCallback(() => {
    void invoke("stop_automation")
      .then(() => appendOperationLog("已请求停止自动化"))
      .catch((error) => appendOperationLog(`停止失败: ${String(error)}`, "warn"));
  }, [appendOperationLog]);

  const handleBattleAutomationStartFailed = useCallback(() => {
    setBattleRunStatus((current) =>
      current == null || current.endedAtMs != null
        ? current
        : { ...current, phase: "error", endedAtMs: Date.now() }
    );
  }, [setBattleRunStatus]);

  useEffect(() => {
    const unlisten = listen<number | null>("mcp-battle-started", ({ payload }) =>
      handleBattleAutomationStart(payload)
    );
    return () => { void unlisten.then((fn) => fn()); };
  }, [handleBattleAutomationStart]);

  const handleOperationLogOpenChange = useCallback((open: boolean) => {
    setBottomPanel((current) => open ? "operationLog" : current === "operationLog" ? "none" : current);
  }, [setBottomPanel]);

  const handleBattleRunStatusOpenChange = useCallback((open: boolean) => {
    setBottomPanel((current) => open ? "runStatus" : current === "runStatus" ? "none" : current);
  }, [setBottomPanel]);

  const handleUpdateLogOpenChange = useCallback((open: boolean) => {
    setBottomPanel((current) => open ? "updateLog" : current === "updateLog" ? "none" : current);
  }, [setBottomPanel]);

  const handleStandaloneAutomationStart = useCallback(() => {
    setOperationLogs([]);
    setBottomPanel("none");
  }, [setBottomPanel, setOperationLogs]);

  useEffect(() => {
    return () => {
      if (availableUpdate) void availableUpdate.close().catch(console.error);
    };
  }, [availableUpdate]);
  return {
    appendOperationLog,
    handleAutomationStart,
    handleBattleAutomationStart,
    handleBattleAutomationStartFailed,
    handleBattleRunStatusOpenChange,
    handleOperationLogOpenChange,
    handleStandaloneAutomationStart,
    handleStopBattle,
    handleUpdateLogOpenChange,
    refreshBattleDailyStatistics
  };
}
