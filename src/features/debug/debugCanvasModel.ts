import screenshotRegionConfig from "../../../sidecar/cv-code/mash_cv/assets/digit_classifier/screenshot-regions-v1.json";
import type {
  AttackButtonResultDto,
  BattleSceneResultDto,
  CommandCardMatchDto,
  EnhancementServantMatchResultDto,
  FindSupportsResultDto,
  NoblePhantasmMatchDto,
  ProbeResult,
  RunnerCoordinatesDto,
  SupportCeArtworkCheckDto
} from "./debugTypes";

export function supportPanelShortLabel(panel: "owned" | "append" | null | undefined) {
  if (panel === "owned") return "持";
  if (panel === "append") return "追";
  return "";
}

export function supportPanelLevels(levels: (number | null)[] | undefined) {
  if (!levels || levels.length === 0) return "";
  return levels.map((level) => (level == null ? "-" : String(level))).join("/");
}

export function supportCeArtworkChecksTitle(
  checks: SupportCeArtworkCheckDto[] | undefined
) {
  if (!checks || checks.length === 0) return "";
  return checks
    .map((check) => {
      const marker = check.selected ? "*" : check.passed ? "✓" : "✗";
      return `${check.regionKind}:${check.variant} ${check.score.toFixed(3)}/${check.threshold.toFixed(2)}${marker}`;
    })
    .join(" · ");
}

export function npCardStatus(slot: NoblePhantasmMatchDto) {
  return slot.cardReady == null ? "?" : slot.cardReady ? "ready" : "miss";
}

export function npGaugeStatus(slot: NoblePhantasmMatchDto) {
  return slot.npGlowReady == null ? "?" : slot.npGlowReady ? "ready" : "miss";
}

export function npAnyReady(slot: NoblePhantasmMatchDto) {
  return slot.cardReady === true || slot.npGlowReady === true;
}

// Mirror the sidecar's red craft-essence icon ROI, projected from each
// confirm-button anchor. Each box uses its own score, not the aggregate.
export const SUPPORT_GRAND_BADGE_DX = -0.678125;

export const SUPPORT_GRAND_BADGE_DY = -0.01597222222222222;

export const SUPPORT_GRAND_BADGE_W = 43 / 2560;

export const SUPPORT_GRAND_BADGE_H = 50 / 1440;

export const SUPPORT_GRAND_BADGE_MATCH_THRESHOLD = 0.80;

const BATTLE_DIGIT_SOURCES = screenshotRegionConfig.screenshotTypes.battle.sources;

export const NP_GAUGE_CONFIG = BATTLE_DIGIT_SOURCES.find(
  (source) => source.name === "np_gauge"
);

if (!NP_GAUGE_CONFIG?.digitSlots) {
  throw new Error("battle screenshot regions must define NP gauge digit slots");
}

export const NP_GAUGE_REGIONS = NP_GAUGE_CONFIG.regions;

export const NP_GAUGE_SEQUENCE_REGIONS = NP_GAUGE_CONFIG.sequenceRegions;

export const NP_GAUGE_DIGIT_SLOT_REGIONS = NP_GAUGE_CONFIG.digitSlots.slots.map((slot) => ({
  x: slot.x / NP_GAUGE_CONFIG.digitSlots.referenceWidth,
  y: 0,
  w: slot.w / NP_GAUGE_CONFIG.digitSlots.referenceWidth,
  h: 1,
}));

export const TURN_COUNT_DIGIT_REGION = (() => {
  const region = BATTLE_DIGIT_SOURCES.find(
    (source) => source.name === "turn_count"
  )?.regions[0];
  if (!region) {
    throw new Error("battle screenshot regions must define turn_count");
  }
  return region;
})();

export const DIGIT_POSITION_LABELS = ["百位", "十位", "个位"] as const;

const DIGIT_SOURCE_LABELS: Record<string, string> = {
  enemy_hp: "敌方生命值",
  ally_hp: "己方生命值",
  battle_progress: "战斗场次",
  enemy_count: "敌方单位",
};

export const OTHER_DIGIT_SOURCE_REGIONS = BATTLE_DIGIT_SOURCES.filter(
  (source) => source.name !== "np_gauge" && source.name !== "turn_count"
).flatMap((source) =>
  source.regions.map((region) => ({
    key: `${source.name}-${region.slot}`,
    label: `CTC ${DIGIT_SOURCE_LABELS[source.name] ?? source.name}${source.regions.length > 1 ? region.slot + 1 : ""}`,
    region,
  }))
);

/**
 * All overlay state the canvas renders. The host component owns the
 * data; this component is purely presentational so it can be reused by
 * the in-page debug canvas and by the popout window (which is fed the
 * same shape via Tauri events from the main DebugPage).
 */
export interface DebugCanvasState {
  imageSrc: string | null;
  probes: ProbeResult[];
  commandCards: CommandCardMatchDto[];
  npGaugeSlots: NoblePhantasmMatchDto[];
  battleScene: BattleSceneResultDto | null;
  attackButton: AttackButtonResultDto | null;
  enhancementServantResult: EnhancementServantMatchResultDto | null;
  supportResult: FindSupportsResultDto | null;
  coordinates: RunnerCoordinatesDto | null;
  showDigitRecognitionRegions: boolean;
  showCoordOverlay: boolean;
  visibleCoordGroups: string[];
}

export interface DebugCanvasProps extends DebugCanvasState {
  onImgLoad?: (e: React.SyntheticEvent<HTMLImageElement>) => void;
  onImgError?: () => void;
  /** Tweak the wrapper class — used by the popout to fill the viewport. */
  className?: string;
  /** Optional placeholder text when no screenshot is loaded. */
  placeholder?: string;
}
