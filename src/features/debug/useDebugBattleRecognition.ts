import { useCallback, useEffect } from "react";
import { invoke } from "../../tauri";
import {
  BATTLE_SCENE_FAIL_HINTS,
  COMMAND_CARD_SUIT_LABELS
} from "./debugPageHelpers";
import type { LogEntry } from "./debugPageModel";
import { debugPercent, npCardStatus, npGaugeStatus } from "./debugPageModel";
import type {
  AttackButtonResultDto,
  BattleSceneResultDto,
  BondLevelUpReadResultDto,
  CommandCardCheck,
  CommandCardCheckResult,
  CommandCardMatchDto,
  CommandCodeCatalog,
  DebugCommandCardResult,
  DebugCaptureResult,
  EnhancementServantMatchResultDto,
  NoblePhantasmMatchDto
} from "./debugTypes";
import { useDebugEnhancementRecognition } from "./useDebugEnhancementRecognition";

export function useDebugBattleRecognition({
  availableServantIds,
  capture,
  commandCardConditions,
  commandCardRequest,
  commandCodeCatalog,
  displayServantName,
  dynamicNpGaugeDebug,
  enhancementServantId,
  enhancementServantThreshold,
  log,
  npGaugePollingInFlight,
  selectedCardServantIds,
  setAttackButton,
  setBattleScene,
  setBondLevelUpResult,
  setCommandCardChecks,
  setCommandCardScreen,
  setCommandCards,
  setDebuggingNpGauges,
  setDynamicNpGaugeDebug,
  setEnhancementServantResult,
  setFindingAttackButton,
  setFindingCards,
  setFindingEnhancementServant,
  setNpGaugeSlots,
  setReadingBattleScene,
  setReadingBondLevelUp,
  setRecognizingDigitRegions,
  setSelectedCardServantIds
}: {
  availableServantIds: number[];
  capture: DebugCaptureResult | null;
  commandCardConditions: CommandCardCheck[];
  commandCardRequest: React.MutableRefObject<number>;
  commandCodeCatalog: CommandCodeCatalog | null;
  displayServantName: (id: number) => string;
  dynamicNpGaugeDebug: boolean;
  enhancementServantId: number | null;
  enhancementServantThreshold: string;
  log: (message: string, level?: LogEntry["level"]) => void;
  npGaugePollingInFlight: React.MutableRefObject<boolean>;
  selectedCardServantIds: number[];
  setAttackButton: React.Dispatch<React.SetStateAction<AttackButtonResultDto | null>>;
  setBattleScene: React.Dispatch<React.SetStateAction<BattleSceneResultDto | null>>;
  setBondLevelUpResult: React.Dispatch<React.SetStateAction<BondLevelUpReadResultDto | null>>;
  setCommandCardChecks: React.Dispatch<React.SetStateAction<CommandCardCheckResult[]>>;
  setCommandCardScreen: React.Dispatch<React.SetStateAction<DebugCommandCardResult["screen"] | null>>;
  setCommandCards: React.Dispatch<React.SetStateAction<CommandCardMatchDto[]>>;
  setDebuggingNpGauges: React.Dispatch<React.SetStateAction<boolean>>;
  setDynamicNpGaugeDebug: React.Dispatch<React.SetStateAction<boolean>>;
  setEnhancementServantResult: React.Dispatch<React.SetStateAction<EnhancementServantMatchResultDto | null>>;
  setFindingAttackButton: React.Dispatch<React.SetStateAction<boolean>>;
  setFindingCards: React.Dispatch<React.SetStateAction<boolean>>;
  setFindingEnhancementServant: React.Dispatch<React.SetStateAction<boolean>>;
  setNpGaugeSlots: React.Dispatch<React.SetStateAction<NoblePhantasmMatchDto[]>>;
  setReadingBattleScene: React.Dispatch<React.SetStateAction<boolean>>;
  setReadingBondLevelUp: React.Dispatch<React.SetStateAction<boolean>>;
  setRecognizingDigitRegions: React.Dispatch<React.SetStateAction<boolean>>;
  setSelectedCardServantIds: React.Dispatch<React.SetStateAction<number[]>>;
}) {
  const handleFindCommandCards = useCallback(async () => {
    if (!capture) return;
    const request = ++commandCardRequest.current;
    setFindingCards(true);
    const candidateIds = new Set([
      ...selectedCardServantIds,
      ...commandCardConditions.map((condition) => condition.servantId),
    ]);
    const candidates = Array.from(candidateIds, displayServantName).join("、");
    log(`开始识别指令卡 · 候选从者 ${candidates || "无"}`);
    try {
      const { cards, checks, screen } = await invoke<DebugCommandCardResult>(
        "debug_find_command_cards",
        { servantIds: selectedCardServantIds, conditions: commandCardConditions }
      );
      if (request !== commandCardRequest.current) return;
      setCommandCardScreen(screen);
      setCommandCards(cards);
      setCommandCardChecks(checks);
      if (screen === "other") {
        log("当前截图不是选卡画面，请重新截取选卡画面。", "warn");
        return;
      }
      if (screen === "unknown") {
        log("无法确认截图是否为选卡画面，请手动检查或重新截图。", "warn");
      }
      if (cards.length === 0) {
        log("未识别到指令卡，请重新截取选卡画面。", "warn");
      } else {
        const summary = cards.map((card) => {
          const color = card.suit ? COMMAND_CARD_SUIT_LABELS[card.suit] : "未识别卡色";
          const owner = card.servantId == null ? "未识别从者" : displayServantName(card.servantId);
          const details = [`C${card.slot + 1} ${color}`, owner];
          if (card.isSupport) details.push("助战");
          if (card.isStunned) details.push("无法行动");
          if (card.ascension != null) details.push(`头像模板 ${card.ascension}`);
          if (card.faceScore != null) details.push(`头像相似度 ${card.faceScore.toFixed(2)}`);
          if (card.commandCode) {
            const id = card.commandCode.id;
            const name = commandCodeCatalog?.status === "ready"
              ? commandCodeCatalog.entries.find((code) => code.id === id)?.name
              : undefined;
            details.push(`纹章 ${name ?? `#${id}`}`, `纹章相似度 ${card.commandCode.score.toFixed(2)}`);
            if (card.servantId == null) details.push("无法确认从者");
          }
          return details.join(" · ");
        });
        log([`识别到 ${cards.length} 张指令卡`, ...summary].join("\n"));
      }
    } catch (err) {
      if (request === commandCardRequest.current) {
        log(`debug_find_command_cards 失败: ${err}`, "error");
      }
    } finally {
      if (request === commandCardRequest.current) setFindingCards(false);
    }
  }, [capture, commandCardConditions, commandCardRequest, commandCodeCatalog, setFindingCards, log, selectedCardServantIds, displayServantName, setCommandCardChecks, setCommandCardScreen, setCommandCards]);

  const readNpGauges = useCallback(
    async (options: { logResult: boolean; live: boolean }) => {
      const slots = await invoke<NoblePhantasmMatchDto[]>(
        options.live
          ? "debug_read_noble_phantasm_gauges_live"
          : "debug_read_noble_phantasm_gauges"
      );
      setNpGaugeSlots(slots);
      if (options.logResult) {
        const cardReadyCount = slots.filter((s) => s.cardReady === true).length;
        const gaugeReadyCount = slots.filter((s) => s.npGlowReady === true).length;
        const turnCount = slots[0]?.turnCountModelLabel ?? "未识别";
        const summary = slots
          .map(
            (s) =>
              `NP${s.slot + 1}:卡:${npCardStatus(s)} 条:${npGaugeStatus(s)}(${s.npGlowScore != null ? ` 端帽:${s.npGlowScore.toFixed(3)}` : ""
              }${s.gaugeDigitCount != null ? ` digit:${s.gaugeDigitCount}位` : ""}${s.gaugeHundredsVisible != null
                ? ` 百位:${s.gaugeHundredsVisible ? "有" : "无"}`
                : ""
              }${s.cardReady != null ? ` edge:${(s.edgeFrac * 100).toFixed(2)}%` : ""
              } 模型:${s.gaugeDigitModelLabels?.join("/") ?? "未识别"})`
          )
          .join("  ");
        const label = options.live ? "动态宝具识别" : "宝具识别";
        const ctcSummary = slots[0]?.turnSequenceValue != null
          ? ` · CNN-CTC 回合 ${slots[0].turnSequenceValue || "未识别"}；${slots.map((slot) =>
            `NP${slot.slot + 1}=${slot.gaugeSequenceValue || "未识别"}(${(slot.gaugeSequenceConfidence ?? 0).toFixed(3)}${slot.gaugeSequenceAccepted ? "" : " 拒绝"})`
          ).join("；")}`
          : "";
        log(`${label}: 回合 ${turnCount} · 卡 ${cardReadyCount}/${slots.length} · 条 ${gaugeReadyCount}/${slots.length} | ${summary}${ctcSummary}`);
      }
      return slots;
    },
    [log, setNpGaugeSlots]
  );

  const handleRecognizeDigitRegions = useCallback(async () => {
    if (!capture) return;
    setRecognizingDigitRegions(true);
    try {
      const slots = await readNpGauges({ logResult: false, live: false });
      const turnCount = slots[0]?.turnCountModelLabel ?? "未识别";
      const gauges = [...slots]
        .sort((left, right) => left.slot - right.slot)
        .map((slot) => {
          const digits = slot.gaugeDigitModelLabels ?? ["未识别", "未识别", "未识别"];
          return `NP${slot.slot + 1}[百=${digits[0] ?? "未识别"} 十=${digits[1] ?? "未识别"} 个=${digits[2] ?? "未识别"}]`;
        })
        .join("；");
      const ctcSummary = slots[0]?.turnSequenceValue != null
        ? `；CNN-CTC 回合=${slots[0].turnSequenceValue || "未识别"}；${slots.map((slot) =>
          `NP${slot.slot + 1}=${slot.gaugeSequenceValue || "未识别"}(${(slot.gaugeSequenceConfidence ?? 0).toFixed(3)}${slot.gaugeSequenceAccepted ? "" : " 拒绝"})`
        ).join("；")}`
        : "";
      log(`数字识别：回合=${turnCount}${gauges ? `；${gauges}` : ""}${ctcSummary}`);
    } catch (err) {
      log(`数字识别失败: ${err}`, "error");
    } finally {
      setRecognizingDigitRegions(false);
    }
  }, [capture, log, readNpGauges, setRecognizingDigitRegions]);

  const handleDebugNpGauges = useCallback(async () => {
    if (!capture) return;
    setDebuggingNpGauges(true);
    log("调用 debug_read_noble_phantasm_gauges");
    try {
      await readNpGauges({ logResult: true, live: false });
    } catch (err) {
      log(`debug_read_noble_phantasm_gauges 失败: ${err}`, "error");
    } finally {
      setDebuggingNpGauges(false);
    }
  }, [capture, log, readNpGauges, setDebuggingNpGauges]);

  const handleToggleDynamicNpGaugeDebug = useCallback(() => {
    setDynamicNpGaugeDebug((enabled) => {
      const next = !enabled;
      log(
        next
          ? "动态宝具识别已开启，每 1 秒连续采样"
          : "动态宝具识别已停止"
      );
      return next;
    });
  }, [log, setDynamicNpGaugeDebug]);

  useEffect(() => {
    if (!dynamicNpGaugeDebug) return;

    let cancelled = false;
    const poll = async () => {
      if (npGaugePollingInFlight.current) return;
      npGaugePollingInFlight.current = true;
      try {
        await readNpGauges({ logResult: true, live: true });
      } catch (err) {
        if (!cancelled) {
          log(`动态宝具识别失败: ${err}`, "error");
          setDynamicNpGaugeDebug(false);
        }
      } finally {
        npGaugePollingInFlight.current = false;
      }
    };

    poll();
    const intervalId = window.setInterval(poll, 200);
    return () => {
      cancelled = true;
      window.clearInterval(intervalId);
    };
  }, [dynamicNpGaugeDebug, log, npGaugePollingInFlight, readNpGauges, setDynamicNpGaugeDebug]);

  const handleReadBattleScene = useCallback(async () => {
    if (!capture) return;
    setReadingBattleScene(true);
    log("调用 debug_read_battle_scene");
    try {
      const result = await invoke<BattleSceneResultDto>(
        "debug_read_battle_scene"
      );
      setBattleScene(result);
      const anchor = `锚点 ${(result.anchorScore * 100).toFixed(1)}% (阈值 ${(
        result.labelThreshold * 100
      ).toFixed(0)}%)`;
      const digits =
        result.kept.length > 0
          ? `命中数字 [${result.kept
            .map((d) => `${d.value}@${(d.score * 100).toFixed(0)}%`)
            .join(", ")}]`
          : `数字 0 个 (阈值 ${(result.digitThreshold * 100).toFixed(0)}%)`;
      const trimNote =
        result.trimmedLeft + result.trimmedRight > 0
          ? ` | 已剔除 ${result.trimmedLeft + result.trimmedRight} 个噪声数字`
          : "";
      if (result.scene !== null && result.total !== null) {
        log(
          `战斗场景: ${result.scene}/${result.total} → 第 ${result.scene} 组指令 | ${anchor} | ${digits}${trimNote}`
        );
      } else {
        const reason = result.failReason ?? "unknown";
        const hint = BATTLE_SCENE_FAIL_HINTS[reason] ?? reason;
        log(
          `战斗场景: 未识别 (${hint}) | ${anchor} | ${digits}`,
          "warn"
        );
        if (result.missingDigitTemplates.length > 0) {
          log(
            `缺失数字模板: ${result.missingDigitTemplates.join(", ")}`,
            "warn"
          );
        }
      }
    } catch (err) {
      log(`debug_read_battle_scene 失败: ${err}`, "error");
    } finally {
      setReadingBattleScene(false);
    }
  }, [capture, log, setBattleScene, setReadingBattleScene]);

  const handleReadBondLevelUp = useCallback(async () => {
    if (!capture) return;
    setReadingBondLevelUp(true);
    log("调用 debug_read_bond_level_up");
    try {
      const result = await invoke<BondLevelUpReadResultDto>(
        "debug_read_bond_level_up"
      );
      setBondLevelUpResult(result);
      const confidence = result.confidence;
      const scoreText = [
        `anchor ${debugPercent(confidence?.anchor)}`,
        `level ${debugPercent(confidence?.bondLevelAfter)}`,
        `ocr ${debugPercent(confidence?.servantOcr)}`,
      ].join(" · ");
      if (result.ok) {
        log(
          `牵绊升级: Lv.${result.bondLevelAfter ?? "?"} · ${result.servantNameMatched ?? result.servantName ?? "未知从者"
          } | ${scoreText}`
        );
      } else {
        log(
          `牵绊升级: 未识别 (${result.reason ?? "unknown"}) | ${scoreText}`,
          "warn"
        );
      }
    } catch (err) {
      log(`debug_read_bond_level_up 失败: ${err}`, "error");
    } finally {
      setReadingBondLevelUp(false);
    }
  }, [capture, log, setBondLevelUpResult, setReadingBondLevelUp]);

  const handleFindAttackButton = useCallback(async () => {
    if (!capture) return;
    setFindingAttackButton(true);
    log("调用 debug_find_attack_button");
    try {
      const result = await invoke<AttackButtonResultDto>(
        "debug_find_attack_button"
      );
      setAttackButton(result);
      const scorePct = (result.score * 100).toFixed(1);
      const thresholdPct = (result.threshold * 100).toFixed(0);
      if (result.found) {
        log(
          `攻击按钮: ✓ ${scorePct}% / ${thresholdPct}% | 中心 (${result.matchX.toFixed(3)}, ${result.matchY.toFixed(3)}) | 点击 (${result.tapPoint.x.toFixed(3)}, ${result.tapPoint.y.toFixed(3)})`
        );
      } else {
        log(
          `攻击按钮: ✗ ${scorePct}% < ${thresholdPct}% | 模板 ${result.template}`,
          "warn"
        );
      }
    } catch (err) {
      log(`debug_find_attack_button 失败: ${err}`, "error");
    } finally {
      setFindingAttackButton(false);
    }
  }, [capture, log, setAttackButton, setFindingAttackButton]);

  const handleUseAllAvailableIds = useCallback(() => {
    setSelectedCardServantIds(availableServantIds);
  }, [availableServantIds, setSelectedCardServantIds]);

  const { handleFindEnhancementServant } = useDebugEnhancementRecognition({
    capture,
    displayServantName,
    enhancementServantId,
    enhancementServantThreshold,
    log,
    setEnhancementServantResult,
    setFindingEnhancementServant,
  });
  return {
    handleFindCommandCards,
    handleRecognizeDigitRegions,
    handleDebugNpGauges,
    handleToggleDynamicNpGaugeDebug,
    handleReadBattleScene,
    handleReadBondLevelUp,
    handleFindAttackButton,
    handleUseAllAvailableIds,
    handleFindEnhancementServant
  };
}
