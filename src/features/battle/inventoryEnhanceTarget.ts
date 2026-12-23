import type { EmberTarget } from "../../types/emberWorkflow";

export function captureError(targets: EmberTarget[], next: EmberTarget): string | null {
  if (targets.length >= 5) return "最多记录 5 名从者。";
  if (!next.serial || !next.servant?.trim() || !next.thumbnail?.length || next.portrait?.length !== 360
    || next.hp == null || next.attack == null || next.current < 1 || !next.cap) {
    return "未能完整记录从者，请核对强化页后重试。";
  }
  if (next.current >= next.cap || !next.remaining) return "当前从者已到达等级上限，请选择其他从者。";
  if (targets.some(target => target.serial !== next.serial)) return "这些从者来自不同设备，请连接原设备后重试。";
  if (targets.some(t => t.servant === next.servant && t.current === next.current && t.cap === next.cap
    && t.hp === next.hp && t.attack === next.attack && t.remaining === next.remaining
    && t.portrait.length === next.portrait.length
    && t.portrait.reduce((sum, pixel, i) => sum + Math.abs(pixel - next.portrait[i]), 0) <= 360 * 4)) {
    return "这名从者已记录，或与已记录的目标无法区分。";
  }
  return null;
}
