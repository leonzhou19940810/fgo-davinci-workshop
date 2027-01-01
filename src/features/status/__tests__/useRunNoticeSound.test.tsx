import { act, render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { listen } from "../../../tauri";
import { useRunNoticeSound } from "../useRunNoticeSound";

vi.mock("../../../tauri", () => ({ listen: vi.fn() }));
afterEach(() => vi.unstubAllGlobals());

function Page() {
  useRunNoticeSound();
  return null;
}

it("sounds two tones for every notice and stops listening with the page", async () => {
  const started: number[] = [];
  const resume = vi.fn(async () => {});
  vi.stubGlobal("AudioContext", class {
    currentTime = 0;
    destination = {};
    resume = resume;
    close = vi.fn(async () => {});
    createGain = () => ({
      gain: { setValueAtTime: vi.fn(), exponentialRampToValueAtTime: vi.fn() },
      connect: vi.fn(),
    });
    createOscillator = () => ({
      frequency: { value: 0 }, connect: (next: unknown) => next,
      start: (at: number) => { started.push(at); }, stop: vi.fn(),
    });
  });
  const stop = vi.fn();
  let notice!: () => void;
  vi.mocked(listen).mockImplementation(async (event, handler) => {
    expect(event).toBe("run-notice");
    notice = handler as unknown as () => void;
    return stop;
  });
  const page = render(<Page />);
  act(() => notice());
  expect(started).toHaveLength(2);
  expect(resume).toHaveBeenCalledOnce();
  await act(async () => page.unmount());
  expect(stop).toHaveBeenCalledOnce();
});
