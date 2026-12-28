import { describe, expect, it } from "vitest";
import { invokeDevMock } from "../devMock";
import { changeSlots } from "../devMock/projects";
import { createInitialProjectSlots } from "../features/team/projectSlots";
import type { FormationChange, GrandClassDefinition, Project, ProjectCatalog } from "../types/project";
import type { CaptureHistoryState, PacketCaptureWorkspace } from "../types/packetCapture";

it("loads the dev catalogs independently of the team bond preview and stacks duplicate copies", async () => {
  const servants = await invokeDevMock<{ id: number }[]>("get_servants");
  const ces = await invokeDevMock<{ id: number }[]>("get_craft_essences");
  expect(ces.some(ce => ce.id === 1003)).toBe(true);
  const preview = await invokeDevMock<import("../types/servant").TeamBondBonuses>("get_team_bond_bonuses", {
    items: [
      { ceId: 1003, name: "午餐时光", borrowed: false, mlb: false },
      { ceId: 1003, name: "午餐时光", borrowed: true },
    ],
  });
  expect(preview.bonusesByServant[servants[0].id]).toMatchObject({
    totalPercent: 12, totalFlat: 0, matched: [{ borrowed: false }, { borrowed: true }],
  });
});

it("requires the desktop runtime for packet capture device operations", async () => {
  for (const command of ["install_capture_certificate", "configure_packet_capture", "setup_packet_capture", "start_packet_capture", "stop_packet_capture"]) {
    await expect(invokeDevMock(command)).rejects.toThrow("请在达·芬奇工房桌面端连接设备后执行此操作");
  }
});

it("returns an empty packet capture index without a default record and rejects missing records", async () => {
  const workspace = await invokeDevMock<PacketCaptureWorkspace>("get_packet_capture_workspace");
  expect(workspace.history).toEqual({ records: [], defaultRecordId: null });
  expect(await invokeDevMock<CaptureHistoryState>("delete_packet_capture_record", { recordId: null })).toEqual(workspace.history);
  await expect(invokeDevMock("select_packet_capture_record", { recordId: "missing" })).rejects.toThrow("抓包记录不存在");
});

it("clears the support servant and identity filters while preserving all equipment", async () => {
  const created = await invokeDevMock<Project>("create_project", { name: "不限助战测试" });
  const configured: Project = {
    ...created,
    supportServantId: 1, supportServantVariantKey: "1:1",
    supportServantLevelMin: 120, supportNoblePhantasmLevelMin: 5,
    supportStarMapScoreMin: 40, supportGrandStarMapScoreMin: 20,
    supportSkillLevelMins: [10, 10, 10], supportAppendSkillLevelMins: [10, 10, 10, 10, 10],
    supportGrandMode: true, supportGrandCraftEssenceIds: [1, 2, 3],
    supportGrandCraftEssenceIdLists: [[1, 4], [2], [3, 5]],
    supportGrandCraftEssenceMlbRequired: [false, true, false], supportGrandBondCeMode: "bondNp",
  };
  try {
    await invokeDevMock("update_project", { project: configured });
    const change = (value: FormationChange) =>
      invokeDevMock<Project>("change_formation", { projectId: created.id, change: value });
    await change({ type: "servant", slotId: created.slots[0].id, servantId: 1, servantVariantKey: "1:1" });
    for (const { id: slotId } of created.slots) {
      await change({ type: "craftEssences", slotId, craftEssenceIds: [1, 4], mlbRequired: false });
    }
    // A settings save from an older copy keeps the seats as they are now.
    const equipped = await invokeDevMock<Project>("update_project", { project: configured });
    expect(equipped.slots[0]).toMatchObject({ servantId: 1, craftEssenceIds: [1, 4], craftEssenceMlbRequired: false });
    const saved = await invokeDevMock<Project>("clear_support_servant", { projectId: created.id });
    expect(saved).toEqual({
      ...configured, supportServantId: null, supportServantVariantKey: null,
      supportServantLevelMin: null, supportNoblePhantasmLevelMin: null,
      supportStarMapScoreMin: null, supportGrandStarMapScoreMin: null,
      supportSkillLevelMins: [null, null, null], supportAppendSkillLevelMins: [null, null, null, null, null],
      slots: equipped.slots.map(slot => slot.type === "support" ? { ...slot, servantId: null, servantVariantKey: null } : slot),
    });
    const listed = await invokeDevMock<Project[]>("list_projects");
    expect(listed.find(project => project.id === created.id)).toEqual(saved);
  } finally {
    await invokeDevMock("delete_project", { id: created.id });
  }
});

