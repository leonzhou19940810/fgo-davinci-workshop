import { Button, Flex, Text } from "@radix-ui/themes";
import type { AccountResourceCounts } from "../../types/accountResources";

function time(value: number | null) {
  return value == null ? "时间未知" : new Date(value).toLocaleString("zh-CN", { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false });
}

export function AccountResourceSnapshot({ snapshot, loading, error, refresh }: {
  snapshot: AccountResourceCounts | null;
  loading: boolean;
  error: string;
  refresh: () => void;
}) {
  let message = "尚未同步账号，余量未知";
  if (loading) message = "读取账号库存…";
  else if (error) message = "库存读取失败，余量未知";
  else if (snapshot?.status === "serverMismatch") message = "当前服务器无匹配账号快照，余量未知";
  else if (snapshot?.status === "available") {
    message = snapshot.itemsCapturedAt === snapshot.masterCapturedAt
      ? `账号快照 · ${time(snapshot.itemsCapturedAt)} · 非实时余额`
      : `道具快照 ${time(snapshot.itemsCapturedAt)} · 账号快照 ${time(snapshot.masterCapturedAt)} · 非实时余额`;
  }
  return <Flex gap="2" align="center" wrap="wrap" className="account-resource-snapshot">
    <Text size="1" color="gray" role={error ? "alert" : undefined}>{message}</Text>
    <Button size="1" variant="ghost" color="gray" disabled={loading} onClick={refresh} aria-label="重新读取账号库存">{error ? "重试" : "刷新"}</Button>
  </Flex>;
}
