import { Theme } from "@radix-ui/themes";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke, openExternalUrl } from "../../../tauri";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { StartupWelcomeGuide, WelcomeGuideDialog } from "../WelcomeGuideDialog";

vi.mock("../../../tauri", () => ({ invoke: vi.fn(), openExternalUrl: vi.fn() }));

const title = "欢迎使用达·芬奇工房";
const idle = async (command: string) => {
  if (command === "get_welcome_guide_dismissed") return false;
  if (command === "get_cn_active_workflows") return null;
  return { status: "idle" };
};

describe("新手教程与功能指南", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset().mockImplementation(idle);
    vi.mocked(openExternalUrl).mockReset().mockResolvedValue(undefined);
  });

  it.each(["light", "dark"] as const)("shows all four topics and opens both tutorials in %s mode", async appearance => {
    const user = userEvent.setup();
    render(<Theme appearance={appearance}><WelcomeGuideDialog onClose={vi.fn()} /></Theme>);
    const dialog = within(screen.getByRole("dialog", { name: title }));
    for (const heading of ["环境与多开连接", "关卡与养成", "迦勒底同步与羁绊计算", "任务调度与自动更新提醒"]) {
      expect(dialog.getByText(heading)).toBeVisible();
    }
    expect(dialog.getByText(/国服「推图」.*自然体力.*主线物语 0 AP.*自由关首通/)).toBeVisible();
    await user.click(dialog.getByRole("button", { name: "打开完整图文指南 ↗" }));
    expect(openExternalUrl).toHaveBeenCalledWith("https://github.com/leonzhou19940810/fgo-davinci-workshop/blob/main/docs/user-guide.md");
    await user.click(dialog.getByRole("button", { name: "观看 B 站视频教程 ↗" }));
    expect(openExternalUrl).toHaveBeenCalledWith("https://www.bilibili.com/video/BV1ixCyzLEsg");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("waits for readiness and closes for this launch only", async () => {
    const user = userEvent.setup();
    const { rerender } = renderWithTheme(<StartupWelcomeGuide ready={false} server="CN" />);
    expect(invoke).not.toHaveBeenCalled();
    rerender(<StartupWelcomeGuide ready server="CN" />);
    await user.click(await screen.findByRole("button", { name: "稍后再看" }));
    rerender(<StartupWelcomeGuide ready={false} server="CN" />);
    rerender(<StartupWelcomeGuide ready server="CN" />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("set_welcome_guide_dismissed", expect.anything());
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "get_welcome_guide_dismissed")).toHaveLength(1);
  });

  it("keeps failed saves visible and retries through Rust before closing", async () => {
    const user = userEvent.setup();
    const close = vi.fn();
    vi.mocked(invoke).mockRejectedValueOnce(new Error("磁盘已满")).mockResolvedValueOnce(true);
    renderWithTheme(<WelcomeGuideDialog onClose={close} />);
    const save = screen.getByRole("button", { name: "我知道了，不再弹出" });
    await user.click(save);
    expect(await screen.findByRole("alert")).toHaveTextContent("磁盘已满");
    expect(close).not.toHaveBeenCalled();
    await user.click(save);
    expect(invoke).toHaveBeenCalledWith("set_welcome_guide_dismissed", { value: true });
    expect(close).toHaveBeenCalledOnce();
  });

  it("reports external link errors without dismissing", async () => {
    vi.mocked(openExternalUrl).mockRejectedValueOnce(new Error("浏览器不可用"));
    renderWithTheme(<WelcomeGuideDialog onClose={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: "观看 B 站视频教程 ↗" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("浏览器不可用");
    expect(invoke).not.toHaveBeenCalled();
  });

  it.each([
    ["get_automation_status", { status: "running" }],
    ["get_enhancement_automation_status", { status: "starting" }],
    ["get_craft_essence_enhancement_automation_status", { status: "running" }],
    ["get_friend_point_summon_automation_status", { status: "running" }],
    ["get_lottery_draw_status", { status: "stopping" }],
    ["get_cn_active_workflows", { scheduler: { phase: "running" } }],
    ["get_cn_active_workflows", { chapterClear: { stage: "entering" } }],
  ] as const)("does not interrupt an active task reported by %s", async (name, state) => {
    vi.mocked(invoke).mockImplementation(async cmd => cmd === name ? state : idle(cmd));
    renderWithTheme(<StartupWelcomeGuide ready server="CN" />);
    await waitFor(() => {
      if (name === "get_cn_active_workflows") {
        expect(invoke).toHaveBeenCalledWith(name, { includeDismissed: true });
      } else {
        expect(invoke).toHaveBeenCalledWith(name);
      }
    });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it.each([
    { scheduler: { phase: "paused" } },
    { scheduler: { phase: "circuitBroken" } },
    { ember: { stage: "interrupted" } },
    { ember: { stage: "awaitingResources" } },
  ])("does not treat a dismissed workflow as idle (%o)", async raw => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_cn_active_workflows") return args?.includeDismissed ? raw : {};
      return idle(cmd);
    });
    await act(async () => { renderWithTheme(<StartupWelcomeGuide ready server="CN" />); });
    expect(invoke).toHaveBeenCalledWith("get_cn_active_workflows", { includeDismissed: true });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("ignores a late settings read after the app becomes busy", async () => {
    let resolve!: (value: boolean) => void;
    vi.mocked(invoke).mockImplementationOnce(() => new Promise<boolean>(done => { resolve = done; }));
    const { rerender } = renderWithTheme(<StartupWelcomeGuide ready server="JP" />);
    rerender(<StartupWelcomeGuide ready={false} server="JP" />);
    await act(async () => resolve(false));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(invoke).toHaveBeenCalledOnce();
  });
});
