import { useCallback } from "react";
import { invoke } from "../../tauri";
import type { CvTargetSpec } from "../../types/cv";
import {
  timestamp
} from "./debugPageHelpers";
import type { LogEntry } from "./debugPageModel";
import type {
  AttackButtonResultDto,
  BattleSceneResultDto,
  BondLevelUpReadResultDto,
  ElementMatchDto,
  EnhancementServantMatchResultDto,
  FindSupportsResultDto,
  NoblePhantasmMatchDto,
  ProbeResult
} from "./debugTypes";

export function useDebugTemplateProbes({
  clearCommandCardResults,
  log,
  rawTemplateInput,
  selectedElement,
  selectedElementSpec,
  selectedScreen,
  setAttackButton,
  setBattleScene,
  setBondLevelUpResult,
  setEnhancementServantResult,
  setNpGaugeSlots,
  setProbes,
  setProbing,
  setSupportResult,
  threshold
}: {
  clearCommandCardResults: () => void;
  log: (message: string, level?: LogEntry["level"]) => void;
  rawTemplateInput: string;
  selectedElement: string;
  selectedElementSpec: CvTargetSpec | null;
  selectedScreen: string;
  setAttackButton: React.Dispatch<React.SetStateAction<AttackButtonResultDto | null>>;
  setBattleScene: React.Dispatch<React.SetStateAction<BattleSceneResultDto | null>>;
  setBondLevelUpResult: React.Dispatch<React.SetStateAction<BondLevelUpReadResultDto | null>>;
  setEnhancementServantResult: React.Dispatch<React.SetStateAction<EnhancementServantMatchResultDto | null>>;
  setNpGaugeSlots: React.Dispatch<React.SetStateAction<NoblePhantasmMatchDto[]>>;
  setProbes: React.Dispatch<React.SetStateAction<ProbeResult[]>>;
  setProbing: React.Dispatch<React.SetStateAction<boolean>>;
  setSupportResult: React.Dispatch<React.SetStateAction<FindSupportsResultDto | null>>;
  threshold: number;
}) {
  const handleProbeByName = useCallback(async () => {
    if (!selectedScreen || !selectedElement) return;
    setProbing(true);
    log(
      `调用 debug_find_element_by_name (screen=${selectedScreen}, element=${selectedElement})`
    );
    try {
      const match = await invoke<ElementMatchDto>(
        "debug_find_element_by_name",
        { screen: selectedScreen, element: selectedElement }
      );
      const label = `${selectedScreen}.${selectedElement}`;
      const effectiveThreshold = selectedElementSpec?.threshold ?? 0.8;
      setProbes((prev) => [
        {
          label,
          threshold: effectiveThreshold,
          match,
          timestamp: timestamp(),
        },
        ...prev,
      ]);
      if (match.found) {
        log(
          `命中: ${label} | score=${match.score.toFixed(3)} | 中心=(${match.x.toFixed(3)}, ${match.y.toFixed(3)})`
        );
      } else {
        log(
          `未命中: ${label} | score=${match.score.toFixed(3)} (阈值=${effectiveThreshold})`,
          "warn"
        );
      }
    } catch (err) {
      log(`debug_find_element_by_name 失败: ${err}`, "error");
    } finally {
      setProbing(false);
    }
  }, [selectedScreen, selectedElement, setProbing, log, selectedElementSpec?.threshold, setProbes]);

  const handleProbeRaw = useCallback(async () => {
    const key = rawTemplateInput.trim();
    if (!key) return;
    setProbing(true);
    log(`调用 debug_find_element (templateKey=${key}, threshold=${threshold})`);
    try {
      const match = await invoke<ElementMatchDto>("debug_find_element", {
        templateKey: key,
        threshold,
      });
      setProbes((prev) => [
        { label: key, threshold, match, timestamp: timestamp() },
        ...prev,
      ]);
      if (match.found) {
        log(
          `命中: ${key} | score=${match.score.toFixed(3)} | 中心=(${match.x.toFixed(3)}, ${match.y.toFixed(3)})`
        );
      } else {
        log(
          `未命中: ${key} | score=${match.score.toFixed(3)} (阈值=${threshold})`,
          "warn"
        );
      }
    } catch (err) {
      log(`debug_find_element 失败: ${err}`, "error");
    } finally {
      setProbing(false);
    }
  }, [rawTemplateInput, setProbing, log, threshold, setProbes]);

  const handleClearOverlays = useCallback(() => {
    setProbes([]);
    clearCommandCardResults();
    setNpGaugeSlots([]);
    setBattleScene(null);
    setBondLevelUpResult(null);
    setAttackButton(null);
    setSupportResult(null);
    setEnhancementServantResult(null);
    log("已清除标注");
  }, [clearCommandCardResults, log, setAttackButton, setBattleScene, setBondLevelUpResult, setEnhancementServantResult, setNpGaugeSlots, setProbes, setSupportResult]);
  return { handleClearOverlays, handleProbeByName, handleProbeRaw };
}
