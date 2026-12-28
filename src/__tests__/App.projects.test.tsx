
import { act,fireEvent,screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";

import { listen } from "@tauri-apps/api/event";


import { beforeEach,describe,expect,it,vi } from "vitest";

import App from "../App";

import { renderWithTheme } from "../test/renderWithTheme";

import { createInitialProjectSlots } from "../features/team/projectSlots";
import { MASH } from "../features/team/__tests__/helpers/ContentGridFixtures";

import { changeSlots } from "../devMock/projects";
import type { FormationChange, Project } from "../types/project";



import { checkApplicationUpdate } from "../features/settings/applicationUpdate";

import { installAppMock, openFormation } from "./helpers/AppFixtures";

import { revealSettings } from "./helpers/AppFixtures";


import { projects } from "./helpers/AppFixtures";



vi.mock("../features/settings/applicationUpdate", () => ({
  checkApplicationUpdate: vi.fn(async () => null),
}));
describe("App active project restore", () => {

  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(listen).mockReset();
    vi.mocked(listen).mockResolvedValue(() => {});
    vi.mocked(checkApplicationUpdate).mockResolvedValue(null);
  });


  it("opens the last selected project on startup", async () => {
    installAppMock("project-2");

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第二套")).toBeInTheDocument();
    await openFormation();
    expect(screen.getByRole("button", { name: "第二套" })).toBeVisible();
  });

  describe("delayed support CE writes", () => {
    const catalog = ["礼装甲", "礼装乙", "礼装丙"].map((name, i) => ({
      id: i + 1, name, rarity: 5, category: "normal",
    }));

    async function setup(grand: boolean, options: { ids?: number[]; failFirst?: boolean; withServant?: boolean } = {}) {
      const { ids = [], failFirst = false, withServant = false } = options;
      const initial: Project[] = projects.map(project => ({
        ...project, supportGrandMode: grand,
        slots: project.slots.map(slot => {
          if (withServant && slot.id === "slot-0") return {
            ...slot, servantId: MASH.id, servantVariantKey: MASH.variantKey,
          };
          return slot.type === "support" && !grand ? {
            ...slot, craftEssenceId: ids[0] ?? null, craftEssenceIds: ids, craftEssenceMultiSelect: ids.length > 1,
          } : slot;
        }),
        supportGrandCraftEssenceIds: [grand ? ids[0] ?? null : null, null, null],
        supportGrandCraftEssenceIdLists: [grand ? ids : [], [], []],
        supportGrandCraftEssenceMlbRequired: [true, false, true],
      }));
      installAppMock(initial[0].id, { projectList: initial });
      const original = vi.mocked(invoke).getMockImplementation()!;
      const writes: Project[] = [];
      const persisted = new Map(initial.map(project => [project.id, project]));
      let release!: () => void;
      const first = new Promise<void>(resolve => { release = resolve; });
      vi.mocked(invoke).mockImplementation((async (cmd, args) => {
        if (cmd === "get_servants" && withServant) return [MASH];
        if (cmd === "create_formation_share") return { code: "TUFTSA==", characters: 8, copied: true };
        if (cmd === "delete_slot_servant") {
          const { projectId, slotId } = args as { projectId: string; slotId: string };
          const current = persisted.get(projectId)!;
          const project = { ...current, slots: current.slots.map(slot =>
            slot.id === slotId ? { ...slot, servantId: null, servantVariantKey: null } : slot
          ) };
          persisted.set(projectId, project);
          return { project };
        }
        if (cmd === "get_craft_essences") return catalog;
        if (cmd === "get_craft_essence_picker_data") return {
          craftEssences: catalog, recommendedIds: [1, 2, 3], bonusDetails: {},
        };
        if (cmd !== "update_project" && cmd !== "change_formation") return original(cmd, args);
        let project: Project;
        if (cmd === "change_formation") {
          const { projectId, change } = args as { projectId: string; change: FormationChange };
          const current = persisted.get(projectId)!;
          project = { ...current, slots: changeSlots(current.slots, change) };
        } else {
          project = (args as { project: Project }).project;
        }
        writes.push(project);
        if (writes.length === 1) {
          await first;
          if (failFirst) throw new Error("满破保存失败");
        }
        // The backend can normalize fields unknown to the queued edit.
        const saved = writes[0] === project ? { ...project, mysticCodeId: 99 } : project;
        persisted.set(project.id, saved);
        return saved;
      }) as typeof invoke);
      const user = userEvent.setup();
      const view = renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
      await screen.findByText("第一套");
      await openFormation(user);
      const open = async (label: string) => {
        const support = within(view.container.querySelector<HTMLElement>(".slot-card.is-support")!);
        await user.click(await support.findByLabelText(label));
        const dialog = within(await screen.findByRole("dialog", { name: "选择礼装" }));
        await dialog.findByText("礼装甲");
        return {
          mlb: dialog.getByRole("checkbox", { name: "满破礼装" }),
          multi: dialog.getByRole("checkbox", { name: /多选礼装/ }),
          confirm: async (...names: string[]) => {
            for (const name of names) await user.click(dialog.getByText(name));
            await user.click(dialog.getByRole("button", { name: "确认选择" }));
          },
        };
      };
      const share = async () => {
        await user.click(screen.getByRole("button", { name: "队伍操作" }));
        await user.click(await screen.findByRole("menuitem", { name: "分享编队" }));
      };
      return { user, open, writes, persisted, share, finishFirst: () => act(async () => { release(); await first; }) };
    }

    describe.each([false, true])("queued support changes (grand=%s)", grand => {
      const add = grand ? "新增冠位礼装 1" : "新增礼装";
      const idsOf = (saved: Project) => grand
        ? saved.supportGrandCraftEssenceIdLists?.[0]
        : saved.slots.find(slot => slot.type === "support")?.craftEssenceIds;
      const mlbOf = (saved: Project) => grand
        ? saved.supportGrandCraftEssenceMlbRequired?.[0]
        : saved.slots.find(slot => slot.type === "support")?.craftEssenceMlbRequired;

      it("removes two IDs before the first response without restoring the first", async () => {
        const { user, writes, persisted, finishFirst } = await setup(grand, { ids: [1, 2, 3] });
        await user.click(await screen.findByLabelText(grand ? "冠位礼装 1：礼装甲等 3 张" : "礼装：礼装甲等 3 张"));
        await user.click(await screen.findByLabelText("删除礼装 礼装甲"));
        await user.click(screen.getByLabelText("删除礼装 礼装乙"));
        expect(writes.map(idsOf)).toEqual([[2, 3]]);
        await finishFirst();
        await waitFor(() => expect(writes).toHaveLength(2));
        expect(idsOf(persisted.get("project-1")!)).toEqual([3]);
      });

      it("preserves uncatalogued IDs across an MLB-only change and a queued append", async () => {
        const { user, open, writes, persisted, finishFirst } = await setup(grand, { ids: [1, 2262] });
        const picker = await open(add);
        await user.click(picker.mlb);
        await user.click(picker.multi);
        await picker.confirm("礼装乙", "礼装丙");
        expect(writes.map(idsOf)).toEqual([[1, 2262]]);
        await finishFirst();
        await waitFor(() => expect(writes).toHaveLength(2));
        const saved = persisted.get("project-1")!;
        expect(idsOf(saved)).toEqual([1, 2262, 2, 3]);
        expect(mlbOf(saved)).toBe(false);
      });

      it("blocks sharing after an MLB failure until a combined list and MLB retry succeeds", async () => {
        const { user, open, writes, persisted, share, finishFirst } = await setup(grand, { failFirst: true });
        const picker = await open(grand ? "选择冠位礼装 1" : "选择礼装");
        await user.click(picker.mlb);
        await user.click(picker.multi);
        await picker.confirm("礼装甲", "礼装乙");
        expect(writes).toHaveLength(1);
        await finishFirst();
        await waitFor(() => expect(writes).toHaveLength(2));
        expect(idsOf(persisted.get("project-1")!)).toEqual([1, 2]);
        expect(mlbOf(persisted.get("project-1")!)).toBe(true);
        await share();
        expect(await screen.findByText(/编队尚有保存失败的修改/)).toBeVisible();
        expect(invoke).not.toHaveBeenCalledWith("create_formation_share", expect.anything());
        const retry = await open(add);
        await user.click(retry.multi);
        await user.click(retry.mlb);
        await retry.confirm("礼装丙");
        await share();
        expect(await screen.findByRole("textbox", { name: "可手动复制的分享码" })).toHaveValue("TUFTSA==");
        expect(writes).toHaveLength(3);
        expect(idsOf(persisted.get("project-1")!)).toEqual([1, 2, 3]);
        expect(mlbOf(persisted.get("project-1")!)).toBe(false);
      });
    });

    it("keeps a failed combined edit's MLB error after retrying its list and saving another position's MLB", async () => {
      const { user, open, writes, persisted, share, finishFirst } = await setup(true, { failFirst: true });
      const first = await open("选择冠位礼装 1");
      await user.click(first.multi);
      await user.click(first.mlb);
      await first.confirm("礼装甲");
      // Pending selections are now visible before the backend replies.
      const retry = await open("新增冠位礼装 1");
      await user.click(retry.multi);
      await retry.confirm("礼装乙");
      const third = await open("选择冠位礼装 3");
      await user.click(third.multi);
      await user.click(third.mlb);
      await third.confirm("礼装丙");
      expect(writes).toHaveLength(1);
      await finishFirst();
      await waitFor(() => expect(writes).toHaveLength(3));
      expect(persisted.get("project-1")).toMatchObject({
        supportGrandCraftEssenceIdLists: [[2], [], [3]],
        supportGrandCraftEssenceMlbRequired: [true, false, false],
      });
      await share();
      expect(await screen.findByText(/编队尚有保存失败的修改/)).toBeVisible();
      expect(invoke).not.toHaveBeenCalledWith("create_formation_share", expect.anything());
      const repair = await open("新增冠位礼装 1");
      await user.click(repair.mlb);
      await user.keyboard("{Escape}");
      await share();
      expect(await screen.findByRole("textbox", { name: "可手动复制的分享码" })).toHaveValue("TUFTSA==");
      expect(persisted.get("project-1")?.supportGrandCraftEssenceMlbRequired).toEqual([false, false, false]);
    });

    it("deletes an owned servant after both pending CE saves without writing back a snapshot", async () => {
      const { user, open, persisted, finishFirst } = await setup(false, { withServant: true });
      const picker = await open("选择礼装");
      await user.click(picker.mlb);
      await user.click(picker.multi);
      await picker.confirm("礼装甲", "礼装乙");
      fireEvent.contextMenu(await screen.findByText("玛修"));
      await user.click(await screen.findByRole("menuitem", { name: "删除" }));
      await user.click(await screen.findByRole("button", { name: "确认" }));
      const mutations = () => vi.mocked(invoke).mock.calls.map(([cmd]) => cmd)
        .filter(cmd => cmd === "change_formation" || cmd === "delete_slot_servant");
      expect(mutations()).toEqual(["change_formation"]);
      await finishFirst();
      await waitFor(() => expect(screen.queryByText("玛修")).toBeNull());
      expect(mutations()).toEqual(["change_formation", "change_formation", "delete_slot_servant"]);
      const saved = persisted.get("project-1")!;
      expect(saved.slots[0].servantId).toBeNull();
      expect(saved.slots[2]).toMatchObject({ craftEssenceIds: [1, 2], craftEssenceMlbRequired: false });
    });

    it.each(["选择礼装", "选择冠位礼装 1", "选择冠位礼装 3"])("keeps an in-flight single MLB change when switching to multi via %s", async entry => {
      const { user, open, writes, persisted, finishFirst } = await setup(entry !== "选择礼装");
      const { mlb, multi, confirm } = await open(entry);
      await user.click(mlb);
      expect(writes).toHaveLength(1);
      await user.click(multi);
      await finishFirst();
      await waitFor(() => expect(mlb).not.toBeChecked());
      await confirm("礼装甲", "礼装乙");
      await waitFor(() => expect(writes).toHaveLength(2));
      const saved = persisted.get("project-1")!;
      expect(saved.mysticCodeId).toBe(99);
      if (entry === "选择礼装") {
        expect(saved.slots.find(slot => slot.type === "support")).toMatchObject({
          craftEssenceId: 1, craftEssenceIds: [1, 2], craftEssenceMlbRequired: false,
        });
      } else {
        const index = entry === "选择冠位礼装 1" ? 0 : 2;
        expect(saved.supportGrandCraftEssenceIdLists?.[index]).toEqual([1, 2]);
        expect(saved.supportGrandCraftEssenceMlbRequired?.[index]).toBe(false);
      }
    });

    it("serializes two grand positions and merges the second with the backend response", async () => {
      const { user, open, writes, persisted, finishFirst } = await setup(true);
      const first = await open("选择冠位礼装 1");
      await user.click(first.multi);
      await user.click(first.mlb);
      await first.confirm("礼装甲", "礼装乙");
      const third = await open("选择冠位礼装 3");
      await user.click(third.multi);
      await third.confirm("礼装丙");
      expect(writes).toHaveLength(1);
      await finishFirst();
      await waitFor(() => expect(writes).toHaveLength(2));
      expect(persisted.get("project-1")).toMatchObject({
        mysticCodeId: 99, supportGrandCraftEssenceIds: [1, null, 3],
        supportGrandCraftEssenceIdLists: [[1, 2], [], [3]],
        supportGrandCraftEssenceMlbRequired: [false, false, true],
      });
    });

    it("retains the ordinary support MLB change when confirmation precedes the first reply", async () => {
      const { user, open, writes, persisted, finishFirst } = await setup(false);
      const { mlb, multi, confirm } = await open("选择礼装");
      await user.click(mlb);
      await user.click(multi);
      await confirm("礼装甲", "礼装乙");
      expect(writes).toHaveLength(1);
      await finishFirst();
      await waitFor(() => expect(writes).toHaveLength(2));
      const saved = persisted.get("project-1")!;
      expect(saved.mysticCodeId).toBe(99);
      expect(saved.slots.find(slot => slot.type === "support")).toMatchObject({
        craftEssenceIds: [1, 2], craftEssenceMlbRequired: false,
      });
    });

    it("issues no project write across repeated cancel, Escape and exit from multi-select", async () => {
      const { user, open, writes } = await setup(true);
      for (const exit of ["cancel", "Escape", "uncheck"]) {
        const { mlb, multi } = await open("选择冠位礼装 1");
        expect(multi).not.toBeChecked();
        expect(mlb).toBeChecked();
        await user.click(multi);
        await user.click(screen.getByText("礼装乙"));
        await user.click(mlb);
        if (exit === "uncheck") {
          await user.click(multi);
          expect(mlb).toBeChecked();
        }
        if (exit === "cancel") await user.click(screen.getByRole("button", { name: "取消" }));
        else await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog", { name: "选择礼装" })).toBeNull();
        expect(writes).toHaveLength(0);
      }
    });

    it("keeps another project writable while the first project is saving", async () => {
      const { user, open, writes, persisted, finishFirst } = await setup(true);
      const first = await open("选择冠位礼装 1");
      await user.click(first.multi);
      await user.click(first.mlb);
      await first.confirm("礼装甲", "礼装乙");
      await user.click(screen.getByRole("button", { name: "第一套" }));
      await user.click(screen.getByRole("button", { name: /^普通 第二套/ }));
      const other = await open("选择冠位礼装 3");
      await user.click(other.multi);
      await other.confirm("礼装丙");
      expect(writes.map(project => project.id)).toEqual(["project-1", "project-2"]);
      await finishFirst();
      expect(persisted.get("project-1")?.supportGrandCraftEssenceIdLists).toEqual([[1, 2], [], []]);
      expect(persisted.get("project-2")).toMatchObject({
        supportGrandCraftEssenceIdLists: [[], [], [3]],
        supportGrandCraftEssenceMlbRequired: [true, false, true],
      });
      expect(screen.getByRole("button", { name: "第二套" })).toBeVisible();
    });
  });

  it("says why the teams cannot be read and loads them on a retry", async () => {
    installAppMock("project-1");
    const original = vi.mocked(invoke).getMockImplementation()!;
    let broken = true;
    vi.mocked(invoke).mockImplementation((async (cmd, args) => {
      if (cmd === "ensure_default_project" && broken) throw "项目配置格式错误（projects.json）";
      return original(cmd, args);
    }) as typeof invoke);
    const user = userEvent.setup();
    const view = renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation(user);
    expect(await screen.findByRole("alert")).toHaveTextContent("读取队伍失败：项目配置格式错误（projects.json）");
    // Empty slots that ignore every click must not be shown.
    expect(view.container.querySelector(".slot-card")).toBeNull();
    broken = false;
    await user.click(screen.getByRole("button", { name: "重新读取" }));
    await waitFor(() => expect(view.container.querySelectorAll(".slot-card")).toHaveLength(6));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("offers a new team when none is left and reports a failed creation", async () => {
    installAppMock(null, { projectList: [] });
    const original = vi.mocked(invoke).getMockImplementation()!;
    let broken = true;
    vi.mocked(invoke).mockImplementation((async (cmd, args) => {
      if (cmd === "get_project_catalog") return { schemaVersion: 1, groups: [], ungroupedProjectIds: broken ? [] : ["new"] };
      if (cmd !== "create_project") return original(cmd, args);
      if (broken) throw "替换项目配置失败：拒绝访问";
      return { id: "new", name: "默认队伍", slots: createInitialProjectSlots() };
    }) as typeof invoke);
    const user = userEvent.setup();
    const view = renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation(user);
    await user.click(await screen.findByRole("button", { name: "新建队伍" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("新建队伍失败：替换项目配置失败：拒绝访问");
    broken = false;
    await user.click(screen.getByRole("button", { name: "新建队伍" }));
    await waitFor(() => expect(view.container.querySelectorAll(".slot-card")).toHaveLength(6));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("does not carry a failed copy over to another team", async () => {
    installAppMock("project-1");
    const original = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation((async (cmd, args) => {
      if (cmd === "duplicate_project") throw "磁盘已满";
      if (cmd === "update_project") throw "拒绝访问";
      return original(cmd, args);
    }) as typeof invoke);
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation(user);
    await user.click(screen.getByRole("button", { name: "队伍操作" }));
    await user.click(await screen.findByRole("menuitem", { name: /复制/ }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: /复制|确定|确认|创建/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("复制队伍失败：磁盘已满");
    // A later failed edit must not be hidden behind the older message.
    await user.click(screen.getByRole("switch", { name: "自动使用茶壶" }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("请重新改一次：拒绝访问"));
    await user.click(screen.getByRole("button", { name: "第一套" }));
    await user.click(await screen.findByText("第二套"));
    await waitFor(() => expect(screen.queryByRole("alert")).not.toBeInTheDocument());
  });

  it("shows an unsaved edit on the team page until it is saved", async () => {
    installAppMock("project-1");
    const original = vi.mocked(invoke).getMockImplementation()!;
    let broken = true;
    vi.mocked(invoke).mockImplementation((async (cmd, args) => {
      if (cmd !== "update_project") return original(cmd, args);
      if (broken) throw "替换项目配置失败：拒绝访问";
      return (args as { project: Project }).project;
    }) as typeof invoke);
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation(user);
    const teapot = await screen.findByRole("switch", { name: "自动使用茶壶" });
    await user.click(teapot);
    expect(await screen.findByRole("alert")).toHaveTextContent("请重新改一次：替换项目配置失败：拒绝访问");
    broken = false;
    await user.click(teapot);
    await waitFor(() => expect(screen.queryByRole("alert")).not.toBeInTheDocument());
    expect(teapot).toBeChecked();
  });

  it("blocks command navigation when no project is available", async () => {
    installAppMock(null, { projectList: [] });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    const next = await screen.findByRole("button", { name: "指令设置" });
    expect(next).toBeDisabled();
    await user.click(next);
    expect(screen.queryByRole("heading", { name: "指令" })).not.toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("load_command_editor", expect.anything());
    expect(screen.getByRole("button", { name: "主页" })).toBeEnabled();
  });


  it("falls back to the first project when the saved project no longer exists", async () => {
    installAppMock("missing-project");

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await openFormation();
    expect(screen.getByRole("button", { name: "第一套" })).toBeVisible();
  });


  it("stops an MCP battle from the shared status panel", async () => {
    let onMcpBattleStart: Parameters<typeof listen>[1] | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "mcp-battle-started") onMcpBattleStart = handler;
      return () => {};
    });
    installAppMock("project-1", { battleStartPanel: "runStatus" });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");

    await act(async () => onMcpBattleStart?.({ event: "mcp-battle-started", id: 0, payload: null }));
    await user.click(screen.getByRole("button", { name: "停止战斗" }));

    expect(invoke).toHaveBeenCalledWith("stop_automation");
    expect(invoke).not.toHaveBeenCalledWith("start_automation", expect.anything());
  });


  it("keeps the project selected while an external project refresh is pending", async () => {
    let onExternalProjectsUpdated: Parameters<typeof listen>[1] | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === "external-projects-updated") onExternalProjectsUpdated = handler;
      return () => {};
    });
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    await screen.findByText("第一套");

    const mock = vi.mocked(invoke).getMockImplementation()!;
    let finishRefresh: (list: Project[]) => void = () => {};
    const refreshedProjects = new Promise<Project[]>((resolve) => { finishRefresh = resolve; });
    vi.mocked(invoke).mockImplementation(((command, args) =>
      command === "list_projects" ? refreshedProjects : mock(command, args)
    ) as typeof invoke);
    await act(async () => onExternalProjectsUpdated?.({
      event: "external-projects-updated", id: 0, payload: null,
    }));
    await user.click(screen.getByRole("button", { name: "第一套" }));
    await user.type(screen.getByRole("textbox", { name: "搜索队伍" }), "第二");
    await user.click(screen.getByRole("button", { name: /^普通 第二套/ }));

    await act(async () => finishRefresh([
      ...projects,
      { id: "project-3", name: "MCP 编队", slots: createInitialProjectSlots() },
    ]));

    expect(screen.getByRole("button", { name: "第二套" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "第二套" }));
    await user.clear(screen.getByRole("textbox", { name: "搜索队伍" }));
    expect(screen.getByRole("button", { name: /^普通 MCP 编队/ })).toBeVisible();
  });


  it("keeps the shared operation log collapsed when CE automation starts", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    expect(await screen.findByText("第一套")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /操作日志/ }));
    expect(
      screen.getByRole("button", { name: "关闭操作日志" })
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "礼装强化" }));
    await user.click(
      await screen.findByRole("button", { name: "开始制作丸子" })
    );

    expect(
      screen.queryByRole("button", { name: "关闭操作日志" })
    ).not.toBeInTheDocument();
  });


  it("shares formation party selection and settings on the rank-up quest page", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await screen.findByText("第一套");
    await user.click(screen.getByRole("button", { name: "强化任务" }));
    await user.click(await screen.findByRole("button", { name: "第一套" }));
    await user.type(screen.getByRole("textbox", { name: "搜索队伍" }), "第二");
    await user.click(screen.getByRole("button", { name: /^普通 第二套/ }));
    expect(invoke).toHaveBeenCalledWith("set_active_project_id", { activeProjectId: "project-2" });
    expect(screen.getByRole("button", { name: "第二套" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "队伍操作" }));
    await user.click(screen.getByRole("menuitem", { name: "队伍设置" }));
    expect(screen.getByRole("dialog", { name: "队伍设置" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "关闭队伍设置" }));
    expect(screen.getByRole("heading", { name: "强化任务" })).toBeInTheDocument();
  });


  it("shows the saved teapot state as text and enters run settings from the formation wheel", async () => {
    installAppMock("wheel-team", { projectList: [{
      id: "wheel-team", name: "转盘测试", slots: createInitialProjectSlots(), useTeapot: true,
    }] });
    const user = userEvent.setup();
    renderWithTheme(<App theme="light" themePreference="light" onThemeChange={vi.fn()} />);
    await openFormation();
    await screen.findByText("转盘测试");
    expect(screen.getByRole("switch", { name: "自动使用茶壶", checked: true })).toHaveTextContent("开");
    await user.click(screen.getByRole("button", { name: "编队，切换页面" }));
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("option", { name: "出击", selected: true })).toBeVisible();
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("heading", { name: "运行设置" })).toBeVisible();
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === "start_automation")).toBe(false);
  });


  it("opens settings as a page, switches sections and returns to the selected project", async () => {
    installAppMock("project-1");
    const user = userEvent.setup();

    renderWithTheme(
      <App theme="light" themePreference="light" onThemeChange={vi.fn()} />
    );

    await openFormation();
    expect(await screen.findByText("第一套")).toBeInTheDocument();

    const settingsItem = await revealSettings(user);
    expect(screen.queryByRole("main", { name: "设置" })).not.toBeInTheDocument();
    expect(screen.getByText("第一套")).toBeVisible();
    await user.click(settingsItem);

    expect(await screen.findByRole("heading", { name: "外观" })).toBeInTheDocument();
    expect(screen.getByRole("main", { name: "设置" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByText("第一套")).not.toBeVisible();
    expect(screen.getByRole("button", { name: "基础设置" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "阈值设置" }));

    expect(
      await screen.findByText("此处为全局设置；若只想针对某个队伍进行设置，请前往队伍设置页面。")
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "队伍管理" }));

    expect(await screen.findByRole("button", { name: "导入队伍" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "导出队伍" })).toBeInTheDocument();
    expect(screen.getByText("第一套")).not.toBeVisible();

    await user.click(screen.getByRole("button", { name: "资源管理" }));

    expect(await screen.findByText("CV 运行时")).toBeInTheDocument();
    expect(screen.getByText("CV 运行时")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "关闭设置" }));
    expect(await screen.findByText("第一套")).toBeInTheDocument();
    expect(screen.queryByRole("main", { name: "设置" })).not.toBeInTheDocument();
  });
});
