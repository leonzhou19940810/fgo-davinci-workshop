import { useCallback, useEffect, useState } from "react";
import { BellIcon, ExternalLinkIcon, UpdateIcon } from "@radix-ui/react-icons";
import { Badge, Button, Flex, Heading, IconButton, Popover, Text } from "@radix-ui/themes";
import { invoke, openExternalUrl } from "../../tauri";
import type { ImportantNotice, NoticeFeed } from "../../types/apNotices";

const publisherPage = "https://game.bilibili.com/fgo/news.html";

export function ApNoticePopover() {
  const [open, setOpen] = useState(false);
  const [feed, setFeed] = useState<NoticeFeed>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const load = useCallback(async (refresh: boolean) => {
    setBusy(true);
    setError("");
    try { setFeed(await invoke<NoticeFeed>("get_cn_ap_notices", { refresh })); }
    catch { setError("暂时无法更新公告，保留上次结果"); }
    finally { setBusy(false); }
  }, []);
  useEffect(() => {
    if (!open) return;
    const timer = window.setInterval(() => void load(false), feed?.loading ? 1_500 : 15_000);
    return () => window.clearInterval(timer);
  }, [open, feed?.loading, load]);
  function visit(url: string) {
    void openExternalUrl(url).catch(() => setError("无法打开国服公告页面"));
  }
  function renderItem(item: ImportantNotice) {
    return <article key={item.key}>
      <Flex align="center" justify="between" gap="2">
        <Badge variant="soft">{item.label}</Badge>
        <Button variant="ghost" size="1" title={item.title} aria-label={`查看原文：${item.title}`} onClick={() => visit(publisherPage + "#!news/0/1/" + item.id)}>原文 <ExternalLinkIcon /></Button>
      </Flex>
      <Text as="p" weight="medium" className="notice-scope">{item.scope}</Text>
      <Text as="p" size="1" color="gray" className="notice-period">{item.period ?? "时段未确认，请核对原文"}{item.permanent ? " · 常驻" : ""}</Text>
      {item.status === "maintenance" && <Text as="p" size="1" color="amber">维护结束后生效，以游戏开放为准</Text>}
      {item.details.length > 0 && <details className="notice-conditions"><summary>适用条件</summary>{item.details.map((detail, i) => <p key={i}>{detail}</p>)}</details>}
    </article>;
  }
  const active = feed?.items.filter(item => item.status === "active") ?? [];
  const scheduled = feed?.items.filter(item => item.status === "upcoming" || item.status === "maintenance") ?? [];
  const unverified = feed?.items.filter(item => item.status === "unverified") ?? [];
  return <Popover.Root open={open} onOpenChange={value => {
    setOpen(value);
    if (value) void load(false);
  }}>
    <Popover.Trigger><Button size="2" variant="ghost" className="ap-notice-trigger"><BellIcon />重要公告</Button></Popover.Trigger>
    <Popover.Content className="ap-notice-panel" align="start" collisionPadding={16} sideOffset={10}>
      <header className="ap-notice-header">
      <Flex justify="between" align="center">
        <Heading size="3">国服重要公告</Heading>
        <IconButton size="1" variant="ghost" aria-label="刷新公告" disabled={busy || feed?.loading} onClick={() => void load(true)}><UpdateIcon /></IconButton>
      </Flex>
      <Text as="p" size="1" color="gray">AP 优惠 · 强化经验 · 成功率加成</Text>
      <Text as="p" role="status" size="1" color="gray">{error || feed?.message || (feed?.loading ? `正在回溯历史公告 · 已检查 ${feed.scannedArticles} 篇` : busy && !feed ? "正在读取公告…" : `已检查 ${feed?.scannedArticles ?? 0} 篇${feed?.historyComplete ? " · 历史检索完成" : ""}`)}</Text>
      {feed?.checkedAt != null && <Text as="p" size="1" color="gray">上次更新 {new Date(feed.checkedAt).toLocaleString("zh-CN", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false })} · 软件开着时每天自动更新</Text>}
      </header>
      <div className="ap-notice-body">
      {active.map(renderItem)}
      {scheduled.length > 0 && <section className="notice-group"><Heading size="2">即将生效</Heading>{scheduled.map(renderItem)}</section>}
      {unverified.length > 0 && <details className="notice-group"><summary>时段待核对 · {unverified.length} 项</summary>{unverified.map(renderItem)}</details>}
      {!active.length && !scheduled.length && !busy && !feed?.loading && !error && !feed?.incomplete && <p>已读取的公告中暂无生效中的优惠。</p>}
      </div>
      <footer>
        <Text as="span" size="1" color="gray">官方公告 · 具体条件以原文为准</Text>
        <Button size="1" variant="ghost" onClick={() => visit(publisherPage)}>公告列表</Button>
      </footer>
    </Popover.Content>
  </Popover.Root>;
}
