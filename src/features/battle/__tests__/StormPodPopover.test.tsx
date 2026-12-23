import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "../../../tauri";
import { renderWithTheme } from "../../../test/renderWithTheme";
import type { Project } from "../../../types/project";
import { StormPodPopover } from "../StormPodPopover";
vi.mock("../../../tauri", () => ({ invoke: vi.fn(), listen: vi.fn(async () => () => {}) }));
const restock = { enabled: false, maxPurchases: 9, maxManaPrisms: 90 };
const project: Project = { id: "a", name: "甲", slots: [], useStormPod: false, stormPodRestock: restock, bondRotation: { enabled: true, slots: [] } };
beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async cmd => {
    if (cmd === "get_battle_maintenance_settings") return { restock };
    if (cmd === "get_account_resource_counts") return { status: "available", server: "CN", capturedAt: 1796317200000, itemsCapturedAt: 1796317200000, masterCapturedAt: 1796317200000, counts: { stormPods: 0, manaPrisms: null } };
    throw new Error(`unexpected ${cmd}`);
  });
});
function mount(save = vi.fn(async (_next: Project) => { void _next; }), disabled = false) {
  const busy = vi.fn();
  function Harness() {
    const [current, setCurrent] = useState(project);
    return <><StormPodPopover project={current} disabled={disabled} onUpdate={async (_id, _keys, edit) => { const next = { ...current, ...edit(current) }; await save(next); setCurrent(next); }} onSavingChange={busy} />
      <button onClick={() => setCurrent({ ...project, id: "b", name: "乙" })}>切队</button></>;
  }
  renderWithTheme(<Harness />); return { save, busy };
}
describe("StormPodPopover", () => {
  it("opens from the logo without changing use, displays known zero versus unknown, and reads only", async () => {
    const { save } = mount();
    await userEvent.click(screen.getByRole("button", { name: "风暴罐设置" }));
    expect(await screen.findByRole("switch", { name: "出击时使用风暴罐" })).not.toBeChecked();
    expect(screen.getByText("持有 0")).toBeVisible();
    expect(screen.getByText("魔力棱镜 未知")).toBeVisible();
    expect(screen.getByText(/非实时余额/)).toBeVisible();
    expect(save).not.toHaveBeenCalled();
    expect(vi.mocked(invoke).mock.calls.every(([cmd]) => ["get_battle_maintenance_settings", "get_account_resource_counts"].includes(cmd))).toBe(true);
  });
  it("closing commits use, purchase toggle and both current budget drafts in one update", async () => {
    const user = userEvent.setup(); const { save } = mount();
    await user.click(screen.getByRole("button", { name: "风暴罐设置" }));
    await user.click(await screen.findByRole("switch", { name: "出击时使用风暴罐" }));
    await user.click(screen.getByRole("switch", { name: "不足时自动购买" }));
    const count = screen.getByRole("spinbutton", { name: "本次最多购买（罐）" });
    const mana = screen.getByRole("spinbutton", { name: "魔力棱镜预算" });
    await user.clear(count); await user.type(count, "17");
    await user.clear(mana); await user.type(mana, "170");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "风暴罐设置" })).not.toBeInTheDocument());
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...project, useStormPod: true, stormPodRestock: { enabled: true, maxPurchases: 17, maxManaPrisms: 170 } });
  });
  it("keeps failed drafts visible and can retry without reporting a saved switch", async () => {
    const save = vi.fn().mockRejectedValueOnce(new Error("模拟保存失败")).mockResolvedValue(undefined);
    mount(save); const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "风暴罐设置" }));
    await user.click(await screen.findByRole("switch", { name: "不足时自动购买" }));
    await user.keyboard("{Escape}");
    expect(await screen.findByRole("alert")).toHaveTextContent("未保存");
    expect(screen.getByRole("dialog", { name: "风暴罐设置" })).toBeVisible();
    expect(screen.getByRole("button", { name: "风暴罐设置", hidden: true })).toHaveTextContent("关");
    await user.click(screen.getByRole("button", { name: "重试保存" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(save).toHaveBeenCalledTimes(2);
  });
  it("blocks changes while running and avoids duplicate saves while closing", async () => {
    let finish!: () => void;
    const save = vi.fn(() => new Promise<void>(resolve => { finish = resolve; }));
    const { busy } = mount(save); const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "风暴罐设置" }));
    await user.click(await screen.findByRole("switch", { name: "出击时使用风暴罐" }));
    await user.keyboard("{Escape}{Escape}");
    expect(save).toHaveBeenCalledTimes(1); expect(busy).toHaveBeenLastCalledWith(true);
    expect(screen.getByRole("switch", { name: "出击时使用风暴罐" })).toBeDisabled();
    await act(async () => finish());
    await waitFor(() => expect(busy).toHaveBeenLastCalledWith(false));
  });
  it("can disable automatic purchase after clearing a now-hidden budget without losing the use switch", async () => {
    const { save } = mount(); const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "风暴罐设置" }));
    await user.click(await screen.findByRole("switch", { name: "出击时使用风暴罐" }));
    await user.click(screen.getByRole("switch", { name: "不足时自动购买" }));
    await user.clear(screen.getByRole("spinbutton", { name: "本次最多购买（罐）" }));
    await user.clear(screen.getByRole("spinbutton", { name: "魔力棱镜预算" }));
    await user.click(screen.getByRole("switch", { name: "不足时自动购买" }));
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(save).toHaveBeenCalledExactlyOnceWith({ ...project, useStormPod: true, stormPodRestock: restock });
  });
  it("does not carry the previous team's open settings or saved switch into another team", async () => {
    const { save } = mount(); const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "风暴罐设置" }));
    await user.click(await screen.findByRole("switch", { name: "出击时使用风暴罐" }));
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await user.click(screen.getByRole("button", { name: "切队" }));
    await user.click(screen.getByRole("button", { name: "风暴罐设置" }));
    expect(await screen.findByRole("switch", { name: "出击时使用风暴罐" })).not.toBeChecked();
    await user.click(screen.getByRole("switch", { name: "不足时自动购买" }));
    await user.keyboard("{Escape}");
    await waitFor(() => expect(save).toHaveBeenCalledTimes(2));
    expect(save.mock.calls[0][0].id).toBe("a");
    expect(save.mock.calls[1][0]).toEqual(expect.objectContaining({ id: "b", useStormPod: false }));
  });
  it("does not open editable controls during an active battle", () => {
    mount(undefined, true);
    expect(screen.getByRole("button", { name: "风暴罐设置" })).toBeDisabled();
  });
});
