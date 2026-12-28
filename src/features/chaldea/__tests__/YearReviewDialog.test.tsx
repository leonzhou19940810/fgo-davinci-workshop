import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke, listen } from "../../../tauri";
import type { YearReviewResult } from "../../../types/yearReview";
import { ChaldeaSyncPage } from "../ChaldeaSyncPage";
import { YearReviewDialog } from "../YearReviewDialog";
import { drawYearReview, yearReviewPng } from "../yearReviewCanvas";
import { idle, snapshot, yearReview } from "./fixtures";

vi.mock("../../../tauri", () => ({ invoke: vi.fn(), listen: vi.fn(), openExternalUrl: vi.fn() }));
// jsdom 没有 canvas：绘制与导出 PNG 都换成桩，只测弹窗的行为。
vi.mock("../yearReviewCanvas", () => ({ drawYearReview: vi.fn(), yearReviewPng: vi.fn() }));

const ready: YearReviewResult = { status: "ready", review: yearReview };

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((onResolve, onReject) => { resolve = onResolve; reject = onReject; });
  return { promise, resolve, reject };
}

/** 按命令名排队的 invoke 回复；没排到的命令直接报错。 */
function reply(handlers: Record<string, Array<() => Promise<unknown>>>) {
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    const next = handlers[command]?.shift();
    if (!next) throw new Error(`Unexpected command: ${command}`);
    return next();
  });
}

async function openDialog(props: React.ComponentProps<typeof YearReviewDialog> = {}) {
  const user = userEvent.setup();
  renderWithTheme(<YearReviewDialog {...props} />);
  await user.click(screen.getByRole("button", { name: "星之年鉴" }));
  return { user, dialog: screen.getByRole("dialog", { name: "星之年鉴" }) };
}

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(drawYearReview).mockResolvedValue({ width: 1080, height: 4163 });
  vi.mocked(yearReviewPng).mockReturnValue("iVBORw0KGgo=");
});

it("opens, requests the review once and draws it before saving is allowed", async () => {
  const pending = deferred<YearReviewResult>();
  reply({ get_year_review: [() => pending.promise] });
  const { dialog } = await openDialog();
  expect(within(dialog).getByRole("status", { name: "正在读取星之年鉴" })).toBeInTheDocument();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("get_year_review");

  pending.resolve(ready);
  const canvas = await within(dialog).findByRole("img", { name: "星之年鉴长图" });
  await waitFor(() => expect(drawYearReview).toHaveBeenCalledExactlyOnceWith(canvas, yearReview));
  expect(await within(dialog).findByRole("button", { name: "保存图片" })).toBeEnabled();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("asks for a sync when the save has no summon records", async () => {
  reply({ get_year_review: [async () => ({ status: "needsSync" })] });
  const { dialog } = await openDialog();
  expect(await within(dialog).findByText("还没有召唤记录，请先点一次「同步迦勒底」")).toBeVisible();
  expect(within(dialog).queryByRole("button", { name: "保存图片" })).not.toBeInTheDocument();
  expect(within(dialog).queryByRole("button", { name: "去同步" })).not.toBeInTheDocument();
  expect(drawYearReview).not.toHaveBeenCalled();
});

it("leads to the sync page when opened away from it", async () => {
  reply({ get_year_review: [async () => ({ status: "needsSync" })] });
  const onOpenSync = vi.fn();
  const { user, dialog } = await openDialog({ onOpenSync });
  await user.click(await within(dialog).findByRole("button", { name: "去同步" }));
  expect(onOpenSync).toHaveBeenCalledOnce();
});

it("shows the backend error and loads again on retry", async () => {
  reply({ get_year_review: [async () => { throw "Error: 读取召唤记录失败"; }, async () => ready] });
  const { user, dialog } = await openDialog();
  expect(await within(dialog).findByRole("alert")).toHaveTextContent("读取召唤记录失败");
  await user.click(within(dialog).getByRole("button", { name: "重试" }));
  expect(await within(dialog).findByRole("button", { name: "保存图片" })).toBeEnabled();
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
});

it("saves the PNG once while a save is in flight and shows where it went", async () => {
  const saving = deferred<string | null>();
  reply({ get_year_review: [async () => ready], save_year_review: [() => saving.promise] });
  const { user, dialog } = await openDialog();
  const save = await within(dialog).findByRole("button", { name: "保存图片" });
  await waitFor(() => expect(save).toBeEnabled());
  await user.click(save);
  expect(save).toBeDisabled();
  await user.click(save);
  expect(invoke).toHaveBeenCalledWith("save_year_review", { png: "iVBORw0KGgo=" });
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "save_year_review")).toHaveLength(1);

  saving.resolve("/Users/me/Pictures/星之年鉴.png");
  expect(await within(dialog).findByText("已保存到 /Users/me/Pictures/星之年鉴.png")).toBeVisible();
  expect(save).toBeEnabled();
});

