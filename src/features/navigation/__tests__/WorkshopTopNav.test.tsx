import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { WorkshopTopNav } from "../WorkshopTopNav";

it.each(["JP", "TW", null] as const)("keeps CN tools discoverable on %s", async server => {
  const user = userEvent.setup();
  const onNavigate = vi.fn();
  const props = { view: "home" as const, navigationLocked: false, onNavigate, onOpenSettings: vi.fn() };
  const page = renderWithTheme(<WorkshopTopNav {...props} server={server} />);
  for (const name of ["推图", "自动排程"]) {
    const entry = screen.getByRole("button", { name });
    expect(entry).toBeDisabled();
    expect(entry).toHaveAttribute("title", "仅国服可用，请点右上角设置切换到国服");
    expect(entry).toHaveAttribute("aria-description", entry.title);
    await user.click(entry);
  }
  expect(onNavigate).not.toHaveBeenCalled();
  page.rerender(<WorkshopTopNav {...props} server="CN" />);
  await user.click(screen.getByRole("button", { name: "推图" }));
  expect(onNavigate).toHaveBeenCalledWith("questGuide");
  await user.click(screen.getByRole("button", { name: "自动排程" }));
  expect(onNavigate).toHaveBeenCalledWith("scheduler");
  page.rerender(<WorkshopTopNav {...props} server="CN" navigationLocked />);
  expect(screen.getByRole("button", { name: "推图" })).toBeDisabled();
});
