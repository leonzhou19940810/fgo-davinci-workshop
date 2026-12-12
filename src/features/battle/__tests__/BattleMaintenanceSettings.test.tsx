import { beforeEach, expect, it, vi } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke } from "../../../tauri";
import { BattleMaintenanceSettings } from "../BattleMaintenanceSettings";
import type { BattleMaintenanceSettings as Settings } from "../../../types/battleMaintenance";
import type { Project } from "../../../types/project";

vi.mock("../../../tauri", () => ({ invoke: vi.fn() }));
const project: Project = { id: "team", name: "戴冠战", slots: [{ id: "s5", type: "servant", servantId: 1 }] };
let settings: Settings;
beforeEach(() => {
  vi.resetAllMocks();
  settings = {
    restock: { enabled: false, maxPurchases: 9, maxManaPrisms: 90 },
    rotation: { enabled: false, slots: [{ slotId: "s5", candidates: [2, 3] }] },
    rotationOptions: {
      slots: [{ slotId: "s5", slotIndex: 4, servantId: 1, name: "从者甲", lockedReason: null },
        { slotId: "support", slotIndex: 3, servantId: 4, name: "助战", lockedReason: "助战不参与轮换" }],
      candidates: [2, 3].map(id => ({ servantId: id, name: `候补${id}`, className: "Caster", bondLevel: 9, bondCap: null, owned: true })),
      snapshotCapturedAt: 1, warning: null,
    },
  };
  vi.mocked(invoke).mockImplementation(async cmd => { if (cmd === "get_battle_maintenance_settings") return structuredClone(settings); throw new Error(`unexpected ${cmd}`); });
});
function render(disabled = false, fail = false) {
  const update = vi.fn(async (next: Project) => {
    if (fail) throw new Error("保存失败");
    settings.rotation = structuredClone(next.bondRotation!);
  });
  renderWithTheme(<BattleMaintenanceSettings project={project} disabled={disabled} onUpdate={update} />);
  return update;
}

it("keeps old teams opted out and opening settings never purchases or navigates", async () => {
  const update = render();
  expect(await screen.findByRole("switch", { name: "满羁绊时换用候补" })).not.toBeChecked();
  expect(screen.queryByRole("switch", { name: "风暴罐不足时自动补购" })).toBeNull();
  expect(screen.queryByLabelText("魔力棱镜预算")).toBeNull();
  expect(update).not.toHaveBeenCalled();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("get_battle_maintenance_settings", { projectId: "team" });
});

it("candidate changes never replay the old restock snapshot over current project settings", async () => {
  const user = userEvent.setup();
  const current = { ...project, stormPodRestock: { enabled: true, maxPurchases: 17, maxManaPrisms: 170 } };
  const update = vi.fn(async () => {});
  renderWithTheme(<BattleMaintenanceSettings project={current} disabled={false} onUpdate={update} />);
  await user.click(await screen.findByRole("switch", { name: "满羁绊时换用候补" }));
  expect(update).toHaveBeenCalledWith(expect.objectContaining({ stormPodRestock: current.stormPodRestock, bondRotation: expect.objectContaining({ enabled: true }) }));
});

it("keeps candidate order when toggled off and never offers support replacement", async () => {
  const user = userEvent.setup(); render();
  await user.click(await screen.findByRole("switch", { name: "满羁绊时换用候补" }));
  await user.click(await screen.findByRole("button", { name: "上移3" }));
  await waitFor(() => expect(settings.rotation.slots[0].candidates).toEqual([3, 2]));
  expect(screen.queryByLabelText("为4号位添加候补")).toBeNull();
  await user.click(screen.getByRole("switch", { name: "满羁绊时换用候补" }));
  await waitFor(() => expect(settings.rotation.enabled).toBe(false));
  expect(settings.rotation.slots[0].candidates).toEqual([3, 2]);
});

it("shows a save failure without showing the option as enabled", async () => {
  const user = userEvent.setup(); render(false, true);
  const toggle = await screen.findByRole("switch", { name: "满羁绊时换用候补" });
  await user.click(toggle);
  expect(await screen.findByRole("alert")).toHaveTextContent("保存失败");
  expect(toggle).not.toBeChecked();
});

it("prevents settings changes during an active run", async () => {
  const update = render(true);
  expect(await screen.findByRole("switch", { name: "满羁绊时换用候补" })).toBeDisabled();
  expect(update).not.toHaveBeenCalled();
});
