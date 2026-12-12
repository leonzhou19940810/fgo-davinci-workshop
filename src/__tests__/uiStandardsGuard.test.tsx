import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { InlineError } from "../components/common/InlineError";
import { renderWithTheme } from "../test/renderWithTheme";
import { formatInvokeError } from "../utils/formatInvokeError";

const featureSources = import.meta.glob("../features/**/*.tsx", {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

describe("UI standards guard", () => {
  it("keeps feature components free of raw HTML <input> elements (use Radix TextField/Checkbox/Switch)", () => {
    const productionFiles = Object.entries(featureSources).filter(
      ([filePath]) => !filePath.includes("/__tests__/"),
    );
    expect(productionFiles.length).toBeGreaterThan(20);
    const violations = productionFiles
      .filter(([, content]) => /<input\b/.test(content))
      .map(([filePath]) => filePath);
    expect(violations).toEqual([]);
  });
});

describe("formatInvokeError & InlineError", () => {
  it("normalizes Error prefixes and empty inputs cleanly", () => {
    expect(formatInvokeError(new Error("设备未连接"))).toBe("设备未连接");
    expect(formatInvokeError("Error: 截图读取失败")).toBe("截图读取失败");
    expect(formatInvokeError({ message: "Error: 权限不足" })).toBe("权限不足");
    expect(formatInvokeError("", "兜底错误")).toBe("兜底错误");
    expect(formatInvokeError(null, "兜底错误")).toBe("兜底错误");
  });

  it("renders InlineError alert callout with optional retry button", async () => {
    const onRetry = vi.fn();
    const user = userEvent.setup();
    renderWithTheme(<InlineError message="读取失败" onRetry={onRetry} retryLabel="重新读取" />);
    expect(screen.getByRole("alert")).toHaveTextContent("读取失败");
    await user.click(screen.getByRole("button", { name: "重新读取" }));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });
});
