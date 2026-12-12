import { Box, Flex, Text } from "@radix-ui/themes";
import { DebugBattleOverlays } from "./DebugBattleOverlays";
import { DebugCoordinateOverlay } from "./DebugCoordinateOverlay";
import { DebugEnhancementOverlay } from "./DebugEnhancementOverlay";
import { DebugSupportOverlay } from "./DebugSupportOverlay";
import type { DebugCanvasProps } from "./debugCanvasModel";

/**
 * Renders the screenshot plus every overlay layer (probes, command
 * cards, NP gauges, battle scene, attack button, supports, coord overlay).
 * Extracted from DebugPage so the popout window can reuse it without
 * duplicating ~370 lines of overlay JSX.
 */
export function DebugCanvas({
  imageSrc,
  probes,
  commandCards,
  npGaugeSlots,
  battleScene,
  attackButton,
  enhancementServantResult,
  supportResult,
  coordinates,
  showDigitRecognitionRegions,
  showCoordOverlay,
  visibleCoordGroups,
  onImgLoad,
  onImgError,
  className,
  placeholder = "点击 截取画面 开始"
}: DebugCanvasProps) {
  const visibleSet = new Set(visibleCoordGroups);

  if (!imageSrc) {
    return (
      <Box className={`debug-canvas-wrapper${className ? ` ${className}` : ""}`}>
        <Flex
          align="center"
          justify="center"
          className="debug-canvas-placeholder"
        >
          <Text size="2" color="gray">
            {placeholder}
          </Text>
        </Flex>
      </Box>
    );
  }

  return (
    <Box className={`debug-canvas-wrapper${className ? ` ${className}` : ""}`}>
      <Box className="debug-canvas">
        <img
          src={imageSrc}
          alt="screenshot"
          className="debug-canvas-img"
          onLoad={onImgLoad}
          onError={onImgError}
        />
        <DebugBattleOverlays
          attackButton={attackButton}
          battleScene={battleScene}
          commandCards={commandCards}
          npGaugeSlots={npGaugeSlots}
          probes={probes}
          showDigitRecognitionRegions={showDigitRecognitionRegions}
        />

        <DebugEnhancementOverlay enhancementServantResult={enhancementServantResult} />

        <DebugSupportOverlay supportResult={supportResult} />

        <DebugCoordinateOverlay coordinates={coordinates} showCoordOverlay={showCoordOverlay} visibleSet={visibleSet} />
      </Box>
    </Box>
  );
}

export type { DebugCanvasProps, DebugCanvasState } from "./debugCanvasModel";
