export function accountTime(value: number | null) {
  return value == null ? "未知" : new Date(value).toLocaleString("zh-CN", { hour12: false });
}
