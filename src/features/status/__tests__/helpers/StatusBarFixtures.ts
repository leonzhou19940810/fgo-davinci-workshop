import { listen,type Event } from "@tauri-apps/api/event";
import { act } from "@testing-library/react";
import { vi } from "vitest";
import type { AutomationStatus } from "../../../../types/automation";
import type { Servant } from "../../../../types/servant";


// The default `invoke` mock in `setup.ts` returns "JP" for `get_server`
// and `false` for `get_use_bluestack`; individual tests below override
// `set_server` (and friends) per-call to assert specific behaviour
// without leaking into other tests.

// Capture the handler so tests can drive automation events through the
// component the same way the runners do.
export type AutomationPayload = { status: AutomationStatus };

export type AutomationListener = (event: Event<AutomationPayload>) => void;

export type AdbResetListener = (event: Event<string>) => void;


export const LOG_SERVANTS: Servant[] = [
  {
    id: 284,
    variantKey: "284",
    faceId: 800284,
    name_cn: "从者二八四",
    name_jp: "",
    name_en: "",
    class: "caster",
    rarity: 5,
  },
  {
    id: 16,
    variantKey: "16",
    faceId: 800016,
    name_cn: "从者十六",
    name_jp: "",
    name_en: "",
    class: "saber",
    rarity: 4,
  },
  {
    id: 309,
    variantKey: "309",
    faceId: 800309,
    name_cn: "从者三零九",
    name_jp: "",
    name_en: "",
    class: "pretender",
    rarity: 5,
  },
];


export function captureAutomationListener(
  targetEvent = "automation-status"
): { trigger: (status: AutomationStatus) => void } {
  const ref: { current: AutomationListener | null } = { current: null };
  vi.mocked(listen).mockImplementation(async (event, cb) => {
    if (event === targetEvent) {
      ref.current = cb as AutomationListener;
    }
    return () => {};
  });
  return {
    trigger: (status: AutomationStatus) => {
      // The mock unsubscribe returns a no-op so we just invoke the
      // captured callback with the same shape Tauri's `emit` produces.
      // act() is required so React flushes the resulting state update
      // before the test reads from the DOM.
      act(() => {
        ref.current?.({
          event: targetEvent,
          id: 0,
          payload: { status },
        } as Event<AutomationPayload>);
      });
    },
  };
}
