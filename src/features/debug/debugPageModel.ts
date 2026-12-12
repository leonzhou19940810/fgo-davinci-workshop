import type { CraftEssence } from "../../types/craftEssence";
import type { Servant } from "../../types/servant";
import type { Server } from "../../types/server";
import type {
  NoblePhantasmMatchDto
} from "./debugTypes";

export interface ServantMetadataDto {
  id: number;
  name: string;
  names: string[];
  npNames: string[];
}

export interface LogEntry {
  time: string;
  level: "info" | "warn" | "error";
  message: string;
}

export interface DebugPageProps {
  onBack: () => void;
  server: Server | null;
  assetRevision: number;
  servants: Servant[];
  craftEssences: CraftEssence[];
  /**
   * Front-line servant ids (party slots 0–2 + support, deduped) derived
   * from the currently active project. Used to seed the "候选从者 id"
   * input so the face-matcher has candidates to compare against on first
   * click — without this, the input is empty and every card returns as
   * "未识别从者", which is what tripped users up before. Pass `[]` when
   * no project is active or none of the slots have a servant pinned.
   */
  defaultCardServantIds: number[];
}

export type DebugServantPickerTarget = "card" | "commandCode" | "support" | "enhancement";

export function npCardStatus(slot: NoblePhantasmMatchDto) {
  return slot.cardReady == null ? "unknown" : slot.cardReady ? "ready" : "not ready";
}

export function npGaugeStatus(slot: NoblePhantasmMatchDto) {
  return slot.npGlowReady == null ? "unknown" : slot.npGlowReady ? "ready" : "not ready";
}

export function npAnyReady(slot: NoblePhantasmMatchDto) {
  return slot.cardReady === true || slot.npGlowReady === true;
}

export function npAllUnknown(slot: NoblePhantasmMatchDto) {
  return slot.cardReady == null && slot.npGlowReady == null;
}

export function debugPercent(value: number | null | undefined) {
  return typeof value === "number" && Number.isFinite(value)
    ? `${(value * 100).toFixed(1)}%`
    : "—";
}
