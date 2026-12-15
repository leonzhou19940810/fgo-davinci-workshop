import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { checkApplicationUpdate, UPDATE_CHECK_CANCELLED } from "../applicationUpdate";

vi.unmock("@tauri-apps/api/core");

afterEach(clearMocks);

const releaseUrl = "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/tag/v2.0.0";

async function expectUpdate() {
  const update = await checkApplicationUpdate();
  if (!update || update === UPDATE_CHECK_CANCELLED) throw new Error("Expected an available update");
  return update;
}

describe("checkApplicationUpdate", () => {
  it("defaults to manual checks and passes an explicit automatic check through IPC", async () => {
    const ipc = vi.fn(() => ({ status: "upToDate" }));
    mockIPC(ipc);
    await checkApplicationUpdate();
    await checkApplicationUpdate(false);
    await checkApplicationUpdate(true);
    expect(ipc.mock.calls).toEqual([
      ["check_application_update", { manual: true }],
      ["check_application_update", { manual: false }],
      ["check_application_update", { manual: true }],
    ]);
  });

  it("exposes no download or install methods and closes without IPC for GitHub releases", async () => {
    const ipc = vi.fn(() => ({
      status: "update", rid: null, canInstall: false, source: "github", releaseUrl,
      currentVersion: "1.0.0", version: "2.0.0", body: "- 修复启动", rawJson: {},
    }));
    mockIPC(ipc);
    const update = await expectUpdate();
    expect(update).toMatchObject({ canInstall: false, source: "github", releaseUrl, body: "- 修复启动" });
    expect(update).not.toHaveProperty("status");
    expect(update.install).toBeUndefined();
    expect(update.download).toBeUndefined();
    await update.close();
    expect(ipc).toHaveBeenCalledOnce();
  });

  it("releases both the downloaded bytes and the native update when replaced", async () => {
    const ipc = vi.fn((cmd: string) => {
      if (cmd === "check_application_update") return {
        status: "update", rid: 42, canInstall: true, source: "updater", releaseUrl,
        currentVersion: "1.0.0", version: "2.0.0", rawJson: {},
      };
      if (cmd === "plugin:updater|download") return 43;
    });
    mockIPC(ipc);
    const update = await expectUpdate();
    await update.download?.();
    await update.close();
    expect(ipc).toHaveBeenCalledWith("plugin:resources|close", { rid: 43 });
    expect(ipc).toHaveBeenCalledWith("plugin:resources|close", { rid: 42 });
  });

  it("reuses the verified download resource if the installer fails to launch", async () => {
    const ipc = vi.fn((command: string) => {
      switch (command) {
        case "check_application_update":
          return {
            status: "update", rid: 42, canInstall: true, source: "updater", releaseUrl,
            currentVersion: "1.0.0",
            version: "2.0.0",
            rawJson: { version: "2.0.0", notes: "### 修复\n\n- 修复启动问题。" },
          };
        case "plugin:updater|download":
          return 43;
        case "plugin:updater|install":
          throw new Error("安装器启动失败");
        default:
          throw new Error(`Unexpected IPC command: ${command}`);
      }
    });
    mockIPC(ipc);

    const update = await expectUpdate();
    expect(update.version).toBe("2.0.0");
    expect(update.body).toBe("### 修复\n\n- 修复启动问题。");
    if (!update.download || !update.install) throw new Error("Expected an installable update");
    await update.download();
    await expect(update.install()).rejects.toThrow("安装器启动失败");
    await expect(update.install()).rejects.toThrow("安装器启动失败");

    expect(ipc.mock.calls.map(([command]) => command)).toEqual([
      "check_application_update",
      "plugin:updater|download",
      "plugin:updater|install",
      "plugin:updater|install",
    ]);
    expect(ipc).toHaveBeenNthCalledWith(2, "plugin:updater|download", expect.objectContaining({ rid: 42 }));
    expect(ipc).toHaveBeenNthCalledWith(3, "plugin:updater|install", { updateRid: 42, bytesRid: 43 });
    expect(ipc).toHaveBeenNthCalledWith(4, "plugin:updater|install", { updateRid: 42, bytesRid: 43 });
  });

  it("shows the backend's combined notes when the feed also has target-only notes", async () => {
    const body = "v2.0.0\n\n目标版本\n\nv1.5.0\n\n中间版本";
    mockIPC(() => ({
      status: "update", rid: 42, canInstall: true, source: "updater", releaseUrl,
      currentVersion: "1.0.0",
      version: "2.0.0",
      body,
      rawJson: { notes: "目标版本" },
    }));

    expect((await expectUpdate()).body).toBe(body);
  });

  it("returns null when the native updater finds no new release", async () => {
    mockIPC(() => ({ status: "upToDate" }));

    await expect(checkApplicationUpdate()).resolves.toBeNull();
  });

  it("keeps a cancelled automatic check distinct from a confirmed up-to-date result", async () => {
    mockIPC(() => ({ status: "cancelled" }));
    await expect(checkApplicationUpdate(false)).resolves.toBe(UPDATE_CHECK_CANCELLED);
  });
});
