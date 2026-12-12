import { describe,expect,it,vi } from "vitest";

import { act,fireEvent,screen,waitFor,within } from "@testing-library/react";

import userEvent from "@testing-library/user-event";

import { invoke } from "@tauri-apps/api/core";




import { setup } from "./helpers/ServantSelectDialogFixtures";

import { makeServants } from "./helpers/ServantSelectDialogFixtures";

import { FIXTURE } from "./helpers/ServantSelectDialogFixtures";
describe("ServantSelectDialog", () => {



  it("switches layouts beside the search field while keeping filters and search", async () => {
    const user = userEvent.setup();
    setup();
    const search = screen.getByPlaceholderText("搜索从者名称...");
    const toggle = screen.getByRole("button", { name: "切换为网格布局" });
    expect(search.closest(".servant-search-row")).toContainElement(toggle);
    expect(screen.queryByRole("button", { name: "切换为列表布局" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /调整头像大小/ })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "术阶" }));
    await user.click(screen.getByRole("button", { name: "★5" }));
    await user.type(search, "Mer");
    await user.click(screen.getByRole("button", { name: "切换为网格布局" }));

    expect(screen.getByRole("button", { name: "切换为列表布局" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "切换为网格布局" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /调整头像大小/ })).toBeInTheDocument();
    expect(search).toHaveValue("Mer");
    expect(screen.getByRole("button", { name: "术阶" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "★5" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getAllByRole("option")).toHaveLength(1);
    expect(screen.getByRole("option", { name: "梅林" })).toBeInTheDocument();
    expect(screen.queryByText("梅林")).not.toBeInTheDocument();
    expect(screen.queryByText("永久关闭的理想乡")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "切换为列表布局" }));
    expect(screen.getAllByRole("option")).toHaveLength(1);
    expect(screen.getByText("梅林")).toBeInTheDocument();
  });



  it("restores the saved layout and size when a new picker mounts", async () => {
    const user = userEvent.setup();
    const first = setup();
    await user.click(screen.getByRole("button", { name: "切换为网格布局" }));
    await user.click(screen.getByRole("button", { name: "调整头像大小（当前：中）" }));
    expect(invoke).toHaveBeenCalledWith("update_servant_picker_settings", { action: "toggleLayout" });
    expect(invoke).toHaveBeenCalledWith("update_servant_picker_settings", { action: "cycleGridSize" });
    first.unmount();

    const second = setup();
    expect(await screen.findByRole("button", { name: "调整头像大小（当前：大）" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "切换为列表布局" }));
    second.unmount();

    setup();
    const toggle = screen.getByRole("button", { name: "切换为网格布局" });
    await waitFor(() => expect(toggle).toBeEnabled());
    expect(screen.queryByRole("button", { name: /调整头像大小/ })).not.toBeInTheDocument();
    await user.click(toggle);
    expect(screen.getByRole("button", { name: "调整头像大小（当前：大）" })).toBeInTheDocument();
  });



  it("keeps the saved layout when a pending settings save fails", async () => {
    const user = userEvent.setup();
    const defaultInvoke = vi.mocked(invoke).getMockImplementation()!;
    let rejectSave!: (error: Error) => void;
    vi.mocked(invoke).mockImplementation((command, args) => {
      if (command === "update_servant_picker_settings") {
        return new Promise((_, reject) => { rejectSave = reject; });
      }
      return defaultInvoke(command, args);
    });
    try {
      setup();
      const toggle = screen.getByRole("button", { name: "切换为网格布局" });
      await user.click(toggle);
      expect(toggle).toBeDisabled();
      expect(screen.queryByRole("button", { name: "切换为列表布局" })).not.toBeInTheDocument();
      await act(async () => { rejectSave(new Error("磁盘不可写")); });
      expect(screen.getByRole("alert")).toHaveTextContent("保存显示设置失败");
      expect(toggle).toBeEnabled();
      expect(screen.queryByRole("button", { name: /调整头像大小/ })).not.toBeInTheDocument();
    } finally {
      vi.mocked(invoke).mockImplementation(defaultInvoke);
    }
  });



  it("defaults to medium grid size and preserves size across layout changes", async () => {
    const user = userEvent.setup();
    setup({ servants: makeServants(120) });
    await user.click(screen.getByRole("button", { name: "切换为网格布局" }));
    const sizeButton = screen.getByRole("button", { name: "调整头像大小（当前：中）" });
    const toggle = screen.getByRole("button", { name: "切换为列表布局" });
    expect(sizeButton.compareDocumentPosition(toggle) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    const expectGridSize = (faceSize: number, columns: number, rowHeight: number) => {
      const options = screen.getAllByRole("option");
      expect(options[0].querySelector(".servant-face-frame")).toHaveStyle({
        width: `${faceSize}px`, height: `${faceSize}px`,
      });
      expect(within(options[0]).getByLabelText("稀有度 5 星")).toHaveTextContent("★★★★★");
      expect(options[0].querySelector(".servant-face-frame")).toContainElement(
        within(options[0]).getByRole("img", { name: "术阶" }),
      );
      expect(options[columns - 1]).toHaveStyle({ top: "0px" });
      expect(options[columns]).toHaveStyle({ top: `${rowHeight}px` });
    };
    expectGridSize(64, 6, 80);
    const scroll = screen.getByRole("listbox").parentElement!;
    fireEvent.scroll(scroll, { target: { scrollTop: 640 } });
    await user.click(sizeButton);
    expect(scroll.scrollTop).toBe(0);
    expectGridSize(80, 5, 96);
    const search = screen.getByPlaceholderText("搜索从者名称...");
    fireEvent.keyDown(search, { key: "ArrowDown" });
    expect(screen.getByRole("option", { name: "从者 6" })).toHaveAttribute("aria-selected", "true");

    await user.click(screen.getByRole("button", { name: "调整头像大小（当前：大）" }));
    expectGridSize(48, 8, 64);
    expect(screen.getByRole("option", { name: "从者 1" })).toHaveAttribute("aria-selected", "true");
    await user.click(toggle);
    expect(screen.queryByRole("button", { name: /调整头像大小/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "切换为网格布局" }));
    expectGridSize(48, 8, 64);
    await user.click(screen.getByRole("button", { name: "调整头像大小（当前：小）" }));
    expectGridSize(64, 6, 80);
  });



  it("shows faces with class and rarity in the grid and reveals full details after a sustained hover", async () => {
    const user = userEvent.setup();
    const { onSelect } = setup();
    await user.click(screen.getByRole("button", { name: "切换为网格布局" }));
    const option = screen.getByRole("option", { name: "梅林" });
    expect(option.querySelector(".servant-face-frame")).toBeInTheDocument();
    expect(option.querySelector(".servant-option-text")).toBeNull();
    const rarity = within(option).getByLabelText("稀有度 5 星");
    expect(rarity).toHaveTextContent("★★★★★");
    expect(option.querySelector(".servant-face-frame")).toContainElement(rarity);
    expect(option.querySelector(".servant-face-frame")).toContainElement(
      within(option).getByRole("img", { name: "术阶" }),
    );
    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();

    vi.useFakeTimers();
    try {
      fireEvent.pointerMove(option, { pointerType: "mouse" });
      await act(async () => { vi.advanceTimersByTime(900); });
      expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
      fireEvent.pointerLeave(option);
      await act(async () => { vi.advanceTimersByTime(200); });
      expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();

      fireEvent.pointerMove(option, { pointerType: "mouse" });
      await act(async () => { vi.advanceTimersByTime(1000); });
      const tooltip = screen.getByRole("tooltip");
      expect(tooltip).toHaveTextContent("梅林");
      expect(tooltip).toHaveTextContent("宝具：永久关闭的理想乡");
      expect(onSelect).not.toHaveBeenCalled();
      fireEvent.pointerLeave(option);
      expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });



  it("virtualizes grid rows, selects scrolled items, and resets scroll on layout changes", async () => {
    const user = userEvent.setup();
    const servants = makeServants(120);
    const { onSelect } = setup({ servants });
    await user.click(screen.getByRole("button", { name: "切换为网格布局" }));

    const options = screen.getAllByRole("option");
    expect(options.length).toBeLessThan(servants.length);
    expect(options[0].style.top).toBe(options[5].style.top);
    expect(options[6]).toHaveStyle({ top: "80px" });
    const search = screen.getByPlaceholderText("搜索从者名称...");
    fireEvent.keyDown(search, { key: "ArrowDown" });
    expect(options[6]).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(search, { key: "ArrowUp" });
    expect(options[0]).toHaveAttribute("aria-selected", "true");
    expect(screen.queryByRole("option", { name: "从者 120" })).not.toBeInTheDocument();
    await waitFor(() => {
      const faceCalls = vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "get_servant_face_path");
      expect(faceCalls.length).toBeLessThan(servants.length);
    });

    const scroll = screen.getByRole("listbox").parentElement!;
    fireEvent.scroll(scroll, { target: { scrollTop: 80 * 19 } });
    expect(screen.queryByRole("option", { name: "从者 1" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: "从者 120" }));
    expect(onSelect).toHaveBeenCalledWith(servants[119]);

    fireEvent.scroll(scroll, { target: { scrollTop: 80 * 19 } });
    await user.click(screen.getByRole("button", { name: "切换为列表布局" }));
    expect(scroll.scrollTop).toBe(0);
    expect(screen.getByText("从者 1")).toBeInTheDocument();
  });



  it("adapts grid columns to the viewport and navigates by row and column", async () => {
    const width = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(350);
    try {
      const user = userEvent.setup();
      const servants = makeServants(12);
      const { onSelect } = setup({ servants, disabledIds: [12] });
      await user.click(screen.getByRole("button", { name: "切换为网格布局" }));
      const options = screen.getAllByRole("option");
      expect(options[0].style.top).toBe(options[3].style.top);
      expect(options[4]).toHaveStyle({ top: "80px" });
      expect(screen.queryByRole("option", { name: "从者 12" })).not.toBeInTheDocument();

      const search = screen.getByPlaceholderText("搜索从者名称...");
      fireEvent.keyDown(search, { key: "ArrowDown" });
      expect(options[4]).toHaveAttribute("aria-selected", "true");
      fireEvent.keyDown(search, { key: "ArrowUp" });
      fireEvent.keyDown(search, { key: "ArrowRight" });
      expect(options[0]).toHaveAttribute("aria-selected", "true");
      fireEvent.keyDown(options[0], { key: "ArrowRight" });
      fireEvent.keyDown(options[0], { key: "ArrowDown" });
      expect(options[5]).toHaveAttribute("aria-selected", "true");
      fireEvent.keyDown(options[0], { key: "ArrowLeft" });
      fireEvent.keyDown(options[0], { key: "Enter" });
      expect(onSelect).toHaveBeenCalledWith(servants[4]);
    } finally {
      width.mockRestore();
    }
  });



  it.each([
    { servantClass: "Caster", rarity: 5, label: "术阶", icon: "gold_caster.png" },
    { servantClass: "Archer", rarity: 1, label: "弓阶", icon: "silver_archer.png" },
    { servantClass: "BeastEresh", rarity: 5, label: "兽阶", icon: "gold_beast.png" },
    { servantClass: "Unknown", rarity: 3, label: "Unknown", icon: "silver_unknown.png" },
  ])("overlays the $servantClass class icon on grid faces", async ({ servantClass, rarity, label, icon }) => {
    const user = userEvent.setup();
    setup({ servants: [{ ...FIXTURE[0], class: servantClass, rarity }] });
    await user.click(screen.getByRole("button", { name: "切换为网格布局" }));
    const option = screen.getByRole("option", { name: "阿尔托莉雅·卡斯特" });
    const classIcon = within(option).getByRole("img", { name: label });
    expect(classIcon).toHaveAttribute("src", expect.stringContaining(icon));
    expect(classIcon).toHaveClass("servant-face-class-icon");
    expect(option.querySelector(".servant-face-frame")).toContainElement(classIcon);
  });



  it.each(["list", "grid"])("opens portrait settings and refreshes the avatar in %s layout", async (layout) => {
    const user = userEvent.setup();
    const onPortraitSaved = vi.fn();
    let selectedPortraitId = 4_000_130;
    const defaultInvoke = vi.mocked(invoke).getMockImplementation()!;
    vi.mocked(invoke).mockImplementation(
      async (cmd: string, args) => {
        if (cmd === "get_servant_face_path") {
          return `/tmp/face_servant_${selectedPortraitId}.png`;
        }
        if (cmd === "list_servant_portraits") {
          return {
            options: [
              { id: 1, path: "/tmp/narrow_servant_1.png" },
              { id: 2, path: "/tmp/narrow_servant_2.png" },
              { id: 4_000_130, path: "/tmp/narrow_servant_4000130.png" },
            ],
            selectedId: 4_000_130,
          };
        }
        if (cmd === "save_servant_portrait_selection") {
          selectedPortraitId = (args as Record<string, unknown> | undefined)
            ?.portraitId as number;
        }
        return defaultInvoke(cmd, args);
      }
    );
    const { onSelect } = setup({
      servants: [
        {
          id: 444,
          variantKey: "444:1",
          faceId: 4_000_130,
          name_cn: "Ｕ－奥尔加玛丽",
          name_jp: "Ｕ－オルガマリー",
          name_en: "U-Olga Marie",
          class: "Beast",
          rarity: 5,
        },
      ],
      onPortraitSaved,
    });

    if (layout === "grid") {
      await user.click(screen.getByRole("button", { name: "切换为网格布局" }));
    }

    const option = screen.getByRole("option", { name: /Ｕ－奥尔加玛丽/ });
    await waitFor(() => {
      expect(option?.querySelector(".servant-face-frame img")).toHaveAttribute(
        "src",
        "asset:///tmp/face_servant_4000130.png"
      );
    });

    fireEvent.contextMenu(option as HTMLElement);
    expect(
      await screen.findByText("立绘设置 — Ｕ－奥尔加玛丽")
    ).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith("list_servant_portraits", {
      servantId: 444,
      variantKey: "444:1",
    });
    expect(onSelect).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "立绘 2" }));
    await user.click(screen.getByRole("button", { name: "确认" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("save_servant_portrait_selection", {
        variantKey: "444:1",
        portraitId: 2,
      });
      expect(onPortraitSaved).toHaveBeenCalledTimes(1);
      expect(option?.querySelector(".servant-face-frame img")).toHaveAttribute(
        "src",
        "asset:///tmp/face_servant_2.png"
      );
    });
  });
});
