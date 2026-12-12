import { Box } from "@radix-ui/themes";
import type { DebugCanvasProps } from "./debugCanvasModel";

export function DebugEnhancementOverlay({ enhancementServantResult }: Pick<DebugCanvasProps, "enhancementServantResult">) {
  return <>{enhancementServantResult && (
    <>
      <Box
        key="enhancement-servant-search"
        className="debug-overlay-box debug-overlay-support-region"
        style={{
          left: `${enhancementServantResult.searchRegion.x * 100}%`,
          top: `${enhancementServantResult.searchRegion.y * 100}%`,
          width: `${enhancementServantResult.searchRegion.w * 100}%`,
          height: `${enhancementServantResult.searchRegion.h * 100}%`,
        }}
      >
        <span className="debug-overlay-label">
          强化从者 #{enhancementServantResult.servantId}
        </span>
      </Box>
      {enhancementServantResult.anchors.map((a, i) => (
        <Box
          key={`enhancement-anchor-${i}`}
          className="debug-overlay-box debug-overlay-support-name-cand"
          style={{
            left: `${a.x * 100}%`,
            top: `${a.y * 100}%`,
            width: `${a.w * 100}%`,
            height: `${a.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            anchor · e{a.edgeScore.toFixed(2)} · g{a.grayScore.toFixed(2)}
          </span>
        </Box>
      ))}
      {enhancementServantResult.gridCells.map((c) => (
        <Box
          key={`enhancement-cell-${c.row}-${c.col}`}
          className="debug-overlay-box debug-overlay-card"
          style={{
            left: `${c.region.x * 100}%`,
            top: `${c.region.y * 100}%`,
            width: `${c.region.w * 100}%`,
            height: `${c.region.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            r{c.row}c{c.col}
          </span>
        </Box>
      ))}
      {enhancementServantResult.best?.region ? (
        <Box
          key="enhancement-best-face"
          className={`debug-overlay-box ${enhancementServantResult.best.found
            ? "debug-overlay-support-name-cand"
            : "debug-overlay-support-np-cand"
            }`}
          style={{
            left: `${enhancementServantResult.best.region.x * 100}%`,
            top: `${enhancementServantResult.best.region.y * 100}%`,
            width: `${enhancementServantResult.best.region.w * 100}%`,
            height: `${enhancementServantResult.best.region.h * 100}%`,
          }}
        >
          <span className="debug-overlay-label">
            best r{enhancementServantResult.best.row}c
            {enhancementServantResult.best.col} ·{" "}
            {enhancementServantResult.best.score.toFixed(2)}
            {enhancementServantResult.best.found ? "" : " ✗"}
          </span>
        </Box>
      ) : null}
    </>
  )}</>;
}
