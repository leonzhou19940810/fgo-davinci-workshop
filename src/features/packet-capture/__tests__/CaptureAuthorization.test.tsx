import { Theme } from "@radix-ui/themes";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { CaptureAuthorization } from "../CaptureAuthorization";

const prompt = { requestId: "req-1", serial: "emulator", message: "请复制令牌", acceptingInput: true };

it.each(["light", "dark"] as const)("keeps the key private unless explicitly revealed in %s mode", async appearance => {
  const user = userEvent.setup();
  const submit = vi.fn().mockResolvedValue(undefined);
  function Authorization() {
    const [open, setOpen] = useState(true);
    return <Theme appearance={appearance}>
      <button onClick={() => setOpen(true)}>重新打开</button>
      <CaptureAuthorization prompt={prompt} open={open} onOpenChange={setOpen} submit={submit} />
    </Theme>;
  }
  renderWithTheme(<Authorization />);
  expect(screen.getByText(/模拟器.*Ctrl\+V.*手动导入抓包/)).toBeVisible();
  const input = screen.getByLabelText("Reqable API key");
  expect(input).toHaveAttribute("type", "password");
  await user.type(input, "sample-key");
  await user.click(screen.getByRole("button", { name: "显示" }));
  expect(input).toHaveAttribute("type", "text");
  expect(input).toHaveValue("sample-key");
  await user.click(screen.getByRole("button", { name: "隐藏" }));
  expect(input).toHaveAttribute("type", "password");
  await user.click(screen.getByRole("button", { name: "显示" }));
  await user.click(screen.getByRole("button", { name: "关闭" }));
  expect(submit).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "重新打开" }));
  const reopened = screen.getByLabelText("Reqable API key");
  expect(reopened).toHaveAttribute("type", "password");
  expect(reopened).toHaveValue("");
});

it.each(["light", "dark"] as const)("preserves a manual paste during automatic verification in %s mode", async appearance => {
  const user = userEvent.setup();
  const submit = vi.fn().mockResolvedValue(undefined);
  const content = (acceptingInput: boolean) => <Theme appearance={appearance}>
    <CaptureAuthorization prompt={{ ...prompt, acceptingInput }} open onOpenChange={vi.fn()} submit={submit} />
  </Theme>;
  const { rerender } = renderWithTheme(content(false));
  const input = screen.getByLabelText("Reqable API key");
  expect(input).toHaveFocus();
  await user.paste("manual-test-key");
  expect(input).toHaveValue("manual-test-key");
  await user.keyboard("{Enter}");
  expect(submit).not.toHaveBeenCalled();
  rerender(content(true));
  expect(screen.getByLabelText("Reqable API key")).toHaveValue("manual-test-key");
  await user.click(screen.getByRole("button", { name: "验证并继续" }));
  expect(submit).toHaveBeenCalledExactlyOnceWith(prompt.requestId, "manual-test-key");
});
