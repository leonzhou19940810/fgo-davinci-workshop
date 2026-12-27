import { ProjectSaveQueue } from "../../projects/projectSaveQueue";
import { beforeEach, expect, it, vi } from "vitest";
import { Theme } from "@radix-ui/themes";
import { buildProjectRunConfig } from "../projectRunConfig";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { emit, invoke } from "../../../tauri";
import type { EnhancementChoices } from "../../../types/emberWorkflow";
import { BattleMaintenanceSettings } from "../BattleMaintenanceSettings";
import type { BattleMaintenanceSettings as Settings } from "../../../types/battleMaintenance";
import type { Project } from "../../../types/project";

vi.mock("../../../tauri", () => ({ invoke: vi.fn(), emit: vi.fn() }));
const project: Project = { id: "team", name: "戴冠战", slots: [{ id: "s5", type: "servant", servantId: 1 }] };
let settings: Settings;
beforeEach(() => {
  vi.resetAllMocks();
  settings = {
    inventoryEnhance: { enabled: false, targets: [], preserveFiveStar: false, maxBatches: 5,
      maxTriggers: 10, minQpReserve: 5_000_000 },
    recommendationBaseBond: 855,
    autoDreamfire: { enabled: false, whitelistServantIds: [], maxPerServant: 1, maxPerTask: 1,
      minLanternsReserve: 5, minQpReserve: 50_000_000 },
    restock: { enabled: false, maxPurchases: 9, maxManaPrisms: 90 },
    rotation: { enabled: false, slots: [{ slotId: "s5", candidates: [2, 3] }] },
    rotationOptions: {
      slots: [{ slotId: "s5", slotIndex: 4, servantId: 1, name: "从者甲", lockedReason: null },
        { slotId: "support", slotIndex: 3, servantId: 4, name: "助战", lockedReason: "助战不参与轮换" }],
      candidates: [2, 3].map(id => ({ servantId: id, name: `候补${id}`, className: "Caster", bondLevel: 9, bondCap: null, owned: true })),
      snapshotCapturedAt: 1, warning: null,
    },
  };
  vi.mocked(invoke).mockImplementation(async cmd => { if (cmd === "get_battle_maintenance_settings") return structuredClone(settings); if (cmd === "get_recognition_settings") return { stopOnBondMaxLevel: false }; throw new Error(`unexpected ${cmd}`); });
});
function writers(current: Project, update: (next: Project) => Promise<void>, applied = vi.fn()) {
  const queue = new ProjectSaveQueue(async next => { await update(next); return next; });
  queue.add(current);
  return { onUpdate: queue.patch, onCommand: (id: string, key: string | readonly string[], run: (latest: Project) => Promise<Project>) =>
    queue.command(id, key, run).then(saved => { applied(saved); return saved; }) };
}

function render(disabled = false, fail = false, onProjectSaved = vi.fn(), appearance: "light" | "dark" = "light") {
  const update = vi.fn(async (next: Project) => {
    if (fail) throw new Error("保存失败");
    if (next.bondRotation) settings.rotation = structuredClone(next.bondRotation);
    if (next.autoDreamfire) settings.autoDreamfire = structuredClone(next.autoDreamfire);
    if (next.inventoryEnhance) settings.inventoryEnhance = structuredClone(next.inventoryEnhance);
  });
  renderWithTheme(<BattleMaintenanceSettings project={project} disabled={disabled} {...writers(project, update, onProjectSaved)} />,
    appearance === "dark" ? { wrapper: ({ children }) => <Theme appearance="dark">{children}</Theme> } : undefined);
  return update;
}

it("keeps old teams opted out and opening settings never purchases or navigates", async () => {
  const update = render();
  expect(await screen.findByRole("switch", { name: "满羁绊时换用候补" })).not.toBeChecked();
  expect(screen.queryByRole("switch", { name: "风暴罐不足时自动补购" })).toBeNull();
  expect(screen.queryByLabelText("魔力棱镜预算")).toBeNull();
  expect(update).not.toHaveBeenCalled();
  expect(vi.mocked(invoke).mock.calls.map(([cmd]) => cmd).sort())
    .toEqual(["get_battle_maintenance_settings", "get_recognition_settings"]);
});

