import { Suspense, useState } from "react";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Theme } from "@radix-ui/themes";
import { describe, expect, it, vi } from "vitest";
import { LazyPageErrorBoundary } from "../LazyPageErrorBoundary";
import { retryableLazy } from "../../../utils/retryableLazy";
import { FriendPointSummonPage } from "../../../features/friend-point-summon/FriendPointSummonPage";
import { invoke, listen } from "../../../tauri";

vi.mock("../../../tauri", () => ({
  invoke: vi.fn().mockResolvedValue(undefined),
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe("LazyPageErrorBoundary & retryableLazy", () => {
  it("re-invokes a rejected React.lazy loader on retry and recovers on the second attempt", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const user = userEvent.setup();

    let attempts = 0;
    const loader = vi.fn(async () => {
      attempts += 1;
      if (attempts === 1) {
        throw new Error("dynamic chunk load failed");
      }
      return { default: () => <div>loaded on retry</div> };
    });
    const LazyPanel = retryableLazy(loader);

    render(
      <Theme>
        <LazyPageErrorBoundary resetKey="settings:general">
          <Suspense fallback={<div>loading</div>}>
            <LazyPanel />
          </Suspense>
        </LazyPageErrorBoundary>
      </Theme>,
    );

    expect(await screen.findByRole("alert")).toHaveTextContent("dynamic chunk load failed");
    expect(loader).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole("button", { name: "重试加载" }));
    expect(await screen.findByText("loaded on retry")).toBeInTheDocument();
    expect(loader).toHaveBeenCalledTimes(2);

    errorSpy.mockRestore();
  });

  it("isolates settings chunk failures from a mounted running task page so Stop remains usable", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const user = userEvent.setup();
    vi.mocked(invoke).mockClear();
    vi.mocked(listen).mockClear();

    const BrokenSettings = retryableLazy(async () => {
      throw new Error("settings chunk unavailable");
    });

    function Shell() {
      const [settingsOpen, setSettingsOpen] = useState(false);
      return (
        <div>
          <button type="button" onClick={() => setSettingsOpen(true)}>打开设置</button>
          {settingsOpen && (
            <LazyPageErrorBoundary
              resetKey="settings:general"
              secondaryActionLabel="关闭设置"
              onSecondaryAction={() => setSettingsOpen(false)}
            >
              <Suspense fallback={<div>loading settings</div>}>
                <BrokenSettings />
              </Suspense>
            </LazyPageErrorBoundary>
          )}
          <div style={{ display: settingsOpen ? "none" : "contents" }}>
            <LazyPageErrorBoundary resetKey="view:friendPointSummon">
              <FriendPointSummonPage onBack={() => {}} />
            </LazyPageErrorBoundary>
          </div>
        </div>
      );
    }

    render(
      <Theme>
        <Shell />
      </Theme>,
    );

    await user.click(screen.getByRole("button", { name: "开始" }));
    expect(invoke).toHaveBeenCalledWith("start_friend_point_summon_automation");
    expect(screen.getByRole("button", { name: "停止" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "打开设置" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("settings chunk unavailable");

    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    const stopButton = screen.getByRole("button", { name: "停止" });
    expect(stopButton).toBeVisible();
    await user.click(stopButton);
    expect(invoke).toHaveBeenCalledWith("stop_friend_point_summon_automation");

    errorSpy.mockRestore();
  });

  it("retries a rejected lazy chunk automatically after closing and reopening its boundary", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const user = userEvent.setup();

    let attempts = 0;
    const loader = vi.fn(async () => {
      attempts += 1;
      if (attempts === 1) {
        throw new Error("transient settings load error");
      }
      return { default: () => <div>settings ready</div> };
    });
    const FlakySettings = retryableLazy(loader);

    function ToggleHost() {
      const [open, setOpen] = useState(true);
      return (
        <div>
          <button type="button" onClick={() => setOpen(true)}>重新打开</button>
          {open && (
            <LazyPageErrorBoundary
              resetKey="settings:general"
              secondaryActionLabel="关闭设置"
              onSecondaryAction={() => setOpen(false)}
            >
              <Suspense fallback={<div>loading</div>}>
                <FlakySettings />
              </Suspense>
            </LazyPageErrorBoundary>
          )}
        </div>
      );
    }

    render(
      <Theme>
        <ToggleHost />
      </Theme>,
    );

    expect(await screen.findByRole("alert")).toHaveTextContent("transient settings load error");
    expect(loader).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    await user.click(screen.getByRole("button", { name: "重新打开" }));
    expect(await screen.findByText("settings ready")).toBeInTheDocument();
    expect(loader).toHaveBeenCalledTimes(2);

    errorSpy.mockRestore();
  });
});