describe("invokeDevMock manual ADB connections", () => {
  it.each(["1e3", "0x15b3", "0", "65536"])("rejects invalid port %s", async (port) => {
    await expect(invokeDevMock("connect_adb_device", { host: "android.local", port }))
      .rejects.toThrow("请输入 1-65535 之间的端口号");
  });

  it.each(["http://android.local", "android.local:5555", "[android.local]", "2001:db8:::42"])(
    "rejects invalid host %s",
    async (host) => {
      await expect(invokeDevMock("connect_adb_device", { host, port: "5555" }))
        .rejects.toThrow("请输入设备的 IP 地址或主机名，端口号请单独填写");
    },
  );

  it.each([
    [" android.local ", " +05555 ", "android.local:5555"],
    ["2001:db8::42", "5555", "[2001:db8::42]:5555"],
    ["[fe80::1%en0]", "65535", "[fe80::1%en0]:65535"],
  ])("formats supported endpoint %s", async (host, port, serial) => {
    await expect(invokeDevMock("connect_adb_device", { host, port })).resolves.toBe(serial);
  });
});

describe("invokeDevMock project catalog", () => {
  it("supports the complete project grouping workflow", async () => {
    const initialProjects = await invokeDevMock<Project[]>("list_projects");
    const initialProjectId = initialProjects[0].id;
    let catalog = await invokeDevMock<ProjectCatalog>("get_project_catalog");
    expect(catalog.ungroupedProjectIds).toContain(initialProjectId);

    catalog = await invokeDevMock<ProjectCatalog>("create_project_group", { name: "周回" });
    const groupId = catalog.groups[0].id;
    catalog = await invokeDevMock<ProjectCatalog>("create_project_group", { name: "高难" });
    const challengeGroupId = catalog.groups.find((group) => group.name === "高难")!.id;
    catalog = await invokeDevMock<ProjectCatalog>("reorder_project_groups", {
      groupIds: [challengeGroupId, groupId],
    });
    expect(catalog.groups.map((group) => group.id)).toEqual([challengeGroupId, groupId]);

    catalog = await invokeDevMock<ProjectCatalog>("move_project_to_group", {
      projectId: initialProjectId,
      groupId,
    });
    expect(catalog.groups.find((group) => group.id === groupId)?.projectIds).toEqual([
      initialProjectId,
    ]);

    const created = await invokeDevMock<Project>("create_project", {
      name: "模拟周回队伍",
      groupId,
    });
    const duplicated = await invokeDevMock<Project>("duplicate_project", {
      sourceId: created.id,
      name: "模拟周回队伍副本",
    });
    catalog = await invokeDevMock<ProjectCatalog>("get_project_catalog");
    expect(catalog.groups.find((group) => group.id === groupId)?.projectIds).toEqual([
      initialProjectId,
      created.id,
      duplicated.id,
    ]);

    catalog = await invokeDevMock<ProjectCatalog>("reorder_projects_in_group", {
      groupId,
      projectIds: [duplicated.id, created.id, initialProjectId],
    });
    expect(catalog.groups.find((group) => group.id === groupId)?.projectIds).toEqual([
      duplicated.id,
      created.id,
      initialProjectId,
    ]);

    catalog = await invokeDevMock<ProjectCatalog>("rename_project_group", {
      groupId,
      name: "活动周回",
    });
    expect(catalog.groups.find((group) => group.id === groupId)?.name).toBe("活动周回");

    await invokeDevMock<ProjectCatalog>("delete_project_group", {
      groupId: challengeGroupId,
    });
    catalog = await invokeDevMock<ProjectCatalog>("delete_project_group", { groupId });
    expect(catalog.groups).toEqual([]);
    expect(catalog.ungroupedProjectIds).toEqual(
      expect.arrayContaining([initialProjectId, created.id, duplicated.id]),
    );

    await invokeDevMock("delete_project", { id: created.id });
    await invokeDevMock("delete_project", { id: duplicated.id });
    catalog = await invokeDevMock<ProjectCatalog>("get_project_catalog");
    expect(catalog.ungroupedProjectIds).not.toContain(created.id);
    expect(catalog.ungroupedProjectIds).not.toContain(duplicated.id);
  });

  it.each([
    { id: "archer", label: "弓阶冠位", servantClass: "Archer" },
    { id: "caster", label: "术阶冠位", servantClass: "Caster" },
  ])("offers $servantClass and keeps the selected class when creating and listing a project", async (definition) => {
    const definitions = await invokeDevMock<GrandClassDefinition[]>("get_grand_class_definitions");
    expect(definitions).toContainEqual(expect.objectContaining(definition));

    const grandProject = { name: definition.label, advancedMode: true, grandClass: definition.id };
    const created = await invokeDevMock<Project>("create_project", grandProject);
    try {
      expect(created).toMatchObject(grandProject);
      const projects = await invokeDevMock<Project[]>("list_projects");
      expect(projects.find(({ id }) => id === created.id)).toMatchObject(grandProject);
    } finally {
      await invokeDevMock("delete_project", { id: created.id });
    }
  });
});

