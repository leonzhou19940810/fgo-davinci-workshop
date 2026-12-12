import type { CaptureRecord } from "../../../../types/packetCapture";

export function record(id: string, capturedAt = Date.UTC(2026, 9, 26, 12), body = "raw%3D+response") : CaptureRecord {
  return {
    entry: { id, capturedAt, serial: "device" },
    response: { captureId: id, capturedAt, recordId: 42, url: "https://example.test/?_key=toplogin", statusCode: 200,
      byteLength: body.length, format: "原始响应", body, items: [{ itemId: 100, name: "黄金果实", quantity: 1234 }] },
  };
}