it("offers the full-bond stop beside automatic lanterns and warns about unticked servants", async () => {
  const user = userEvent.setup();
  settings.autoDreamfire!.enabled = true;
  let stop = false;
  const load = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === "set_stop_on_bond_max_level") stop = (args as { value: boolean }).value;
    else if (cmd !== "get_recognition_settings") return load(cmd, args);
    return { stopOnBondMaxLevel: stop };
  });
  const update = render();
  const toggle = await screen.findByRole("switch", { name: "有人满绊时停止" });
  await waitFor(() => expect(toggle).toBeEnabled());
  expect(toggle).not.toBeChecked();
  const warning = /没勾选自动喂梦火的从者满绊后会继续刷/;
  expect(screen.getByText(warning)).toBeVisible();

  await user.click(toggle);
  await waitFor(() => expect(toggle).toBeChecked());
  expect(invoke).toHaveBeenCalledWith("set_stop_on_bond_max_level", { value: true });
  expect(screen.queryByText(warning)).toBeNull();
  expect(update).not.toHaveBeenCalled();
});

it("shows the cost of each substitute and marks those that would exceed the seat", async () => {
  settings.rotation.enabled = true;
  settings.rotationOptions.slots[0].cost = 4;
  settings.rotationOptions.candidates.forEach((c, i) => { c.cost = [4, 12][i]; });
  render();
  expect(await screen.findByText(/从者甲 · Cost 4/)).toBeVisible();
  expect(screen.getByText("· Cost 4")).toBeVisible();
  expect(screen.getByText("· Cost 12，比原从者高，放不下时会先卸下本位礼装")).toBeVisible();
});

it("states the limits in force before anyone edits them, right below the servants", async () => {
  settings.autoDreamfire = { ...settings.autoDreamfire!, enabled: true, whitelistServantIds: [1] };
  render();
  expect(await screen.findByText("现在的规则：每位从者最多喂 1 次，整个任务最多 1 次，喂完至少留 5 个梦火和 50,000,000 QP。")).toBeVisible();
  const limit = screen.getByLabelText("本任务上限（1～10）");
  expect(limit.compareDocumentPosition(screen.getByText("15 绊候补接替列表")) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

it("does not warn when every owned servant is ticked, and shows a failed save", async () => {
  const user = userEvent.setup();
  settings.autoDreamfire = { ...settings.autoDreamfire!, enabled: true, whitelistServantIds: [1] };
  render();
  const toggle = await screen.findByRole("switch", { name: "有人满绊时停止" });
  await waitFor(() => expect(toggle).toBeEnabled());
  expect(screen.queryByText(/没勾选自动喂梦火的从者/)).toBeNull();
  await user.click(toggle);
  expect(await screen.findByRole("alert")).toHaveTextContent("set_stop_on_bond_max_level");
  expect(toggle).not.toBeChecked();
});

it("candidate changes never replay the old restock snapshot over current project settings", async () => {
  const user = userEvent.setup();
  const current = { ...project, stormPodRestock: { enabled: true, maxPurchases: 17, maxManaPrisms: 170 } };
  const update = vi.fn(async () => {});
  renderWithTheme(<BattleMaintenanceSettings project={current} disabled={false} {...writers(current, update)} />);
  await user.click(await screen.findByRole("switch", { name: "满羁绊时换用候补" }));
  expect(update).toHaveBeenCalledWith(expect.objectContaining({ stormPodRestock: current.stormPodRestock, bondRotation: expect.objectContaining({ enabled: true }) }));
});

it("keeps candidate order when toggled off and never offers support replacement", async () => {
  const user = userEvent.setup(); render();
  await user.click(await screen.findByRole("switch", { name: "满羁绊时换用候补" }));
  vi.mocked(invoke).mockImplementation(async cmd => {
    if (cmd === "get_battle_maintenance_settings") return structuredClone(settings);
    if (cmd === "apply_suggested_bond_rotation_candidates") {
      settings.rotation.slots[0].candidates = [3, 2];
      return { ...project, bondRotation: structuredClone(settings.rotation) };
    }
    throw new Error(String(cmd));
  });
  await user.click(await screen.findByRole("button", { name: "上移3" }));
  expect(invoke).toHaveBeenCalledWith("apply_suggested_bond_rotation_candidates", {
    projectId: "team", slotId: "s5", edit: { moveUp: 3 },
  });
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
  settings.rotation.enabled = true;
  settings.rotationOptions.slots[0].lockedReason = "战斗指令使用此位置，已锁定";
  const update = render(true);
  expect(await screen.findByRole("switch", { name: "满羁绊时换用候补" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "移除候补2" })).toBeDisabled();
  expect(update).not.toHaveBeenCalled();
});

it.each(["light", "dark"] as const)("lets a locked slot clear legacy candidates without adding or moving them (%s)", async appearance => {
  const user = userEvent.setup();
  settings.rotation.enabled = true;
  settings.rotationOptions.slots[0].lockedReason = "战斗指令使用此位置，已锁定";
  const saved = vi.fn();
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === "get_battle_maintenance_settings") return structuredClone(settings);
    if (cmd !== "apply_suggested_bond_rotation_candidates") throw new Error(String(cmd));
    const slot = settings.rotation.slots[0];
    expect(args).toEqual({ projectId: "team", slotId: "s5", edit: { remove: slot.candidates[0] } });
    slot.candidates.shift();
    if (!slot.candidates.length) settings.rotation.slots = [];
    return { ...project, bondRotation: structuredClone(settings.rotation) };
  });
  renderWithTheme(<Theme appearance={appearance}>
    <BattleMaintenanceSettings project={project} disabled={false} {...writers(project, vi.fn(), saved)} />
  </Theme>);
  expect(await screen.findByRole("button", { name: "上移3" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "下移2" })).toBeDisabled();
  expect(screen.queryByLabelText("为5号位添加候补")).toBeNull();
  expect(screen.queryByRole("button", { name: "一键按收益推荐候补" })).toBeNull();
  for (const name of ["移除候补2", "移除候补3"]) {
    const button = screen.getByRole("button", { name });
    expect(button).toBeEnabled();
    await user.click(button);
    await waitFor(() => expect(screen.queryByRole("button", { name })).toBeNull());
  }
  expect(saved).toHaveBeenLastCalledWith({ ...project, bondRotation: { enabled: true, slots: [] } });
});

