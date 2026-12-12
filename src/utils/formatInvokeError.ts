export function formatInvokeError(error: unknown, fallback = "操作失败，请重试"): string {
  if (error == null) return fallback;
  let raw: string;
  if (typeof error === "string") {
    raw = error;
  } else if (error instanceof Error) {
    raw = error.message;
  } else if (
    typeof error === "object" &&
    "message" in error &&
    typeof (error as { message: unknown }).message === "string"
  ) {
    raw = (error as { message: string }).message;
  } else {
    raw = String(error);
  }
  const cleaned = raw.trim().replace(/^Error:\s*/i, "");
  return cleaned || fallback;
}
