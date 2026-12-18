import { Theme } from "@radix-ui/themes";
import { fireEvent, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { ManualCaptureImportDialog } from "../ManualCaptureImportDialog";
import { snapshot } from "../../chaldea/__tests__/fixtures";

const imported = { status: "imported", recordId: "id", capturedAt: 123, snapshot, warnings: [], message: "导入完成" };
const needsConfirmation = { ...imported, status: "needsConfirmation", confirmationToken: "record:1:Cn", snapshot: null, capturedAt: null, message: "抓包缺少采集时间" };
const original = vi.mocked(invoke).getMockImplementation()!;

describe("手动导入抓包", () => {
  afterEach(() => { vi.mocked(invoke).mockReset().mockImplementation(original); });
  it.each(["login.har", "toplogin.php"])("chooses %s and forwards the saved snapshot without an ADB request", async filename => {
    const path = `C:\\抓包\\${filename}`;
    const user = userEvent.setup();
    const onImported = vi.fn(), onClose = vi.fn();
    vi.mocked(invoke).mockReset().mockResolvedValueOnce(path).mockResolvedValueOnce(imported);
    renderWithTheme(<ManualCaptureImportDialog onClose={onClose} onImported={onImported} />);
    expect(screen.getByText("仅本地解析业务字段，不上传、不保存登录凭据")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "选择文件 (.json / .har / .txt / .php)" }));
    expect(await screen.findByText(filename)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "导入抓包" }));
    expect(vi.mocked(invoke).mock.calls).toEqual([["pick_manual_capture_file"], ["import_manual_capture_file", { path, expectedConfirmationToken: null }]]);
    expect(onImported).toHaveBeenCalledWith(imported);
    expect(onClose).toHaveBeenCalledOnce();
  });

  it.each(["light", "dark"] as const)("resets consent after editing pasted text in %s mode", async appearance => {
    const onImported = vi.fn();
    const user = userEvent.setup();
    vi.mocked(invoke).mockReset().mockResolvedValueOnce(needsConfirmation).mockResolvedValueOnce(needsConfirmation).mockResolvedValueOnce(imported);
    renderWithTheme(<Theme appearance={appearance}><ManualCaptureImportDialog onClose={vi.fn()} onImported={onImported} /></Theme>);
    await user.click(screen.getByRole("radio", { name: "粘贴响应文本" }));
    const input = screen.getByLabelText("登录响应文本");
    fireEvent.change(input, { target: { value: "first" } });
    await user.click(screen.getByRole("button", { name: "导入抓包" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("缺少采集时间");
    expect(onImported).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { value: "second" } });
    expect(screen.queryByRole("button", { name: "确认覆盖导入" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "导入抓包" }));
    expect(invoke).toHaveBeenLastCalledWith("import_manual_capture_text", { text: "second", expectedConfirmationToken: null });
    await user.click(await screen.findByRole("button", { name: "确认覆盖导入" }));
    expect(invoke).toHaveBeenLastCalledWith("import_manual_capture_text", { text: "second", expectedConfirmationToken: "record:1:Cn" });
    expect(onImported).toHaveBeenCalledOnce();
  });

  it.each(["导入内容超过 64 MB", "导入文件属于日服", "绑定另一位御主", "这份抓包早于已保存资料"])("keeps the dialog open on %s", async message => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    vi.mocked(invoke).mockRejectedValueOnce(message);
    renderWithTheme(<ManualCaptureImportDialog onClose={onClose} onImported={vi.fn()} />);
    await user.click(screen.getByRole("radio", { name: "粘贴响应文本" }));
    fireEvent.change(screen.getByLabelText("登录响应文本"), { target: { value: "{}" } });
    await user.click(screen.getByRole("button", { name: "导入抓包" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(message);
    expect(onClose).not.toHaveBeenCalled();
  });
});

it("requires the replacement file's new confirmation token before accepting a save", async () => {
  const user = userEvent.setup();
  const onImported = vi.fn();
  vi.mocked(invoke).mockReset().mockResolvedValueOnce("capture.json")
    .mockResolvedValueOnce(needsConfirmation)
    .mockResolvedValueOnce({ ...needsConfirmation, confirmationToken: "changed:2:Cn", message: "抓包已变化" })
    .mockResolvedValueOnce(imported);
  renderWithTheme(<ManualCaptureImportDialog onClose={vi.fn()} onImported={onImported} />);
  await user.click(screen.getByRole("button", { name: /选择文件/ }));
  await user.click(screen.getByRole("button", { name: "导入抓包" }));
  await user.click(await screen.findByRole("button", { name: "确认覆盖导入" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("抓包已变化");
  expect(invoke).toHaveBeenLastCalledWith("import_manual_capture_file", { path: "capture.json", expectedConfirmationToken: "record:1:Cn" });
  expect(onImported).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "确认覆盖导入" }));
  expect(invoke).toHaveBeenLastCalledWith("import_manual_capture_file", { path: "capture.json", expectedConfirmationToken: "changed:2:Cn" });
  expect(onImported).toHaveBeenCalledOnce();
  vi.mocked(invoke).mockReset().mockImplementation(original);
});
