import { Box } from "@radix-ui/themes";
import type { DebugCanvasProps } from "./debugCanvasModel";
import {
  DIGIT_POSITION_LABELS,
  NP_GAUGE_DIGIT_SLOT_REGIONS,
  NP_GAUGE_REGIONS,
  NP_GAUGE_SEQUENCE_REGIONS,
  OTHER_DIGIT_SOURCE_REGIONS,
  TURN_COUNT_DIGIT_REGION,
  npAnyReady,
  npCardStatus,
  npGaugeStatus
} from "./debugCanvasModel";

export function DebugBattleOverlays({ attackButton, battleScene, commandCards, npGaugeSlots, probes, showDigitRecognitionRegions }: Pick<DebugCanvasProps, "attackButton" | "battleScene" | "commandCards" | "npGaugeSlots" | "probes" | "showDigitRecognitionRegions">) {
  return <>{probes.map((p, idx) =>
    p.match.found && p.match.region ? (
      <Box
        key={`box-${idx}`}
        className="debug-overlay-box"
        style={{
          left: `${p.match.region.x * 100}%`,
          top: `${p.match.region.y * 100}%`,
          width: `${p.match.region.w * 100}%`,
          height: `${p.match.region.h * 100}%`,
        }}
      >
        <span className="debug-overlay-label">
          {p.label} · {p.match.score.toFixed(2)}
        </span>
      </Box>
    ) : null
  )}
    {commandCards.flatMap((c) => {
      const overlays = [
        <Box
          key={`card-face-${c.slot}`}
          className="debug-overlay-box debug-overlay-face"
          style={{
            left: `${c.faceRegion.x * 100}%`,
            top: `${c.faceRegion.y * 100}%`,
            width: `${c.faceRegion.w * 100}%`,
            height: `${c.faceRegion.h * 100}%`,
          }}
        />,
        <Box
          key={`card-slot-${c.slot}`}
          className="debug-overlay-box debug-overlay-card"
          style={{
            left: `${c.cardRegion.x * 100}%`,
            top: `${c.cardRegion.y * 100}%`,
            width: `${c.cardRegion.w * 100}%`,
            height: `${c.cardRegion.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            C{c.slot + 1}
            {c.suit ? `·${c.suit.toUpperCase()}` : ""}
            {c.isSupport ? " · 助战✓" : c.supportIconScore != null ? " · 助战✗" : ""}
            {c.isStunned ? " · 无法行动" : ""}
            {c.supportIconScore != null ? ` ${c.supportIconScore.toFixed(2)}` : ""}
            {c.servantId !== undefined
              ? ` · ${c.servantId}@${c.ascension ?? "?"} (${(c.faceScore ?? 0).toFixed(2)})`
              : c.iconScore !== undefined
                ? ` · ${c.iconScore.toFixed(2)}`
                : ""}
          </span>
        </Box>,
      ];
      const code = c.commandCode;
      if (code) {
        const ownerUnknown = c.servantId == null;
        overlays.push(
          <Box
            key={`card-command-code-${c.slot}`}
            role="img"
            aria-label={`C${c.slot + 1} 纹章${ownerUnknown ? "候选" : "命中"}`}
            className={`debug-overlay-box debug-overlay-command-code${ownerUnknown ? " unconfirmed" : ""}`}
            style={{
              left: `${code.region.x * 100}%`,
              top: `${code.region.y * 100}%`,
              width: `${code.region.w * 100}%`,
              height: `${code.region.h * 100}%`,
            }}
          />
        );
      }
      if (c.iconRegion) {
        overlays.push(
          <Box
            key={`card-icon-${c.slot}`}
            className="debug-overlay-box debug-overlay-icon"
            style={{
              left: `${c.iconRegion.x * 100}%`,
              top: `${c.iconRegion.y * 100}%`,
              width: `${c.iconRegion.w * 100}%`,
              height: `${c.iconRegion.h * 100}%`,
            }}
          />
        );
      }
      if (c.supportIconRegion) {
        overlays.push(
          <Box
            key={`card-support-${c.slot}`}
            className={`debug-overlay-box ${c.isSupport
              ? "debug-overlay-support-name-cand"
              : "debug-overlay-support-np-cand"
              }`}
            style={{
              left: `${c.supportIconRegion.x * 100}%`,
              top: `${c.supportIconRegion.y * 100}%`,
              width: `${c.supportIconRegion.w * 100}%`,
              height: `${c.supportIconRegion.h * 100}%`,
            }}
          >
            <span className="debug-overlay-label">
              助战 {c.isSupport ? "✓" : "✗"}
              {c.supportIconScore != null
                ? ` ${c.supportIconScore.toFixed(2)}`
                : ""}
            </span>
          </Box>
        );
      }
      if (c.critDigitRegions) {
        c.critDigitRegions.forEach((r, idx) => {
          const read = c.critDigitReads?.[idx];
          const glyph =
            read && read.digit !== null && read.digit !== undefined
              ? String(read.digit)
              : "-";
          const label = read
            ? `${glyph}@${read.score.toFixed(2)}`
            : undefined;
          const kept = read?.kept ?? false;
          overlays.push(
            <Box
              key={`card-crit-${c.slot}-${idx}`}
              className={`debug-overlay-box debug-overlay-crit ${kept ? "debug-overlay-crit-kept" : "debug-overlay-crit-miss"
                }`}
              style={{
                left: `${r.x * 100}%`,
                top: `${r.y * 100}%`,
                width: `${r.w * 100}%`,
                height: `${r.h * 100}%`,
              }}
            >
              {label && (
                <span className="debug-overlay-label debug-overlay-crit-label">
                  {label}
                </span>
              )}
            </Box>
          );
        });
      }
      return overlays;
    })}
    {showDigitRecognitionRegions && (
      <>
        {OTHER_DIGIT_SOURCE_REGIONS.map(({ key, label, region }) => (
          <Box
            key={`digit-source-${key}`}
            className="debug-overlay-box debug-overlay-digit-source debug-overlay-other-digit-source"
            style={{
              left: `${region.x * 100}%`,
              top: `${region.y * 100}%`,
              width: `${region.w * 100}%`,
              height: `${region.h * 100}%`,
            }}
          >
            <span className="debug-overlay-label">{label}</span>
          </Box>
        ))}
        {NP_GAUGE_SEQUENCE_REGIONS.map((region, slot) => (
          <Box
            key={`np-sequence-${slot}`}
            className="debug-overlay-box debug-overlay-digit-source debug-overlay-sequence-source"
            style={{
              left: `${region.x * 100}%`,
              top: `${region.y * 100}%`,
              width: `${region.w * 100}%`,
              height: `${region.h * 100}%`,
            }}
          >
            <span className="debug-overlay-label">CTC NP{slot + 1}</span>
          </Box>
        ))}
        <Box
          className="debug-overlay-box debug-overlay-digit-source debug-overlay-turn-count"
          style={{
            left: `${TURN_COUNT_DIGIT_REGION.x * 100}%`,
            top: `${TURN_COUNT_DIGIT_REGION.y * 100}%`,
            width: `${TURN_COUNT_DIGIT_REGION.w * 100}%`,
            height: `${TURN_COUNT_DIGIT_REGION.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            回合数 {npGaugeSlots[0]?.turnCountModelLabel ?? "?"}
          </span>
        </Box>
        {NP_GAUGE_REGIONS.flatMap((gaugeRegion, slot) =>
          NP_GAUGE_DIGIT_SLOT_REGIONS.map((digitRegion, digitIndex) => {
            const value = npGaugeSlots.find((result) => result.slot === slot)
              ?.gaugeDigitModelLabels?.[digitIndex];
            return {
              key: `digit-region-${slot}-${digitIndex}`,
              label: `NP${slot + 1} ${DIGIT_POSITION_LABELS[digitIndex]} ${value ?? "?"}`,
              region: {
                x: gaugeRegion.x + digitRegion.x * gaugeRegion.w,
                y: gaugeRegion.y + digitRegion.y * gaugeRegion.h,
                w: digitRegion.w * gaugeRegion.w,
                h: digitRegion.h * gaugeRegion.h,
              },
            };
          })
        ).map(({ key, label, region }) => (
          <Box
            key={key}
            className="debug-overlay-box debug-overlay-digit-source debug-overlay-np-digit-source"
            style={{
              left: `${region.x * 100}%`,
              top: `${region.y * 100}%`,
              width: `${region.w * 100}%`,
              height: `${region.h * 100}%`,
            }}
          >
            <span className="debug-overlay-label">{label}</span>
          </Box>
        ))}
      </>
    )}
    {npGaugeSlots.map((s) => {
      const region = s.gaugeRegion ?? s.cardRegion;
      return (
        <Box
          key={`np-gauge-${s.slot}`}
          className={`debug-overlay-box debug-overlay-np-gauge ${npAnyReady(s) ? "debug-overlay-np-ready" : "debug-overlay-np-empty"
            }`}
          style={{
            left: `${region.x * 100}%`,
            top: `${region.y * 100}%`,
            width: `${region.w * 100}%`,
            height: `${region.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            NP{s.slot + 1} · 卡 {npCardStatus(s)} · 条 {npGaugeStatus(s)} ·{" "}
            {s.npGlowScore != null
              ? `端帽 ${s.npGlowScore.toFixed(3)}`
              : "端帽 ?"}
            {s.gaugeDigitCount != null ? ` · gauge ${s.gaugeDigitCount}位` : ""}
          </span>
          {s.npGlowRegion && (
            <span
              className={`debug-overlay-np-glow-slot ${s.npGlowReady ? "ready" : "miss"
                }`}
              style={{
                left: `${((s.npGlowRegion.x - region.x) / region.w) * 100}%`,
                top: `${((s.npGlowRegion.y - region.y) / region.h) * 100}%`,
                width: `${(s.npGlowRegion.w / region.w) * 100}%`,
                height: `${(s.npGlowRegion.h / region.h) * 100}%`,
              }}
              title={
                s.npGlowScore != null
                  ? `端帽亮度 ${s.npGlowScore.toFixed(3)}`
                  : "端帽亮度 ?"
              }
            />
          )}
        </Box>
      );
    })}
    {battleScene && (
      <>
        <Box
          key="battle-scene-region"
          className={`debug-overlay-box ${battleScene.scene !== null
            ? "debug-overlay-np-ready"
            : "debug-overlay-np-empty"
            }`}
          style={{
            left: `${battleScene.region.x * 100}%`,
            top: `${battleScene.region.y * 100}%`,
            width: `${battleScene.region.w * 100}%`,
            height: `${battleScene.region.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            战斗场景{" "}
            {battleScene.scene !== null && battleScene.total !== null
              ? `${battleScene.scene}/${battleScene.total}`
              : "未识别"}
          </span>
        </Box>
        {battleScene.anchorBox && (
          <Box
            key="battle-scene-anchor"
            className="debug-overlay-box debug-overlay-support-region"
            style={{
              left: `${battleScene.anchorBox.x * 100}%`,
              top: `${battleScene.anchorBox.y * 100}%`,
              width: `${battleScene.anchorBox.w * 100}%`,
              height: `${battleScene.anchorBox.h * 100}%`,
            }}
          >
            <span className="debug-overlay-label">
              BATTLE 锚点 {(battleScene.anchorScore * 100).toFixed(0)}%
            </span>
          </Box>
        )}
        {battleScene.candidates.map((d, i) => {
          const isKept = battleScene.kept.some(
            (k) =>
              k.value === d.value &&
              Math.abs(k.region.x - d.region.x) < 1e-6 &&
              Math.abs(k.region.y - d.region.y) < 1e-6
          );
          return (
            <Box
              key={`battle-scene-digit-${i}`}
              className={`debug-overlay-box ${isKept
                ? "debug-overlay-support-name-cand"
                : "debug-overlay-support-np-cand"
                }`}
              style={{
                left: `${d.region.x * 100}%`,
                top: `${d.region.y * 100}%`,
                width: `${d.region.w * 100}%`,
                height: `${d.region.h * 100}%`,
              }}
            >
              <span className="debug-overlay-label">
                {d.value} · {(d.score * 100).toFixed(0)}%
                {isKept ? "" : " (drop)"}
              </span>
            </Box>
          );
        })}
      </>
    )}
    {attackButton && (
      <>
        <Box
          key="attack-button-region"
          className={`debug-overlay-box ${attackButton.found
            ? "debug-overlay-np-ready"
            : "debug-overlay-np-empty"
            }`}
          style={{
            left: `${attackButton.region.x * 100}%`,
            top: `${attackButton.region.y * 100}%`,
            width: `${attackButton.region.w * 100}%`,
            height: `${attackButton.region.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            攻击按钮 · {(attackButton.score * 100).toFixed(1)}% /{" "}
            {(attackButton.threshold * 100).toFixed(0)}%{" "}
            {attackButton.found ? "✓" : "✗"}
          </span>
        </Box>
        {attackButton.matchRegion && attackButton.found && (
          <Box
            key="attack-button-match"
            className="debug-overlay-box debug-overlay-face"
            style={{
              left: `${attackButton.matchRegion.x * 100}%`,
              top: `${attackButton.matchRegion.y * 100}%`,
              width: `${attackButton.matchRegion.w * 100}%`,
              height: `${attackButton.matchRegion.h * 100}%`,
            }}
          />
        )}
        <Box
          key="attack-button-tap"
          className="debug-coord-dot"
          style={{
            left: `${attackButton.tapPoint.x * 100}%`,
            top: `${attackButton.tapPoint.y * 100}%`,
          }}
          title={`tap (${attackButton.tapPoint.x.toFixed(3)}, ${attackButton.tapPoint.y.toFixed(3)})`}
        >
          <span className="debug-coord-label">点击</span>
        </Box>
      </>
    )}</>;
}
