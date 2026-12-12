import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { invoke, listen } from "../../../tauri";
import { useAccountResourceCounts } from "../useAccountResourceCounts";
import type { AccountResourceCounts } from "../../../types/accountResources";
vi.mock("../../../tauri", () => ({ invoke: vi.fn(), listen: vi.fn(async () => () => {}) }));
const snapshot = (count: number): AccountResourceCounts => ({ status: "available", server: "CN", capturedAt: 1, syncedAt: 2, itemsCapturedAt: 1, masterCapturedAt: 1, counts: { gold: count, silver: 0, blue: null, copper: 1, saintQuartz: null, stormPods: 0, manaPrisms: null } });
beforeEach(() => vi.clearAllMocks());
it("isolates late responses after switching server/project scope", async () => {
  let old!: (value: AccountResourceCounts) => void;
  vi.mocked(invoke).mockImplementationOnce(() => new Promise(resolve => { old = resolve; })).mockResolvedValueOnce(snapshot(2));
  const { result, rerender } = renderHook(({ scope }) => useAccountResourceCounts(scope), { initialProps: { scope: "CN:a" } });
  rerender({ scope: "JP:b" });
  await waitFor(() => expect(result.current.snapshot?.counts.gold).toBe(2));
  await act(async () => old(snapshot(999)));
  expect(result.current.snapshot?.counts.gold).toBe(2);
});
it("clears the old account immediately and ignores its in-flight response after a profile change", async () => {
  let first!: (value: AccountResourceCounts) => void;
  let next!: (value: AccountResourceCounts) => void;
  vi.mocked(invoke).mockImplementationOnce(() => new Promise(resolve => { first = resolve; }))
    .mockImplementationOnce(() => new Promise(resolve => { next = resolve; }));
  const { result } = renderHook(() => useAccountResourceCounts("CN:a"));
  const notify = vi.mocked(listen).mock.calls[0][1];
  await act(async () => notify({ event: "profile-changed", id: 1, payload: { id: "other" } }));
  await act(async () => first(snapshot(999)));
  expect(result.current.snapshot).toBeNull();
  await act(async () => next(snapshot(7)));
  expect(result.current.snapshot?.counts.gold).toBe(7);
});
it("preserves explicit zero and unknown, and a failed read never exposes the older quantity", async () => {
  vi.mocked(invoke).mockResolvedValueOnce(snapshot(5)).mockRejectedValueOnce(new Error("offline"));
  const { result } = renderHook(() => useAccountResourceCounts("CN:a"));
  await waitFor(() => expect(result.current.snapshot?.counts.silver).toBe(0));
  expect(result.current.snapshot?.counts.blue).toBeNull();
  act(() => result.current.refresh());
  await waitFor(() => expect(result.current.error).toBe("Error: offline"));
  expect(result.current.snapshot).toBeNull();
});
