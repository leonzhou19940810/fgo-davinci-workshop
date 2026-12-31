import { AP_RECOVERY_OPTIONS } from "../battle/battleRecoveryOptions";
import type { ChapterClearStart } from "../../types/chapterClear";

export function teamApples(team?: ChapterClearStart): string[] {
  return AP_RECOVERY_OPTIONS.filter(({ value }) =>
    value !== "rainbow" && team?.apRecoveryItems?.includes(value)).map(({ label }) => label);
}

export function resourceLimits(useTeapot = false): string {
  return useTeapot ? "有茶壶就用 · 禁石 · 禁令咒 · 禁风暴罐" : "禁石 · 禁令咒 · 禁茶壶/风暴罐";
}

export function freeQuestApLabel(spendAp: boolean, eatApples: boolean): string {
  if (!spendAp) return "只打 0 AP";
  return eatApples ? "消耗体力 · 自动吃苹果" : "消耗体力 · 不吃苹果";
}
