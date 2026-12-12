import { useCallback, useMemo } from "react";
import { invoke } from "../../tauri";
import type { LogEntry } from "./debugPageModel";
import type {
  DebugCaptureResult,
  EnhancementServantMatchResultDto
} from "./debugTypes";

export function useDebugEnhancementRecognition({
  capture,
  displayServantName,
  enhancementServantId,
  enhancementServantThreshold,
  log,
  setEnhancementServantResult,
  setFindingEnhancementServant
}: {
  capture: DebugCaptureResult | null;
  displayServantName: (id: number) => string;
  enhancementServantId: number | null;
  enhancementServantThreshold: string;
  log: (message: string, level?: LogEntry["level"]) => void;
  setEnhancementServantResult: React.Dispatch<React.SetStateAction<EnhancementServantMatchResultDto | null>>;
  setFindingEnhancementServant: React.Dispatch<React.SetStateAction<boolean>>;
}) {
  const parsedEnhancementServantThreshold = useMemo<number>(() => {
    const n = Number(enhancementServantThreshold.trim());
    return Number.isFinite(n) && n > 0 && n <= 1 ? n : 0.72;
  }, [enhancementServantThreshold]);

  const handleFindEnhancementServant = useCallback(async () => {
    if (!capture || enhancementServantId === null) return;
    setFindingEnhancementServant(true);
    log(
      `调用 debug_find_enhancement_servant (servant=${displayServantName(enhancementServantId)}, threshold=${parsedEnhancementServantThreshold})`
    );
    try {
      const result = await invoke<EnhancementServantMatchResultDto>(
        "debug_find_enhancement_servant",
        {
          servantId: enhancementServantId,
          threshold: parsedEnhancementServantThreshold,
        }
      );
      setEnhancementServantResult(result);
      const sorted = [...result.matches].sort((a, b) => b.score - a.score);
      const best = sorted[0];
      log(
        `强化从者网格: anchors=${result.anchors.length}, cells=${result.gridCells.length}, attempts=${result.diagnostics.attempts || 1}`
      );
      if (!best) {
        log(
          `从者 #${result.servantId}: 没有可用头像模板 (${result.diagnostics.failReason ?? "unknown"})`,
          "warn"
        );
      } else if (best.found) {
        log(
          `强化从者 #${result.servantId}: 最佳 r${best.row}c${best.col} ${best.template} score=${best.score.toFixed(3)} ✓ center=(${best.x.toFixed(3)}, ${best.y.toFixed(3)})`
        );
      } else {
        log(
          `强化从者 #${result.servantId}: 最佳 r${best.row}c${best.col} ${best.template} score=${best.score.toFixed(3)} < ${result.threshold.toFixed(2)} (${result.diagnostics.failReason ?? "unknown"})`,
          "warn"
        );
      }
      for (const m of sorted.slice(0, 6)) {
        log(
          `  r${m.row}c${m.col} ${m.template}: ${m.score.toFixed(3)} ${m.found ? "✓" : "✗"}` +
          (m.region ? ` @ (${m.x.toFixed(3)}, ${m.y.toFixed(3)})` : "")
        );
      }
    } catch (err) {
      log(`debug_find_enhancement_servant 失败: ${err}`, "error");
    } finally {
      setFindingEnhancementServant(false);
    }
  }, [capture, enhancementServantId, setFindingEnhancementServant, log, displayServantName, parsedEnhancementServantThreshold, setEnhancementServantResult]);
  return { handleFindEnhancementServant };
}
