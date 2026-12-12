import { useEffect, useState } from "react";
import { Badge, Button, Flex } from "@radix-ui/themes";

function formatRelativeAge(capturedAt: number, now: number): { label: string; stale: boolean } {
  const diffMs = Math.max(0, now - capturedAt);
  const minutes = Math.floor(diffMs / 60_000);
  if (minutes < 1) return { label: "采集于刚刚", stale: false };
  if (minutes < 60) return { label: `采集于 ${minutes} 分钟前`, stale: false };
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return { label: `采集于 ${hours} 小时前`, stale: false };
  const days = Math.floor(hours / 24);
  return { label: `采集于 ${days} 天前（可能偏旧）`, stale: true };
}

export function SnapshotFreshnessBadge({
  capturedAt,
  onOpenChaldea,
  now,
}: {
  capturedAt: number | null;
  onOpenChaldea?: () => void;
  now?: number;
}) {
  const [clock, setClock] = useState(() => Date.now());
  useEffect(() => {
    if (now !== undefined || capturedAt == null) return;
    const timer = window.setInterval(() => setClock(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, [now, capturedAt]);
  const currentTime = now ?? clock;

  if (capturedAt == null) {
    return (
      <Flex align="center" gap="2" className="snapshot-freshness">
        <Badge color="gray" variant="soft">未同步本地账本</Badge>
        {onOpenChaldea && (
          <Button type="button" size="1" variant="ghost" onClick={onOpenChaldea}>
            去同步
          </Button>
        )}
      </Flex>
    );
  }
  const { label, stale } = formatRelativeAge(capturedAt, currentTime);
  return (
    <Flex align="center" gap="2" className="snapshot-freshness">
      <Badge color={stale ? "amber" : "gray"} variant="soft">{label}</Badge>
      {onOpenChaldea && (
        <Button type="button" size="1" variant="ghost" onClick={onOpenChaldea}>
          {stale ? "重新同步" : "查看账本"}
        </Button>
      )}
    </Flex>
  );
}
