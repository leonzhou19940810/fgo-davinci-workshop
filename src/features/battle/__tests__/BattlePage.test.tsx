import { describe,expect,it,vi } from "vitest";

import { screen,waitFor } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";




import type { Project } from "../../../types/project";





import { mockProjectCommands } from "./helpers/BattlePageFixtures";

import { renderBattlePage } from "./helpers/BattlePageFixtures";

import { PROJECT } from "./helpers/BattlePageFixtures";



describe("BattlePage", () => {

  it("explains AP recovery limits from the heading help icon", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage(PROJECT);

    await user.hover(await screen.findByRole("button", { name: "行动力恢复说明" }));

    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "某种道具达到上限后会继续尝试其他已选道具"
    );
  });


  it("starts automation with ordered apples and repeat count", async () => {
    const user = userEvent.setup();
    const project = {
      ...PROJECT,
      repeatMission: true,
      repeatMode: "count",
      repeatCount: 100,
      apRecoveryItems: ["rainbow", "copper", "gold"],
      apRecoveryLimits: { rainbow: 3, copper: null, gold: 2 },
    } satisfies Project;
    mockProjectCommands();
    renderBattlePage(project);

    await user.click(await screen.findByRole("button", { name: "开始任务" }));
    await user.click(screen.getByRole("button", { name: "确认开始" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_automation", {
        config: expect.objectContaining({
          projectId: "project-1",
          repeatMission: false,
          maxMissionRuns: 100,
          apRecoveryItems: ["gold", "copper", "rainbow"],
          apRecoveryLimits: expect.objectContaining({
            gold: 2,
            copper: null,
            rainbow: 3,
          }),
          supportCraftEssenceIds: [1485],
        }),
      });
    });
  });


  it("shows and persists a per-apple limit with unlimited as the default", async () => {
    const user = userEvent.setup();
    mockProjectCommands();
    renderBattlePage({
      ...PROJECT,
      apRecoveryItems: ["gold"],
    });

    const unlimited = await screen.findByRole("button", {
      name: "黄金果实当前无限使用，点击设置数量",
    });
    expect(unlimited).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByRole("button", { name: "黄金果实无限使用" })).toHaveAttribute("aria-pressed", "true");
    expect(
      screen.queryByRole("spinbutton", { name: "黄金果实使用数量" })
    ).not.toBeInTheDocument();

    await user.click(unlimited);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_project", {
        project: expect.objectContaining({
          apRecoveryLimits: expect.objectContaining({ gold: 1 }),
        }),
      });
    });
    const quantity = await screen.findByRole("spinbutton", {
      name: "黄金果实使用数量",
    });
    expect(
      screen.getByRole("button", { name: "黄金果实当前限量使用，点击改为无限" })
    ).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByRole("button", { name: "黄金果实数量使用" })).toHaveAttribute("aria-pressed", "true");
    expect(quantity).toBeEnabled();
    expect(quantity).toHaveValue(1);

    await user.click(screen.getByRole("button", { name: "增加黄金果实使用数量" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("update_project", {
        project: expect.objectContaining({
          apRecoveryLimits: expect.objectContaining({ gold: 2 }),
        }),
      });
    });
    expect(quantity).toHaveValue(2);
  });
});





it("shows five independent snapshot balances without treating unknown as zero or disabling recovery", async () => {
  vi.mocked(invoke).mockImplementation(async (cmd, args) => cmd === "get_account_resource_counts" ? {
    status: "available", server: "CN", capturedAt: 1796317200000, itemsCapturedAt: 1796230800000, masterCapturedAt: 1796317200000,
    counts: { gold: 123, silver: 0, blue: null, copper: 56, saintQuartz: 67, stormPods: 0, manaPrisms: 80 },
  } : cmd === "update_project" ? (args as { project: Project }).project : null);
  renderBattlePage(PROJECT, undefined, null, "CN");
  await waitFor(() => expect(screen.getByLabelText("黄金果实余量")).toHaveTextContent("余量 123"));
  expect(screen.getByLabelText("白银果实余量")).toHaveTextContent("余量 0");
  expect(screen.getByLabelText("青铜果实余量")).toHaveTextContent("余量 未知");
  expect(screen.getByLabelText("赤铜果实余量")).toHaveTextContent("余量 56");
  expect(screen.getByLabelText("圣晶石余量")).toHaveTextContent("余量 67");
  expect(screen.getByText(/道具快照 .*账号快照 .*非实时余额/)).toBeVisible();
  const recovery = screen.getByRole("checkbox", { name: /青铜果实/ });
  expect(recovery).toBeEnabled();
  await userEvent.click(recovery);
  expect(recovery).toBeChecked();
});
