import { useCallback } from "react";
import { invoke } from "../../tauri";
import type { SupportGrandBondCeMode } from "../../types/project";
import type { Servant } from "../../types/servant";
import {
  supportCeArtworkChecksText,
  supportCeIconChecksText,
  supportLevelList,
  supportPanelLabel,
  supportSkillDiagnosticsText
} from "./debugPageHelpers";
import type { LogEntry, ServantMetadataDto } from "./debugPageModel";
import type {
  DebugCaptureResult,
  FindSupportsResultDto
} from "./debugTypes";

export function useDebugSupportRecognition({
  capture,
  displayServantName,
  log,
  selectedSupportServant,
  setFindingSupports,
  setSupportMetadata,
  setSupportResult,
  supportCraftEssenceId,
  supportCraftEssenceMlbRequired,
  supportGrandBondCeMode,
  supportGrandCraftEssenceIds,
  supportGrandCraftEssenceMlbRequired,
  supportGrandStarMapScoreMin,
  supportMetadata,
  supportScoreGrandMode,
  supportServantId,
  supportServantVariantKey,
  supportStarMapScoreMin
}: {
  capture: DebugCaptureResult | null;
  displayServantName: (id: number) => string;
  log: (message: string, level?: LogEntry["level"]) => void;
  selectedSupportServant: Servant | null;
  setFindingSupports: React.Dispatch<React.SetStateAction<boolean>>;
  setSupportMetadata: React.Dispatch<React.SetStateAction<ServantMetadataDto | null>>;
  setSupportResult: React.Dispatch<React.SetStateAction<FindSupportsResultDto | null>>;
  supportCraftEssenceId: number | null;
  supportCraftEssenceMlbRequired: boolean;
  supportGrandBondCeMode: SupportGrandBondCeMode;
  supportGrandCraftEssenceIds: [number | null, number | null, number | null];
  supportGrandCraftEssenceMlbRequired: [boolean, boolean, boolean];
  supportGrandStarMapScoreMin: number | null;
  supportMetadata: ServantMetadataDto | null;
  supportScoreGrandMode: boolean;
  supportServantId: number | null;
  supportServantVariantKey: string | null;
  supportStarMapScoreMin: number | null;
}) {
  const handleFindSupports = useCallback(async () => {
    if (!capture || supportServantId === null) return;
    const servantVariantKey =
      selectedSupportServant?.variantKey ?? supportServantVariantKey;
    setFindingSupports(true);
    log(
      `调用 debug_find_supports (servant=${displayServantName(supportServantId)}, variant=${servantVariantKey ?? "未指定"})`
    );
    try {
      // Fetch metadata first so the log + side panel can show what we
      // actually fed the OCR detector (helpful when a row misses).
      let meta = supportMetadata;
      if (!meta || meta.id !== supportServantId) {
        meta = await invoke<ServantMetadataDto>("get_servant_metadata", {
          id: supportServantId,
          variantKey: servantVariantKey,
        });
        setSupportMetadata(meta);
        log(
          `加载从者元数据: ${meta.name} · 名称 [${meta.names.join(" / ")}] · 宝具 [${meta.npNames.join(" / ")}]`
        );
      }
      const result = await invoke<FindSupportsResultDto>(
        "debug_find_supports",
        {
          servantId: supportServantId,
          servantVariantKey,
          craftEssenceId: supportCraftEssenceId,
          grandCraftEssenceIds: supportGrandCraftEssenceIds,
          craftEssenceMlbRequired: supportCraftEssenceMlbRequired,
          grandCraftEssenceMlbRequired: [
            supportGrandCraftEssenceMlbRequired[0],
            false,
            supportGrandCraftEssenceMlbRequired[2],
          ],
          grandBondCeMode: supportGrandBondCeMode,
          supportGrandMode: supportScoreGrandMode,
          supportStarMapScoreMin,
          supportGrandStarMapScoreMin: supportScoreGrandMode
            ? supportGrandStarMapScoreMin
            : null,
        }
      );
      setSupportResult(result);
      const diag = result.diagnostics;
      const scoreFilter = result.scoreFilter;
      const cvInfo =
        diag.cvFingerprint || diag.cvFile
          ? ` · CV ${diag.cvFingerprint || "unknown"} split:${diag.supportSkillContourSplit ? "on" : "off"
          }`
          : "";
      log(
        `识别到 ${result.supports.length} 行助战 | OCR ${diag.fragmentCount} 片段` +
        ` · 名称候选 ${diag.nameCandidates.length}` +
        ` · 宝具候选 ${diag.npCandidates.length}` +
        cvInfo
      );
      if (
        scoreFilter &&
        (scoreFilter.starMapScoreMin != null ||
          (scoreFilter.grandMode && scoreFilter.grandStarMapScoreMin != null))
      ) {
        log(
          `分值筛选：星图 ≥ ${scoreFilter.starMapScoreMin ?? "任意"}` +
          (scoreFilter.grandMode
            ? ` · 冠位星图 ≥ ${scoreFilter.grandStarMapScoreMin ?? "任意"}`
            : "")
        );
      }
      // Surface the Grand craft-essence icon probe — info level on a hit
      // so it lines up with the runner's user-facing operation log,
      // muted-gray otherwise. `null`/`undefined` means the active
      // probe result is unavailable, so we
      // skip the line instead of pretending we know. Include the
      // per-anchor scores so a partly-Grand list ("row 1 是冠位, row
      // 2 不是") is obvious from the log alone — the aggregate flag
      // alone reads as "everything matched" on those frames.
      const grandScores = diag.grandIconAnchorScores ?? [];
      const grandThreshold = 0.80;
      const formatGrandScores = () =>
        grandScores.length === 0
          ? ""
          : ` [${grandScores
            .map((s, idx) => {
              if (s == null) return `#${idx + 1}=n/a`;
              const tick = s >= grandThreshold ? "✓" : "✗";
              return `#${idx + 1}=${s.toFixed(2)}${tick}`;
            })
            .join(", ")}]`;
      if (diag.isGrandSectionVisible === true) {
        log(
          `识别到冠位从者：助战编队确认按钮 ${(diag.confirmButtonAnchors ?? []).length
          } 个，其中至少一行命中冠位礼装图标${formatGrandScores()}`
        );
      } else if (diag.isGrandSectionVisible === false) {
        log(
          `未识别到冠位从者（${(diag.confirmButtonAnchors ?? []).length
          } 个助战编队确认按钮均未命中冠位礼装图标）${formatGrandScores()}`
        );
      }
      if (diag.nameOnlyFallback) {
        // Surface the degraded path immediately instead of waiting for
        // the user to expand the diagnostics panel — when this fires
        // the rows are real but their CE / NP cross-check was skipped.
        const why =
          diag.nameOnlyReason === "noNpExpected"
            ? "目标宝具没有可用的 CN OCR 名称映射"
            : diag.nameOnlyReason === "noNpAboveThreshold"
              ? "OCR 未找到匹配的宝具文本（mooncell 译名与游戏内不一致）"
              : "回退到仅按名称识别";
        log(`仅按名称识别（已跳过宝具核对）: ${why}`, "warn");
      }
      if (result.supports.length === 0) {
        log("未匹配到助战行 — 检查截图是否为助战选择画面", "warn");
        // When OCR ran but nothing matched, dump the closest 5 fragments
        // by best-NP-score so the user can immediately see what OCR
        // actually read in the NP region. Replaces the "lower the
        // threshold and re-run" round-trip.
        const frags = (diag.fragments ?? [])
          .filter((f) => f.text.trim().length > 0)
          .sort((a, b) => b.bestNpScore - a.bestNpScore)
          .slice(0, 5);
        for (const f of frags) {
          log(
            `  片段 '${f.text}' | 名称分 ${f.nameScore.toFixed(2)}` +
            ` | 宝具最佳 ${f.bestNpScore.toFixed(2)}` +
            (f.bestNpName ? ` (vs '${f.bestNpName}')` : "")
          );
        }
      } else {
        for (const s of result.supports) {
          const cePart = s.ce
            ? ` | 礼装 ${s.ce.score.toFixed(2)}/${s.ce.threshold.toFixed(2)} ${s.ce.passed ? "✓" : "✗"}`
            : "";
          const ceArtworkPart = supportCeArtworkChecksText(s.ce?.artworkChecks);
          const grandArtworkPart = (s.grandCes ?? [])
            .map((ce, index) => {
              const text = supportCeArtworkChecksText(ce.artworkChecks);
              return text ? `冠${index + 1} ${text}` : "";
            })
            .filter(Boolean)
            .join(" | ");
          const npPart = s.npText
            ? ` | 宝具='${s.npText}' (${s.npScore.toFixed(2)})`
            : ` | 宝具(未核对)`;
          const npLevelPart =
            s.npLevel != null ? ` | 宝具等级 ${s.npLevel}` : "";
          const servantLevelPart =
            s.servantLevel != null ? ` | 从者等级 ${s.servantLevel}` : "";
          const scorePart = s.starMapScore != null
            ? ` | 星图 ${s.starMapScore}${s.grandStarMapScore != null ? `/${s.grandStarMapScore}` : ""}`
            : "";
          const scoreFilterPart =
            s.scoreFilterPassed == null
              ? ""
              : s.scoreFilterPassed
                ? " | 分值筛选 ✓"
                : ` | 分值筛选 ✗ ${s.scoreFilterReason ?? "未达标"}`;
          const skillLevels =
            s.skillPanel === "append"
              ? supportLevelList(s.appendSkillLevels)
              : supportLevelList(s.skillLevels);
          const skillPart = s.skillPanel
            ? ` | ${supportPanelLabel(s.skillPanel)} ${skillLevels}`
            : "";
          const skillDiag = supportSkillDiagnosticsText(s.skillLevelDiagnostics);
          const skillDiagPart = skillDiag ? ` | 技能诊断 ${skillDiag}` : "";
          const scoreAnchorPart = s.scoreAnchor
            ? ` | 确认锚点 (${s.scoreAnchor.x.toFixed(3)}, ${s.scoreAnchor.y.toFixed(3)})`
            : " | 确认锚点未识别";
          const iconCheckPart = [
            ...(s.ce?.iconChecks ?? []),
            ...(s.grandCes ?? []).flatMap((ce) => ce.iconChecks ?? []),
          ];
          const iconCheckText = supportCeIconChecksText(iconCheckPart);
          log(
            `  行 y=${s.rowRegion.y.toFixed(3)} | 名称='${s.nameText}' (${s.nameScore.toFixed(2)})` +
            npPart +
            scorePart +
            scoreFilterPart +
            npLevelPart +
            servantLevelPart +
            skillPart +
            skillDiagPart +
            scoreAnchorPart +
            cePart +
            (ceArtworkPart ? ` | 礼装variants ${ceArtworkPart}` : "") +
            (grandArtworkPart ? ` | 冠位variants ${grandArtworkPart}` : "") +
            (iconCheckText ? ` | 图标 ${iconCheckText}` : "")
          );
        }
      }
    } catch (err) {
      log(`debug_find_supports 失败: ${err}`, "error");
    } finally {
      setFindingSupports(false);
    }
  }, [capture, supportServantId, selectedSupportServant?.variantKey, supportServantVariantKey, setFindingSupports, log, displayServantName, supportMetadata, supportCraftEssenceId, supportGrandCraftEssenceIds, supportCraftEssenceMlbRequired, supportGrandCraftEssenceMlbRequired, supportGrandBondCeMode, supportScoreGrandMode, supportStarMapScoreMin, supportGrandStarMapScoreMin, setSupportResult, setSupportMetadata]);
  return { handleFindSupports };
}
