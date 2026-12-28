export type AutomationStatus = "idle" | "starting" | "running" | "paused" | "finished" | "error";

export interface AutomationStatusPayload {
  status: AutomationStatus;
}

export function isAutomationRunning(payload: AutomationStatusPayload): boolean {
  return payload.status === "starting" || payload.status === "running" || payload.status === "paused";
}

export function isAutomationTerminal(payload: AutomationStatusPayload): boolean {
  return payload.status === "idle" || payload.status === "finished" || payload.status === "error";
}

/** A start names the team and what the player agreed to. The backend reads the rest
 * from the saved team, for every kind of run. */
export interface RunRequest {
  projectId: string;
  /** The player confirmed spending Saint Quartz on this run. Never spent without it. */
  quartzConfirmed?: boolean;
  /** Farm the route just located this many times, on natural AP. */
  farmRuns?: number;
}
