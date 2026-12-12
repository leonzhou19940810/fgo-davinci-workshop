import { useEffect } from "react";
import {
  type ActionLogMeta,
  type AttackLogMeta,
  type LogLevel,
  type OperationLogEvent
} from "../../operationLog";
import { listen } from "../../tauri";
import {
  type BattleRunProgressEvent,
  type BattleRunStatus
} from "../../types/battleRunStatus";
import type { AutomationEvent, OperationDebugEvent } from "./appTypes";

export function useAppAutomationSubscriptions({
  appendOperationLog,
  automationListenerGenerationRef,
  refreshBattleDailyStatistics,
  setBattleRunStatus,
  startupReady,
}: {
  appendOperationLog: (message: string, level?: LogLevel, attack?: AttackLogMeta | null, action?: ActionLogMeta | null) => void;
  automationListenerGenerationRef: React.MutableRefObject<number>;
  refreshBattleDailyStatistics: () => Promise<void>;
  setBattleRunStatus: React.Dispatch<React.SetStateAction<BattleRunStatus | null>>;
  startupReady: boolean;
}) {
  useEffect(() => {
    const listenerGeneration = ++automationListenerGenerationRef.current;
    const isCurrentListenerGeneration = () =>
      automationListenerGenerationRef.current === listenerGeneration;
    const unlistenBattle = listen<AutomationEvent>("automation-status", (event) => {
      if (!isCurrentListenerGeneration()) return;
      appendOperationLog(
        event.payload.message,
        event.payload.level ?? "info",
        event.payload.attack ?? null,
        event.payload.action ?? null,
      );
      setBattleRunStatus((current) => {
        if (current == null) return current;
        const { status } = event.payload;
        if (status === "starting" || status === "running" || status === "paused") {
          return { ...current, phase: status, endedAtMs: null };
        }
        if (current.endedAtMs != null) return current;
        return {
          ...current,
          phase:
            status === "finished"
              ? "finished"
              : status === "error"
                ? "error"
                : "stopped",
          endedAtMs: Date.now(),
        };
      });
    });
    const unlistenBattleProgress = listen<BattleRunProgressEvent>(
      "battle-run-progress",
      (event) => {
        if (!isCurrentListenerGeneration()) return;
        const receivedAtMs = Date.now();
        setBattleRunStatus((current) => {
          if (current == null) return current;
          const completedAdvanced = event.payload.completedRuns > current.completedRuns;
          return {
            ...current,
            completedRuns: event.payload.completedRuns,
            maxRuns: event.payload.maxRuns,
            apRecoveryUsage: event.payload.apRecoveryUsage,
            lastCompletedAtMs: completedAdvanced
              ? receivedAtMs
              : current.lastCompletedAtMs,
          };
        });
      }
    );
    const unlistenEnhancement = listen<AutomationEvent>(
      "enhancement-automation-status",
      (event) => {
        if (!isCurrentListenerGeneration()) return;
        appendOperationLog(event.payload.message, event.payload.level ?? "info");
      }
    );
    const unlistenCraftEssenceEnhancement = listen<AutomationEvent>(
      "craft-essence-enhancement-automation-status",
      (event) => {
        if (!isCurrentListenerGeneration()) return;
        appendOperationLog(event.payload.message, event.payload.level ?? "info");
      }
    );
    const unlistenFriendPointSummon = listen<AutomationEvent>(
      "friend-point-summon-automation-status",
      (event) => {
        if (!isCurrentListenerGeneration()) return;
        appendOperationLog(event.payload.message, event.payload.level ?? "info");
      }
    );
    const unlistenOperation = listen<OperationLogEvent>("operation-log", (event) => {
      if (!isCurrentListenerGeneration()) return;
      appendOperationLog(event.payload.message, event.payload.level);
    });
    const unlistenOperationDebug = listen<OperationDebugEvent>(
      "operation-debug-log",
      (event) => {
        if (!isCurrentListenerGeneration()) return;
        appendOperationLog(event.payload.message, "debug");
      }
    );
    return () => {
      if (automationListenerGenerationRef.current === listenerGeneration) {
        automationListenerGenerationRef.current += 1;
      }
      unlistenBattle.then((fn) => fn());
      unlistenBattleProgress.then((fn) => fn());
      unlistenEnhancement.then((fn) => fn());
      unlistenCraftEssenceEnhancement.then((fn) => fn());
      unlistenFriendPointSummon.then((fn) => fn());
      unlistenOperationDebug.then((fn) => fn());
      unlistenOperation.then((fn) => fn());
    };
  }, [appendOperationLog, automationListenerGenerationRef, setBattleRunStatus]);

  useEffect(() => {
    if (!startupReady) return;
    let cancelled = false;
    void refreshBattleDailyStatistics();
    const interval = window.setInterval(() => {
      if (!cancelled) void refreshBattleDailyStatistics();
    }, 60_000);
    const unlistenHistory = listen("battle-run-history-updated", () => {
      if (!cancelled) void refreshBattleDailyStatistics();
    });
    return () => {
      cancelled = true;
      window.clearInterval(interval);
      unlistenHistory.then((fn) => fn());
    };
  }, [refreshBattleDailyStatistics, startupReady]);
  return {};
}
