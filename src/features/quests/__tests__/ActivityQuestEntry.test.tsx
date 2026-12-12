import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke } from "../../../tauri";
import { ActivityQuestEntry } from "../ActivityQuestEntry";

vi.mock("../../../tauri", () => ({ invoke: vi.fn() }));
beforeEach(() => vi.resetAllMocks());

it("shows the actual AP and pod quote and binds that quote only on explicit entry", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockResolvedValueOnce({ questId: 77, title: "冠位钻研战", war: "冠位戴冠战", ap: 40,
    stormPods: 1, confirmationRequired: true, message: "已定位，等待核对费用" }).mockResolvedValueOnce("已到达原关助战列表");
  renderWithTheme(<ActivityQuestEntry questId={77} />);
  expect(invoke).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "在蓝叠定位活动关卡" }));
  expect(await screen.findByText("本关消耗 40 AP · 1 个风暴罐")).toBeVisible();
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.click(screen.getByRole("button", { name: "进入该活动关卡助战" }));
  expect(invoke).toHaveBeenLastCalledWith("enter_cn_activity_quest", { questId: 77, expectedAp: 40, expectedStormPods: 1 });
  expect(await screen.findByText("已到达原关助战列表")).toBeVisible();
  expect(screen.queryByRole("button", { name: "进入该活动关卡助战" })).not.toBeInTheDocument();
});

it("supports zero-cost raids and requires a fresh quote after a failed entry", async () => {
  const user = userEvent.setup();
  vi.mocked(invoke).mockResolvedValueOnce({ questId: 88, title: "柱子", war: "活动", ap: 0,
    stormPods: 0, confirmationRequired: false, message: "已定位" }).mockRejectedValueOnce("关卡费用已变化");
  renderWithTheme(<ActivityQuestEntry questId={88} />);
  await user.click(screen.getByRole("button", { name: "在蓝叠定位活动关卡" }));
  expect(await screen.findByText("本关消耗 0 AP · 0 个风暴罐")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "进入该活动关卡助战" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("关卡费用已变化");
  expect(screen.queryByRole("button", { name: "进入该活动关卡助战" })).not.toBeInTheDocument();
});
