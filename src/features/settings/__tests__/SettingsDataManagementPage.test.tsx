import { expect, it, vi } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke } from "../../../tauri";
import { SettingsDataManagementPage } from "../SettingsDataManagementPage";

vi.mock("../../../tauri", () => ({ invoke: vi.fn() }));

it("only clears device and temporary work after confirmation and allows retry", async () => {
  const user = userEvent.setup();
  renderWithTheme(<SettingsDataManagementPage />);
  const open = screen.getByRole("button", { name: "重置设备连接与临时任务状态" });
  await user.click(open);
  expect(screen.getByText(/队伍、迦勒底快照和其他设置会保留/)).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "取消" }));
  expect(invoke).not.toHaveBeenCalledWith("reset_device_and_temporary_tasks");
  await user.click(open);
  vi.mocked(invoke).mockRejectedValueOnce("任务运行中").mockResolvedValueOnce(null);
  await user.click(screen.getByRole("button", { name: "确认重置" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("任务运行中");
  await user.click(screen.getByRole("button", { name: "确认重置" }));
  expect(await screen.findByRole("status")).toHaveTextContent("已重置连接");
  expect(invoke).toHaveBeenCalledWith("reset_device_and_temporary_tasks");
});
