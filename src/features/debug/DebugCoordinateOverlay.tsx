import { Box } from "@radix-ui/themes";
import type { DebugCanvasProps } from "./debugCanvasModel";

export function DebugCoordinateOverlay({ coordinates, showCoordOverlay, visibleSet }: Pick<DebugCanvasProps, "coordinates" | "showCoordOverlay"> & { visibleSet: Set<string> }) {
  return <>{showCoordOverlay &&
    coordinates?.groups
      .filter((g) => visibleSet.has(g.id))
      .flatMap((g) => [
        ...g.regions.map((r) => (
          <Box
            key={`coord-region-${g.id}-${r.label}`}
            className="debug-coord-region"
            style={{
              left: `${r.region.x * 100}%`,
              top: `${r.region.y * 100}%`,
              width: `${r.region.w * 100}%`,
              height: `${r.region.h * 100}%`,
            }}
            title={`${g.label} · ${r.label}`}
          >
            <span className="debug-coord-label">
              {g.label} · {r.label}
            </span>
          </Box>
        )),
        ...g.points.map((p) => (
          <Box
            key={`coord-dot-${g.id}-${p.label}`}
            className="debug-coord-dot"
            style={{
              left: `${p.point.x * 100}%`,
              top: `${p.point.y * 100}%`,
            }}
            title={`${g.label} · ${p.label} (${p.point.x.toFixed(3)}, ${p.point.y.toFixed(3)})`}
          >
            <span className="debug-coord-label">{p.label}</span>
          </Box>
        )),
      ])}</>;
}