it.each(["light", "dark"] as const)("only authorizes individually selected owned servants, Mash included and support never (%s)", async appearance => {
  const user = userEvent.setup();
  const current: Project = { ...project, slots: [...project.slots,
    { id: "support", type: "support", servantId: 4 }, { id: "s6", type: "servant", servantId: 7 }] };
  settings.rotationOptions.slots.push({ slotId: "s6", slotIndex: 5, servantId: 7, name: "从者乙", lockedReason: "指令锁定" });
  const update = vi.fn(async (next: Project) => { settings.autoDreamfire = structuredClone(next.autoDreamfire!); });
  renderWithTheme(<BattleMaintenanceSettings project={current} disabled={false} {...writers(current, update)} />, {
    wrapper: ({ children }) => <Theme appearance={appearance}>{children}</Theme>,
  });
  const toggle = await screen.findByRole("switch", { name: /自动喂梦火/ });
  expect(toggle).not.toBeChecked();
  await user.click(toggle);
  expect(await screen.findByText(/达到下方的单从者上限或本任务上限后再换人/)).toBeVisible();
  expect(screen.queryByText(/全选/)).toBeNull();
  expect(screen.getAllByRole("checkbox")).toHaveLength(2);
  const mash = screen.getByRole("checkbox", { name: /#1）/ });
  expect(mash).not.toBeChecked();
  const own = screen.getByRole("checkbox", { name: /从者乙/ });
  expect(own).not.toBeChecked();
  expect(screen.getByLabelText("QP 最低保留（点）")).toHaveValue(50000000);
  await user.click(own);
  await waitFor(() => expect(settings.autoDreamfire.whitelistServantIds).toEqual([7]));
  expect(buildProjectRunConfig(update.mock.calls[update.mock.calls.length - 1][0]).autoDreamfire).toEqual(settings.autoDreamfire);
  expect(buildProjectRunConfig(project).autoDreamfire).toBeNull();
  const quota = screen.getByLabelText("本任务上限（1～10）");
  await user.clear(quota);
  await user.type(quota, "3");
  await user.tab();
  await waitFor(() => expect(settings.autoDreamfire.maxPerTask).toBe(3));
  expect(settings.autoDreamfire.whitelistServantIds).toEqual([7]);
  await user.click(own);
  await waitFor(() => expect(settings.autoDreamfire.whitelistServantIds).toEqual([]));
  await user.click(mash);
  await waitFor(() => expect(settings.autoDreamfire.whitelistServantIds).toEqual([1]));
});

it("selects nine and renders the backend's merged list capped at five", async () => {
  const user = userEvent.setup();
  settings.rotation.enabled = true;
  for (const candidate of settings.rotationOptions.candidates) candidate.bondLevel = 8;
  vi.mocked(invoke).mockImplementation(async cmd => {
    if (cmd === "get_battle_maintenance_settings") return structuredClone(settings);
    if (cmd === "apply_suggested_bond_rotation_candidates") {
      settings.rotation.slots[0].candidates = [2, 3, 12, 14, 15];
      return { ...project, bondRotation: structuredClone(settings.rotation) };
    }
    throw new Error(String(cmd));
  });
  const saved = vi.fn();
  const update = render(false, false, saved);
  await user.click(await screen.findByRole("combobox", { name: "换人时机" }));
  await user.click(await screen.findByRole("option", { name: /达到 9 绊/ }));
  await waitFor(() => expect(settings.rotation.targetBondLevel).toBe(9));
  await user.click(screen.getByRole("button", { name: "一键按收益推荐候补" }));
  expect(invoke).toHaveBeenCalledWith("apply_suggested_bond_rotation_candidates", {
    projectId: "team", slotId: "s5", strategy: "efficiency", limit: 5,
  });
  await waitFor(() => expect(saved).toHaveBeenCalledWith({ ...project, bondRotation: settings.rotation }));
  expect(update).toHaveBeenCalledTimes(1);
  expect(await screen.findByRole("button", { name: "移除候补15" })).toBeVisible();
  await waitFor(() => expect(settings.rotation.slots[0].candidates).toEqual([2, 3, 12, 14, 15]));
  await user.click(screen.getByRole("combobox", { name: "换人时机" }));
  await user.click(await screen.findByRole("option", { name: /自定义/ }));
  await user.click(screen.getByRole("combobox", { name: "自定义羁绊等级" }));
  await user.click(await screen.findByRole("option", { name: "14 绊" }));
  await waitFor(() => expect(settings.rotation.targetBondLevel).toBe(14));
});

it("offers sync and manual import when a snapshot is missing without overwriting candidates", async () => {
  settings.rotation.enabled = true;
  settings.rotationOptions.snapshotCapturedAt = null;
  vi.mocked(invoke).mockImplementation(async cmd => {
    if (cmd === "get_recognition_settings") return { stopOnBondMaxLevel: false };
    if (cmd === "get_battle_maintenance_settings") return structuredClone(settings);
    throw new Error("没有符合条件的候补，请先同步迦勒底或手动导入抓包");
  });
  const update = render();
  await userEvent.setup().click(await screen.findByRole("button", { name: "一键按收益推荐候补" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(/先同步迦勒底或手动导入抓包/);
  expect(update).not.toHaveBeenCalled();
});

it("passes only the selected ID and never writes back an ineligible selection", async () => {
  const user = userEvent.setup();
  settings.rotation.enabled = true;
  settings.rotation.targetBondLevel = 9;
  settings.rotationOptions.candidates.push({ ...settings.rotationOptions.candidates[0], servantId: 9, name: "九绊候补" });
  vi.mocked(invoke).mockImplementation(async cmd => {
    if (cmd === "get_recognition_settings") return { stopOnBondMaxLevel: false };
    if (cmd === "get_battle_maintenance_settings") return structuredClone(settings);
    throw new Error("已达换人目标");
  });
  const update = render();
  await user.click(await screen.findByRole("combobox", { name: "为5号位添加候补" }));
  await user.click(await screen.findByRole("option", { name: /九绊候补/ }));
  expect(invoke).toHaveBeenLastCalledWith("apply_suggested_bond_rotation_candidates", {
    projectId: "team", slotId: "s5", candidateIds: [9],
  });
  expect(await screen.findByRole("alert")).toHaveTextContent("已达换人目标");
  expect(update).not.toHaveBeenCalled();
  expect(settings.rotation.slots[0].candidates).toEqual([2, 3]);
});

it("persists independent autofill pins without discarding the manual queue", async () => {
  settings.rotation.enabled = true;
  const user = userEvent.setup();
  render();
  const toggle = await screen.findByRole("switch", {name:"非固定位按自动补全换人"});
  expect(toggle).not.toBeChecked();
  await user.click(toggle);
  await user.click(await screen.findByRole("checkbox", {name:"固定从者"}));
  await user.click(screen.getByRole("checkbox", {name:"固定礼装"}));
  expect(settings.rotation).toMatchObject({autoFill: true, fixedSlotIds:["s5"], fixedCeSlotIds:["s5"], slots:[{slotId:"s5", candidates:[2,3]}]});
  expect(screen.getByText(/只自动换从者/)).toBeVisible();
});

it("keeps 15-bond replacements separate from dreamfire authority", async () => {
  settings.autoDreamfire.enabled = true;
  const user = userEvent.setup();
  render();
  await user.click(await screen.findByRole("combobox", {name:"添加 15 绊候补"}));
  await user.click(screen.getByRole("option", {name:/候补2/}));
  expect(settings.autoDreamfire.replacements).toEqual([2]);
  expect(settings.autoDreamfire.whitelistServantIds).toEqual([]);
  await user.click(screen.getByRole("button", {name:"移除接替候补2"}));
  expect(settings.autoDreamfire.replacements).toEqual([]);
});

function sampleTarget(servant: string) {
  return { serial: "local", servant, current: 23, cap: 90, remaining: 999,
    hp: 1800, attack: 1400, portrait: Array<number>(360).fill(3), thumbnail: [1,2,3] };
}

it("keeps inventory off by default and gates the local target queue on explicit desktop opt-in", async () => {
  const user = userEvent.setup();
  const update = render();
  const toggle = await screen.findByRole("switch", { name: "从者背包满时自动强化" });
  expect(toggle).not.toBeChecked();
  expect(screen.queryByRole("button",{ name: "记录当前强化页的从者" })).toBeNull();
  await user.click(toggle);
  await waitFor(() => expect(toggle).toBeChecked());
  expect(screen.getByRole("switch", { name: /保留 5★/ })).not.toBeChecked();
  expect(screen.getByLabelText("每次最多批数")).toHaveValue(5);
  expect(screen.getByLabelText("每个任务最多触发次数")).toHaveValue(10);
  expect(screen.getByLabelText("强化后至少保留 QP")).toHaveValue(5_000_000);
  expect(screen.getByText(/先使用 4★ 猛火/)).toBeVisible();
  expect(screen.getByText(/自动排程遇到满仓会暂停/)).toBeVisible();
  const enabled = { ...update.mock.calls[0][0], inventoryEnhance: { ...settings.inventoryEnhance!, targets: [sampleTarget("甲")] } };
  expect(buildProjectRunConfig(enabled)).not.toHaveProperty("inventoryEnhance");
  const start = buildProjectRunConfig(enabled,{ inventoryEnhance: true });
  expect(start.inventoryEnhance).toBe(true);
  expect(JSON.stringify(start)).not.toContain("portrait");
  expect(buildProjectRunConfig(project,{ inventoryEnhance: true }).inventoryEnhance).toBeUndefined();
});

it("captures only the chosen targets, safeguards their device and prevents reordering data loss", async () => {
  const user = userEvent.setup();
  settings.inventoryEnhance!.enabled = true;
  const targets = [sampleTarget("甲"),sampleTarget("乙"),sampleTarget("乙"),{...sampleTarget("丙"),serial:"other"}];
  vi.mocked(invoke).mockImplementation(async cmd => {
    if (cmd === "get_recognition_settings") return { stopOnBondMaxLevel: false };
    if (cmd === "capture_cn_ember_target") return targets.shift();
    if (cmd === "get_battle_maintenance_settings") return structuredClone(settings);
    throw new Error(String(cmd));
  });
  const update = render();
  const capture = await screen.findByRole("button",{ name: "记录当前强化页的从者" });
  await user.click(capture);
  expect(await screen.findByText(/1\. 甲/)).toBeVisible();
  await user.click(capture);
  await user.click(await screen.findByRole("button",{name:"上移强化目标2"}));
  expect(await screen.findByText(/1\. 乙/)).toBeVisible();
  await user.click(capture);
  // Beside the button, not at the top of the page, and without a technical prefix.
  const refused = await screen.findByRole("alert");
  expect(refused).toHaveTextContent(/^这名从者已记录/);
  expect(capture.compareDocumentPosition(refused)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  await user.click(capture);
  expect(await screen.findByRole("alert")).toHaveTextContent("不同设备");
  expect(update).toHaveBeenCalledTimes(3);
  await user.click(screen.getByRole("switch",{ name:/保留 5★/ }));
  await waitFor(() => expect(settings.inventoryEnhance?.preserveFiveStar).toBe(true));
  await user.click(await screen.findByRole("button",{name:"移除强化目标1"}));
  expect(await screen.findByText(/1\. 甲/)).toBeVisible();
  await user.click(screen.getByRole("switch",{ name:"从者背包满时自动强化" }));
  await waitFor(() => expect(settings.inventoryEnhance?.enabled).toBe(false));
  expect(settings.inventoryEnhance?.targets.map(t => t.servant)).toEqual(["甲"]);
  expect(settings.inventoryEnhance?.preserveFiveStar).toBe(true);
});

it("enforces the five-target cap, rejects invalid limits and saves valid QP floors", async () => {
  const user = userEvent.setup();
  settings.inventoryEnhance!.enabled = true;
  settings.inventoryEnhance!.targets = ["甲","乙","丙","丁","戊"].map(sampleTarget);
  const update = render();
  expect(await screen.findByRole("button",{name:"记录当前强化页的从者"})).toBeDisabled();
  expect(screen.getByRole("button", { name: "从我的从者里选" })).toBeDisabled();
  const batch = screen.getByLabelText("每次最多批数");
  await user.clear(batch);
  await user.type(batch,"0");
  await user.tab();
  expect(screen.getByRole("alert")).toHaveTextContent("正整数");
  expect(batch).toHaveValue(5);
  expect(update).not.toHaveBeenCalled();
  const qp = screen.getByLabelText("强化后至少保留 QP");
  await user.clear(qp);
  await user.type(qp,"3000000");
  await user.tab();
  await waitFor(() => expect(settings.inventoryEnhance?.minQpReserve).toBe(3_000_000));
  expect(settings.inventoryEnhance?.targets).toHaveLength(5);
});

it("locks the full inventory editor while running and never captures automatically", async () => {
  settings.inventoryEnhance!.enabled = true;
  settings.inventoryEnhance!.targets = [sampleTarget("甲")];
  const update = render(true);
  expect(await screen.findByRole("button",{name:"记录当前强化页的从者"})).toBeDisabled();
  expect(screen.getByRole("button", { name: "从我的从者里选" })).toBeDisabled();
  expect(screen.getByRole("switch",{ name:/保留 5★/ })).toBeDisabled();
  expect(screen.getByLabelText("每次最多批数")).toBeDisabled();
  expect(screen.getByRole("button",{name:"移除强化目标1"})).toBeDisabled();
  expect(screen.getByRole("switch", { name: "有人满绊时停止" })).toBeDisabled();
  expect(vi.mocked(invoke).mock.calls.every(([cmd]) => cmd.startsWith("get_"))).toBe(true);
  expect(update).not.toHaveBeenCalled();
});

const roster: EnhancementChoices = {
  snapshotCapturedAt: 1740230100000, reason: null,
  choices: [
    { instanceId: "1", servantId: 2, name: "阿尔托莉雅", className: "Saber", level: 23, atk: 1234, hp: 1235, locked: false },
    { instanceId: "900719925474099312345", servantId: 2, name: "阿尔托莉雅", className: "Saber", level: 23, atk: 1400, hp: 1800, locked: true },
    { instanceId: "3", servantId: 1, name: "玛修", className: "Shielder", level: 11, atk: null, hp: null, locked: null },
  ],
};

async function openPicker(pick: () => Promise<unknown>, list = roster, appearance: "light" | "dark" = "light") {
  const user = userEvent.setup();
  settings.inventoryEnhance!.enabled = true;
  const load = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === "list_cn_enhancement_choices") return list;
    if (cmd === "pick_cn_ember_target") return pick();
    return load(cmd, args);
  });
  const update = render(false, false, undefined, appearance);
  await user.click(await screen.findByRole("button", { name: "从我的从者里选" }));
  expect(await screen.findByRole("dialog", { name: "从我的从者里选" })).toBeVisible();
  return { user, update };
}

it.each(["light", "dark"] as const)("searches individual copies and queues the verified instance (%s)", async appearance => {
  let finish!: (value: unknown) => void;
  const { user, update } = await openPicker(() => new Promise(resolve => { finish = resolve; }), roster, appearance);
  expect(screen.getByText(/上次同步/)).toHaveTextContent(new Date(roster.snapshotCapturedAt!).toLocaleString("zh-CN"));
  expect(screen.getByRole("button", { name: /玛修.*Shielder.*Lv.11/ })).toBeVisible();
  const search = screen.getByRole("textbox", { name: "搜索从者名字" });
  await user.type(search, "阿尔");
  expect(screen.queryByRole("button", { name: /玛修/ })).toBeNull();
  expect(screen.getAllByRole("button", { name: /阿尔托莉雅.*Saber.*Lv.23/ })).toHaveLength(2);
  expect(screen.getByRole("button", { name: /未锁定.*攻击 1234.*生命 1235/ })).toBeVisible();
  await user.click(screen.getByRole("button", { name: /已锁定.*攻击 1400.*生命 1800/ }));
  expect(invoke).toHaveBeenCalledWith("pick_cn_ember_target", { instanceId: "900719925474099312345" });
  expect(screen.getByText("正在游戏里核对…")).toBeVisible();
  expect(update).not.toHaveBeenCalled();
  const target = sampleTarget("阿尔托莉雅");
  finish(target);
  expect(await screen.findByText("1. 阿尔托莉雅 · Lv.23/90")).toBeVisible();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(settings.inventoryEnhance?.targets).toEqual([target]);
  expect(update).toHaveBeenCalledOnce();
});

it("keeps verification errors in the picker and shares duplicate and device checks", async () => {
  const target = sampleTarget("阿尔托莉雅");
  settings.inventoryEnhance!.targets = [target];
  const pick = vi.fn().mockRejectedValueOnce("同名卡无法区分，请改用「记录当前强化页的从者」。")
    .mockResolvedValueOnce(target).mockResolvedValueOnce({ ...target, serial: "other" });
  const { user, update } = await openPicker(pick);
  const row = screen.getByRole("button", { name: /攻击 1400/ });
  for (const reason of ["同名卡无法区分", "已记录", "不同设备"]) {
    await user.click(row);
    expect(await screen.findByRole("alert")).toHaveTextContent(reason);
  }
  expect(update).not.toHaveBeenCalled();
  expect(settings.inventoryEnhance?.targets).toEqual([target]);
});

it("explains how to import a missing snapshot and leaves manual recording available", async () => {
  const pick = vi.fn();
  const { user, update } = await openPicker(pick, {
    snapshotCapturedAt: null, choices: [], reason: "请到「迦勒底同步」导入，也可以手动记录。",
  });
  expect(screen.getByText(/迦勒底同步/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "关闭" }));
  expect(screen.getByRole("button", { name: "记录当前强化页的从者" })).toBeEnabled();
  expect(pick).not.toHaveBeenCalled();
  expect(update).not.toHaveBeenCalled();
});

it("cancels the game lookup and discards a late reply", async () => {
  vi.mocked(emit).mockResolvedValue(undefined);
  let finish!: (value: unknown) => void;
  const { user, update } = await openPicker(() => new Promise(resolve => { finish = resolve; }));
  await user.click(screen.getByRole("button", { name: /玛修/ }));
  await user.click(screen.getByRole("button", { name: "取消核对" }));
  expect(emit).toHaveBeenCalledWith("cancel-cn-ember-pick");
  finish(sampleTarget("玛修"));
  await waitFor(() => expect(screen.getByRole("button", { name: "从我的从者里选" })).toBeEnabled());
  expect(update).not.toHaveBeenCalled();
});