it("drafts a pod target from the mock catalog without changing the saved scheduler task", async () => {
  const snapshot = await invokeDevMock<import("../types/scheduler").SchedulerState>("get_cn_scheduler_snapshot");
  const config = snapshot.tasks.find((t) => t.kind === "stormPodClear")!.config;
  const quests = await invokeDevMock<import("../types/activityQuest").ActivityQuest[]>("get_cn_activity_quests");
  const free = quests.find((q) => q.stormPods === 0)!;
  const draft = await invokeDevMock<typeof config>("draft_cn_scheduler_pod_target", { config, activityQuestId: free.questId });
  expect(draft).toMatchObject({
    projectId: config.projectId, questId: free.questId, questLabel: free.title,
    apCost: free.ap, minApToStart: free.ap, activityStormPods: 0, minStormPods: 0,
  });
  expect(await invokeDevMock("draft_cn_scheduler_pod_target", {
    config: { ...draft, minApToStart: 85, minStormPods: 3 }, activityQuestId: null,
  })).toMatchObject({ questId: null, questLabel: null, apCost: 40, minApToStart: 85, activityStormPods: null, minStormPods: 3 });
  await expect(invokeDevMock("draft_cn_scheduler_pod_target", { config, activityQuestId: 999 })).rejects.toThrow();
  expect(await invokeDevMock("get_cn_scheduler_snapshot")).toEqual(snapshot);
});

it("moves, replaces and equips seats like the backend, by seat id", () => {
  const slots = createInitialProjectSlots();
  const ids = slots.map(slot => slot.id);
  const down = changeSlots(slots, { type: "move", slotId: ids[0], overSlotId: ids[2] });
  expect(down.map(slot => slot.id)).toEqual([ids[1], ids[2], ids[0], ...ids.slice(3)]);
  const up = changeSlots(down, { type: "move", slotId: ids[0], overSlotId: ids[1] });
  expect(up).toEqual(slots);
  const replaced = changeSlots(
    slots.map(slot => slot.id === ids[0] ? { ...slot, servantId: 1, ownedGrandMode: true } : slot),
    { type: "servant", slotId: ids[0], servantId: 2, servantVariantKey: "2" },
  );
  expect(replaced[0]).toMatchObject({ servantId: 2, servantVariantKey: "2", ownedGrandMode: undefined });
  expect(() => changeSlots(slots, { type: "mlbRequired", slotId: "gone", required: true })).toThrow("已变化");
});
