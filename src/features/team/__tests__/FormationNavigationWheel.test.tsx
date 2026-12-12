import { act, fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { FormationNavigationWheel } from "../FormationNavigationWheel";

it("curves the faces continuously between snap points and wraps without navigating", async () => {
  const user = userEvent.setup();
  const enter = vi.fn();
  const destinations = ["主页", "编队", "出击", "礼装强化", "友情点召唤"].map(label => ({ label, enter }));
  renderWithTheme(<FormationNavigationWheel destinations={destinations} />);
  await user.click(screen.getByRole("button", { name: "编队，切换页面" }));
  const list = screen.getByRole("listbox");
  const options = within(list);
  const center = options.getByRole("option", { name: "编队", selected: true });
  const front = center.style.transform;
  expect(front).not.toBe("");
  fireEvent.scroll(list, { target: { scrollTop: list.scrollTop + 8 } });
  expect(center).toHaveAttribute("aria-selected", "true");
  expect(center.style.transform).not.toBe(front);
  expect(Number(center.style.opacity)).toBeGreaterThan(Number(options.getByRole("option", { name: "出击" }).style.opacity));
  await user.keyboard("{Home}{ArrowUp}");
  expect(options.getByRole("option", { name: "友情点召唤", selected: true })).toBeVisible();
  expect(options.getAllByRole("option")).toHaveLength(destinations.length);
  await user.click(screen.getByRole("button", { name: "取消切换" }));
  expect(enter).not.toHaveBeenCalled();
  // Even if Radix retains the exiting DOM, the physical wheel resets too.
  expect(list.scrollTop).toBe(6 * 42);
  await user.click(screen.getByRole("button", { name: "编队，切换页面" }));
  expect(screen.getByRole("listbox").scrollTop).toBe(6 * 42);
  expect(screen.getByRole("option", { name: "编队", selected: true })).toBeVisible();
});

it("moves one item per mouse notch, settles trackpad motion, and never starts a task by scrolling", async () => {
  const user = userEvent.setup();
  const enter = vi.fn();
  const destinations = ["主页", "编队", "出击", "礼装强化", "友情点召唤"].map(label => ({ label, enter }));
  renderWithTheme(<FormationNavigationWheel destinations={destinations} />);
  await user.click(screen.getByRole("button", { name: "编队，切换页面" }));
  const list = screen.getByRole("listbox");
  const options = within(list);
  vi.useFakeTimers();
  try {
    fireEvent.wheel(list, { deltaY: 120, deltaMode: 0 });
    act(() => vi.advanceTimersByTime(180));
    expect(options.getByRole("option", { name: "出击", selected: true })).toBeVisible();
    fireEvent.wheel(list, { deltaY: -3, deltaMode: 1 });
    act(() => vi.advanceTimersByTime(180));
    expect(options.getByRole("option", { name: "编队", selected: true })).toBeVisible();
    for (let i = 0; i < 10; i++) fireEvent.wheel(list, { deltaY: 8, deltaMode: 0 });
    act(() => vi.advanceTimersByTime(180));
    expect(options.getByRole("option", { name: "出击", selected: true })).toBeVisible();
    expect(list.scrollTop % 42).toBe(0);
    fireEvent.wheel(list, { deltaY: 120, ctrlKey: true });
    fireEvent.wheel(list, { deltaX: 120, deltaY: 1 });
    expect(options.getByRole("option", { name: "出击", selected: true })).toBeVisible();
    expect(enter).not.toHaveBeenCalled();
  } finally { vi.useRealTimers(); }
});
