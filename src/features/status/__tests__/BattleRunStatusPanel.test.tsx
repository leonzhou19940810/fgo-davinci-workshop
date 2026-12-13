import { screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { EMPTY_AP_RECOVERY_USAGE, type BattleDailyStatistics } from "../../../types/battleRunStatus";
import { BattleRunStatusPanel } from "../BattleRunStatusPanel";

describe("BattleRunStatusPanel local reliability summary", () => {
  it("renders zero-error 7-day local reliability summary even with zero today runs", () => {
    const daily: BattleDailyStatistics = {
      dayStartMs: 1_700_000_000_000,
      calculatedAtMs: 1_700_000_001_000,
      completedRuns: 0,
      durationMs: 0,
      apRecoveryUsage: EMPTY_AP_RECOVERY_USAGE,
      reliability: {
        windowDays: 7,
        totalSessions: 5,
        finishedSessions: 4,
        errorSessions: 0,
        interruptedSessions: 1,
        totalCompletedRuns: 42,
        meanRunsBeforeError: null,
      },
    };
    renderWithTheme(
      <BattleRunStatusPanel status={null} dailyStatistics={daily} onClose={vi.fn()} />,
    );
    expect(screen.getByText("近 7 日已结束：")).toBeInTheDocument();
    expect(screen.getByText("近 7 日已结束：")).toHaveStyle({
      minWidth: "max-content", whiteSpace: "nowrap",
    });
    expect(screen.getByText("累计 42 场 · 4/5 次完结 · 零报错")).toBeInTheDocument();
  });

  it("formats backend-computed mean runs before error when errors exist in the 7-day window", () => {
    const daily: BattleDailyStatistics = {
      dayStartMs: 1_700_000_000_000,
      calculatedAtMs: 1_700_000_001_000,
      completedRuns: 3,
      durationMs: 120_000,
      apRecoveryUsage: EMPTY_AP_RECOVERY_USAGE,
      reliability: {
        windowDays: 7,
        totalSessions: 6,
        finishedSessions: 4,
        errorSessions: 2,
        interruptedSessions: 0,
        totalCompletedRuns: 24,
        meanRunsBeforeError: 12,
      },
    };
    renderWithTheme(
      <BattleRunStatusPanel status={null} dailyStatistics={daily} onClose={vi.fn()} />,
    );
    expect(screen.getByText("累计 24 场 · 2 次异常（均值 12.0 场/异常）")).toBeInTheDocument();
  });
});
