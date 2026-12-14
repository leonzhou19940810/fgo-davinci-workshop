import { preview } from "./bondCalculator";
import type { DeviceResolutionStatus } from "../types/deviceResolution";
import type { CaptureHistoryState, PacketCaptureWorkspace } from "../types/packetCapture";
import type { InvokeArgs } from "./shared";
import { devState } from "./state";

// Explicit browser preview only; native runtime and asset checks are unchanged.

function deviceResolutionStatus(): DeviceResolutionStatus {
  if (!devState.selectedAdbSerial) throw new Error("请先在右下角选择 ADB 设备");
  const physicalSize = { width: 1440, height: 2560 };
  const overrideSize = devState.deviceResolutionOverridden ? { width: 720, height: 1280 } : null;
  return { serial: devState.selectedAdbSerial, displayId: 0, physicalSize, overrideSize, effectiveSize: overrideSize ?? physicalSize };
}

export async function invokeDevicesMock<T>(cmd: string, args: InvokeArgs): Promise<T> {
  switch (cmd) {
    case "get_window_chrome":
      return { customTitlebar: true, maximized: false, title: "达·芬奇工房", version: "预览" } as T;
    case "window_chrome_action":
      return undefined as T;
    case "check_adb":
      return { connected: devState.selectedAdbSerial != null, deviceName: devState.selectedAdbSerial } as T;
    case "get_packet_capture_authorization":
      return null as T;
    case "submit_packet_capture_api_key":
      return undefined as T;
    case "get_packet_capture_apps":
    case "select_packet_capture_app":
    case "install_capture_certificate":
    case "configure_packet_capture":
    case "setup_packet_capture":
    case "stop_packet_capture":
    case "start_packet_capture":
      throw new Error("请在达·芬奇工房桌面端连接设备后执行此操作");
    case "get_packet_capture_workspace":
      return { capture: { phase: "idle", serial: null, message: "", warnings: [], retryAfterMs: 1000 }, history: preview.history } satisfies PacketCaptureWorkspace as T;
    case "select_packet_capture_record":
      if (args.recordId !== preview.history.defaultRecordId) throw new Error("抓包记录不存在");
      return { entry: preview.history.records[0], sourcePackage: "manual-import", response: { body: "模拟业务字段", items: [] } } as T;
    case "delete_packet_capture_record":
      preview.history = { records: [], defaultRecordId: null };
      return preview.history satisfies CaptureHistoryState as T;
    case "copy_packet_capture_response":
      throw new Error("暂无可复制的抓包结果");
    case "get_device_resolution":
      return deviceResolutionStatus() as T;
    case "reset_device_resolution": {
      if (args.serial !== devState.selectedAdbSerial) throw new Error("所选 ADB 设备已变化，请刷新后重试");
      const before = deviceResolutionStatus();
      devState.deviceResolutionOverridden = false;
      return { before, after: deviceResolutionStatus(), verified: true, message: "已恢复设备默认分辨率" } as T;
    }
    case "get_selected_adb_device":
      return devState.selectedAdbSerial as T;
    case "refresh_adb_devices_with_previews":
      if (devState.selectedAdbSerial == null && devState.connectedAdbSerials.has(devState.defaultAdbSerial)) {
        devState.selectedAdbSerial = devState.defaultAdbSerial;
      }
      return Array.from(devState.connectedAdbSerials, (serial) => ({
        serial,
        description: serial === devState.defaultAdbSerial ? "product:bluestacks model:dev" : "",
        previewPath: "/tmp/mash-dev-adb-preview.png",
        selected: devState.selectedAdbSerial === serial,
      })) as T;
    case "select_adb_device":
      devState.selectedAdbSerial = String(args.serial);
      return { connected: true, deviceName: devState.selectedAdbSerial } as T;
    case "connect_adb_device": {
      const host = String(args.host).trim();
      const portText = String(args.port).trim();
      const port = Number(portText);
      if (!/^\+?[0-9]+$/.test(portText) || port < 1 || port > 65535) {
        throw new Error("请输入 1-65535 之间的端口号");
      }

      const address = host.startsWith("[") && host.endsWith("]") ? host.slice(1, -1) : host;
      const invalidHost = "请输入设备的 IP 地址或主机名，端口号请单独填写";
      if (!address || /[[\]/\\@?#\p{White_Space}\p{Cc}]/u.test(address)) {
        throw new Error(invalidHost);
      }
      const isIpv6 = address.includes(":");
      if (isIpv6) {
        const [ip] = address.split("%", 1);
        if (!URL.canParse(`http://[${ip}]/`)) throw new Error(invalidHost);
      } else if (host !== address) {
        throw new Error(invalidHost);
      }
      const serial = `${isIpv6 ? `[${address}]` : address}:${port}`;
      devState.connectedAdbSerials.add(serial);
      return serial as T;
    }
    case "reset_adb_connection": {
      if (devState.selectedAdbSerial == null) throw new Error("请先在状态栏选择或连接 ADB 设备");
      const serial = devState.selectedAdbSerial;
      const ok = devState.connectedAdbSerials.has(serial);
      return {
        serial,
        ok,
        message: ok
          ? `ADB 连接已恢复：${serial}`
          : `ADB 连接未恢复：${serial}。请检查设备连接后重试，或重新选择设备`,
      } as T;
    }
    case "get_use_bluestack":
      return false as T;
    case "set_use_bluestack":
      return null as T;
    default: throw new Error(`开发模式暂未模拟 Tauri 命令：${cmd}`);
  }
}
