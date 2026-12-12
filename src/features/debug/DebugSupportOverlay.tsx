import { Box } from "@radix-ui/themes";
import type { DebugCanvasProps } from "./debugCanvasModel";
import {
  SUPPORT_GRAND_BADGE_DX,
  SUPPORT_GRAND_BADGE_DY,
  SUPPORT_GRAND_BADGE_H,
  SUPPORT_GRAND_BADGE_MATCH_THRESHOLD,
  SUPPORT_GRAND_BADGE_W,
  supportCeArtworkChecksTitle,
  supportPanelLevels,
  supportPanelShortLabel
} from "./debugCanvasModel";

export function DebugSupportOverlay({ supportResult }: Pick<DebugCanvasProps, "supportResult">) {
  return <>{supportResult && (
    <>
      <Box
        key="support-list-region"
        className="debug-overlay-box debug-overlay-support-region"
        style={{
          left: `${supportResult.diagnostics.listRegion.x * 100}%`,
          top: `${supportResult.diagnostics.listRegion.y * 100}%`,
          width: `${supportResult.diagnostics.listRegion.w * 100}%`,
          height: `${supportResult.diagnostics.listRegion.h * 100}%`,
        }}
      >
        <span className="debug-overlay-label">助战列表</span>
      </Box>
      {supportResult.diagnostics.supportRowAnchorSearchRegion ? (
        <Box
          key="support-row-anchor-search-region"
          className="debug-overlay-box debug-overlay-support-anchor-search"
          style={{
            left: `${supportResult.diagnostics.supportRowAnchorSearchRegion.x * 100}%`,
            top: `${supportResult.diagnostics.supportRowAnchorSearchRegion.y * 100}%`,
            width: `${supportResult.diagnostics.supportRowAnchorSearchRegion.w * 100}%`,
            height: `${supportResult.diagnostics.supportRowAnchorSearchRegion.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">确认搜索</span>
        </Box>
      ) : null}
      {supportResult.diagnostics.nameCandidates.map((c, i) => (
        <Box
          key={`support-name-cand-${i}`}
          className="debug-overlay-box debug-overlay-support-name-cand"
          style={{
            left: `${c.region.x * 100}%`,
            top: `${c.region.y * 100}%`,
            width: `${c.region.w * 100}%`,
            height: `${c.region.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            名 {c.score.toFixed(2)} · {c.text}
            {c.matchedName ? ` → ${c.matchedName}` : ""}
          </span>
        </Box>
      ))}
      {supportResult.diagnostics.npCandidates.map((c, i) => (
        <Box
          key={`support-np-cand-${i}`}
          className="debug-overlay-box debug-overlay-support-np-cand"
          style={{
            left: `${c.region.x * 100}%`,
            top: `${c.region.y * 100}%`,
            width: `${c.region.w * 100}%`,
            height: `${c.region.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            宝 {c.score.toFixed(2)} · {c.text}
            {c.matchedName ? ` (${c.matchedName})` : ""}
          </span>
        </Box>
      ))}
      {supportResult.supports.map((s, i) => (
        <Box
          key={`support-row-${i}`}
          className="debug-overlay-box debug-overlay-support-row"
          style={{
            left: `${s.rowRegion.x * 100}%`,
            top: `${s.rowRegion.y * 100}%`,
            width: `${s.rowRegion.w * 100}%`,
            height: `${s.rowRegion.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            助战 {i + 1} · 名 {s.nameScore.toFixed(2)} · 宝{" "}
            {s.npScore.toFixed(2)}
            {s.npLevel != null ? ` · 宝Lv${s.npLevel}` : ""}
            {s.servantLevel != null ? ` · 从者Lv${s.servantLevel}` : ""}
            {s.starMapScore != null
              ? ` · 星图${s.starMapScore}${s.grandStarMapScore != null ? `/${s.grandStarMapScore}` : ""}`
              : ""}
            {s.scoreFilterPassed === true ? " · 分值✓" : ""}
            {s.scoreFilterPassed === false ? " · 分值✗" : ""}
            {s.skillPanel
              ? ` · ${supportPanelShortLabel(s.skillPanel)} ${s.skillPanel === "append"
                ? supportPanelLevels(s.appendSkillLevels)
                : supportPanelLevels(s.skillLevels)
              }`
              : ""}
          </span>
        </Box>
      ))}
      {supportResult.supports.map((s, i) => (
        <Box
          key={`support-tap-${i}`}
          className="debug-coord-dot debug-overlay-support-tap"
          style={{
            left: `${s.tap.x * 100}%`,
            top: `${s.tap.y * 100}%`,
          }}
          title={`tap (${s.tap.x.toFixed(3)}, ${s.tap.y.toFixed(3)})`}
        >
          <span className="debug-coord-label">点击 {i + 1}</span>
        </Box>
      ))}
      {supportResult.supports.map((s, i) =>
        s.scoreAnchor ? (
          <Box
            key={`support-score-anchor-${i}`}
            className="debug-overlay-box debug-overlay-support-score-anchor"
            style={{
              left: `${s.scoreAnchor.x * 100}%`,
              top: `${s.scoreAnchor.y * 100}%`,
              width: `${s.scoreAnchor.w * 100}%`,
              height: `${s.scoreAnchor.h * 100}%`,
            }}
            title={`row anchor (${s.scoreAnchor.x.toFixed(3)}, ${s.scoreAnchor.y.toFixed(3)}, ${s.scoreAnchor.w.toFixed(3)}, ${s.scoreAnchor.h.toFixed(3)})`}
          >
            <span className="debug-overlay-label">确认 {i + 1}</span>
          </Box>
        ) : null
      )}
      {supportResult.supports.map((s, i) =>
        s.scoreRegion ? (
          <Box
            key={`support-score-region-${i}`}
            className={`debug-overlay-box debug-overlay-support-score-region${s.scoreFilterPassed === false ? " missed" : ""}`}
            style={{
              left: `${s.scoreRegion.x * 100}%`,
              top: `${s.scoreRegion.y * 100}%`,
              width: `${s.scoreRegion.w * 100}%`,
              height: `${s.scoreRegion.h * 100}%`,
            }}
            title={`score OCR ${s.scoreText ?? ""}`}
          >
            <span className="debug-overlay-label">
              分值 {s.starMapScore ?? "?"}
              {s.grandStarMapScore != null ? `/${s.grandStarMapScore}` : ""}
              {s.scoreFilterPassed === true ? " ✓" : ""}
              {s.scoreFilterPassed === false ? " ✗" : ""}
            </span>
          </Box>
        ) : null
      )}
      {/* 冠位概念礼装图标 ROIs — one per confirm-button anchor.
               Colour mirrors *that row's individual* score from
               `grandIconAnchorScores` (green when the row's score
               clears the sidecar threshold, gray otherwise). When the
               score is null the ROI clipped past the frame edge — we
               still draw a placeholder so the operator can see why
               that row isn't classified. When the active server
               bundle doesn't ship the template the aggregate flag is
               null/undefined and we hide the overlay entirely. */}
      {supportResult.diagnostics.isGrandSectionVisible != null &&
        (supportResult.diagnostics.confirmButtonAnchors ?? []).map(
          (anchor, i) => {
            const badgeX = anchor.x + SUPPORT_GRAND_BADGE_DX;
            const badgeY = anchor.y + SUPPORT_GRAND_BADGE_DY;
            // A missing per-row score stays unclassified.
            const score =
              supportResult.diagnostics.grandIconAnchorScores?.[i] ??
              null;
            const hit =
              score == null
                ? false
                : score >= SUPPORT_GRAND_BADGE_MATCH_THRESHOLD;
            return (
              <Box
                key={`support-grand-badge-${i}`}
                className={`debug-overlay-box debug-overlay-support-grand-badge${hit ? " hit" : " miss"
                  }`}
                style={{
                  left: `${badgeX * 100}%`,
                  top: `${badgeY * 100}%`,
                  width: `${SUPPORT_GRAND_BADGE_W * 100}%`,
                  height: `${SUPPORT_GRAND_BADGE_H * 100}%`,
                }}
                title={
                  `grand-badge ROI for anchor #${i + 1}` +
                  ` (${badgeX.toFixed(3)}, ${badgeY.toFixed(3)},` +
                  ` ${SUPPORT_GRAND_BADGE_W.toFixed(3)},` +
                  ` ${SUPPORT_GRAND_BADGE_H.toFixed(3)})` +
                  (score == null
                    ? ` score=n/a`
                    : ` score=${score.toFixed(3)} (threshold ${SUPPORT_GRAND_BADGE_MATCH_THRESHOLD.toFixed(2)})`)
                }
              >
                <span className="debug-overlay-label">
                  冠 {hit ? "✓" : "✗"}
                  {score != null ? ` ${score.toFixed(2)}` : ""}
                </span>
              </Box>
            );
          }
        )}
      {supportResult.supports.map((s, i) =>
        s.ce ? (
          <Box
            key={`support-ce-${i}`}
            className="debug-overlay-box debug-overlay-support-ce"
            style={{
              left: `${s.ce.region.x * 100}%`,
              top: `${s.ce.region.y * 100}%`,
              width: `${s.ce.region.w * 100}%`,
              height: `${s.ce.region.h * 100}%`,
              outline: `2px solid ${s.ce.passed ? "#3fb950" : "#f85149"}`,
            }}
            title={
              s.ce.error
                ? `CE verify error: ${s.ce.error}`
                : `CE score ${s.ce.score.toFixed(3)} (threshold ${s.ce.threshold.toFixed(2)})${supportCeArtworkChecksTitle(s.ce.artworkChecks) ? ` | variants ${supportCeArtworkChecksTitle(s.ce.artworkChecks)}` : ""}`
            }
          >
            <span className="debug-overlay-label">
              礼 {s.ce.score.toFixed(2)}/{s.ce.threshold.toFixed(2)}{" "}
              {s.ce.passed ? "✓" : "✗"}
            </span>
          </Box>
        ) : null
      )}
      {supportResult.supports.flatMap((s, rowIndex) =>
        (s.grandCes ?? []).map((ce, ceIndex) => (
          <Box
            key={`support-grand-ce-${rowIndex}-${ceIndex}`}
            className="debug-overlay-box debug-overlay-support-ce"
            style={{
              left: `${ce.region.x * 100}%`,
              top: `${ce.region.y * 100}%`,
              width: `${ce.region.w * 100}%`,
              height: `${ce.region.h * 100}%`,
              outline: `2px solid ${ce.passed ? "#3fb950" : "#f85149"}`,
            }}
            title={
              ce.error
                ? `Grand CE ${ceIndex + 1} verify error: ${ce.error}`
                : `Grand CE ${ceIndex + 1} score ${ce.score.toFixed(3)} (threshold ${ce.threshold.toFixed(2)})${supportCeArtworkChecksTitle(ce.artworkChecks) ? ` | variants ${supportCeArtworkChecksTitle(ce.artworkChecks)}` : ""}`
            }
          >
            <span className="debug-overlay-label">
              冠{ceIndex + 1} {ce.score.toFixed(2)}/
              {ce.threshold.toFixed(2)} {ce.passed ? "✓" : "✗"}
            </span>
          </Box>
        ))
      )}
      {supportResult.supports.flatMap((s, rowIndex) => {
        const checks = [
          ...(s.ce?.iconChecks ?? []),
          ...(s.grandCes ?? []).flatMap((ce) => ce.iconChecks ?? []),
        ];
        return checks.map((check, checkIndex) => (
          <Box
            key={`support-ce-icon-${rowIndex}-${checkIndex}-${check.kind}`}
            className="debug-overlay-box debug-overlay-support-ce"
            style={{
              left: `${check.region.x * 100}%`,
              top: `${check.region.y * 100}%`,
              width: `${check.region.w * 100}%`,
              height: `${check.region.h * 100}%`,
              outline: `2px dashed ${check.passed ? "#3fb950" : "#f85149"}`,
            }}
            title={`${check.kind} ${check.templateKey} ${check.score.toFixed(3)} / ${check.threshold.toFixed(2)}`}
          >
            <span className="debug-overlay-label">
              {check.kind} {check.score.toFixed(2)} {check.passed ? "✓" : "✗"}
            </span>
          </Box>
        ));
      })}
    </>
  )}</>;
}