it("stays quiet when the save dialog is cancelled", async () => {
  reply({ get_year_review: [async () => ready], save_year_review: [async () => null] });
  const { user, dialog } = await openDialog();
  const save = await within(dialog).findByRole("button", { name: "保存图片" });
  await waitFor(() => expect(save).toBeEnabled());
  await user.click(save);
  await waitFor(() => expect(save).toBeEnabled());
  expect(within(dialog).queryByText(/已保存到/)).not.toBeInTheDocument();
  expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
});

it("shows why saving failed and saves on retry", async () => {
  reply({ get_year_review: [async () => ready], save_year_review: [async () => { throw new Error("磁盘空间不足"); }, async () => "/tmp/星之年鉴.png"] });
  const { user, dialog } = await openDialog();
  const save = await within(dialog).findByRole("button", { name: "保存图片" });
  await waitFor(() => expect(save).toBeEnabled());
  await user.click(save);
  expect(await within(dialog).findByRole("alert")).toHaveTextContent("磁盘空间不足");
  await user.click(within(dialog).getByRole("button", { name: "重试" }));
  expect(await within(dialog).findByText("已保存到 /tmp/星之年鉴.png")).toBeVisible();
  expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
});

it("lets the drawing error be retried without asking the backend again", async () => {
  vi.mocked(drawYearReview).mockRejectedValueOnce(new Error("立绘解码失败"));
  reply({ get_year_review: [async () => ready] });
  const { user, dialog } = await openDialog();
  expect(await within(dialog).findByRole("alert")).toHaveTextContent("立绘解码失败");
  expect(within(dialog).getByRole("button", { name: "保存图片" })).toBeDisabled();
  await user.click(within(dialog).getByRole("button", { name: "重试" }));
  await waitFor(() => expect(within(dialog).getByRole("button", { name: "保存图片" })).toBeEnabled());
  expect(drawYearReview).toHaveBeenCalledTimes(2);
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("ignores a late reply after the dialog is closed", async () => {
  const pending = deferred<YearReviewResult>();
  reply({ get_year_review: [() => pending.promise] });
  const { user } = await openDialog();
  await user.click(screen.getByRole("button", { name: "关闭星之年鉴" }));
  expect(screen.queryByRole("dialog", { name: "星之年鉴" })).not.toBeInTheDocument();
  pending.resolve(ready);
  await new Promise(resolve => setTimeout(resolve, 0));
  expect(drawYearReview).not.toHaveBeenCalled();
});

it("offers the year review next to the local badge only once an account is synced", async () => {
  vi.mocked(listen).mockResolvedValue(() => {});
  let workspace = structuredClone(idle);
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "get_chaldea_workspace") return structuredClone(workspace);
    throw new Error(`Unexpected command: ${command}`);
  });
  const view = renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  await screen.findByText("尚未同步账号");
  expect(screen.queryByRole("button", { name: "星之年鉴" })).not.toBeInTheDocument();
  view.unmount();

  workspace = { ...idle, snapshot };
  renderWithTheme(<ChaldeaSyncPage onBack={vi.fn()} />);
  const entry = await screen.findByRole("button", { name: "星之年鉴" });
  expect(entry.parentElement).toContainElement(screen.getByText("仅保存在本机"));
  expect(vi.mocked(invoke).mock.calls.every(([command]) => command === "get_chaldea_workspace")).toBe(true);
});
