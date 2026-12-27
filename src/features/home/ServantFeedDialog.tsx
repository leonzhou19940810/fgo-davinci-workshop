import { useRef, useState } from "react";
import { Box, Button, Dialog, Flex, Spinner, Switch, Text, TextField } from "@radix-ui/themes";
import { InlineError } from "../../components/common/InlineError";
import { invoke } from "../../tauri";
import type { EmberTarget } from "../../types/emberWorkflow";
import type { InventoryEnhanceSettings as Policy } from "../../types/project";
import type { EmberNeed, ServantFeed } from "../../types/servantFeed";
import { formatInvokeError } from "../../utils/formatInvokeError";
import { EnhanceQueue } from "../battle/InventoryEnhanceSettings";
import { captureError } from "../battle/inventoryEnhanceTarget";

const HIGHEST_LEVEL = 120;

function needText(stars: string, need: EmberNeed) {
  return `${stars} 约 ${need.cards.toLocaleString()} 张（${need.batches.toLocaleString()} 批，${need.qp.toLocaleString()} QP）`;
}

export function ServantFeedDialog({ open, onOpenChange, feed, onFeed, loadError, onOpenPage }: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  feed: ServantFeed | null;
  onFeed: (feed: ServantFeed) => void;
  loadError: string;
  onOpenPage: () => Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  // Leaving a limit restores its old value when the new one is not valid. The
  // same click may already be on 开始强化, which would run with that old value.
  const rejected = useRef(false);
  const running = feed?.stage === "running";
  const needsCheck = feed?.stage === "needsCheck";

  async function act(work: () => Promise<ServantFeed | void>) {
    setBusy(true); setError(""); setNote("");
    try {
      const next = await work();
      if (next) { rejected.current = false; onFeed(next); }
    } finally { setBusy(false); }
  }
  const report = (e: unknown) => setError(formatInvokeError(e));
  const save = (policy: Policy, goal = feed?.goal ?? HIGHEST_LEVEL, useGrails = feed?.useGrails ?? false) =>
    invoke<ServantFeed>("update_cn_servant_feed", { policy, goal, useGrails });
  const locked = busy || running || needsCheck;
  function reject(message: string) {
    rejected.current = true;
    setError(message + "，已恢复原来的数值");
  }
  const capped = feed && !feed.useGrails ? feed.policy.targets.filter(t => t.cap < feed.goal) : [];

  async function capture(pick?: () => Promise<EmberTarget | null>) {
    if (!feed) return;
    await act(async () => {
      const target = await (pick ? pick() : invoke<EmberTarget>("capture_cn_ember_target"));
      if (!target) return;
      const problem = captureError(feed.policy.targets, target);
      if (problem) throw new Error(problem);
      return save({ ...feed.policy, targets: [...feed.policy.targets, target] });
    });
  }

  return <Dialog.Root open={open} onOpenChange={next => { rejected.current = false; setError(""); setNote(""); onOpenChange(next); }}>
    <Dialog.Content maxWidth="520px">
      <Dialog.Title mb="1">从者强化</Dialog.Title>
      <Dialog.Description size="2" color="gray" mb="3">
        按名单顺序自动喂种火，到目标等级就换下一名。不会灵基再临，喂完停在强化页。
      </Dialog.Description>
      {feed && <Text as="label" size="2">
        目标等级
        <TextField.Root key={feed.goal} size="2" aria-label="目标等级" type="number" style={{ width: 120 }}
          min={2} max={HIGHEST_LEVEL} step={1} defaultValue={feed.goal} disabled={locked}
          onKeyDown={event => { if (event.key === "Enter") event.currentTarget.blur(); }}
          onBlur={event => {
            const value = event.currentTarget.valueAsNumber;
            event.currentTarget.value = String(feed.goal);
            if (!Number.isInteger(value) || value < 2 || value > HIGHEST_LEVEL) {
              reject(`目标等级需在 2 到 ${HIGHEST_LEVEL} 之间`);
            } else if (value !== feed.goal) {
              void act(() => save(feed.policy, value)).catch(report);
            }
          }} />
      </Text>}
      {feed && <EnhanceQueue policy={feed.policy} disabled={locked}
        limits={["minQpReserve"]}
        onChange={(_, change) => void act(() => save({ ...feed.policy, ...change(feed.policy) })).catch(report)}
        onCapture={capture} onError={reject} />}
      {feed && <Box mt="3">
        <Text as="label" size="2"><Flex align="center" gap="2">
          <Switch checked={feed.useGrails} disabled={locked}
            onCheckedChange={useGrails => void act(() => save(feed.policy, feed.goal, useGrails)).catch(report)} />
          到等级上限时自动用圣杯
        </Flex></Text>
        <Text as="p" size="1" color="gray" mt="1" mb="0">
          只在还有种火可喂时使用，需已完成最终再临。100 级以上每次另需 30 枚从者币。
        </Text>
      </Box>}
      {feed?.useGrails && feed.grailNeeds && !running && !needsCheck && <Text as="p" size="2" color="amber" mt="3" mb="0">
        到目标等级最多用 {feed.grailNeeds.grails} 个圣杯、{feed.grailNeeds.coins.toLocaleString()} 枚从者币、{feed.grailNeeds.qp.toLocaleString()} QP，用了收不回来。
      </Text>}
      {feed?.needs && !running && !needsCheck && <Text as="p" size="2" mt="3" mb="0">
        还需要：{!feed.policy.preserveFiveStar && <>全用 {needText("5★", feed.needs.fiveStar)}，</>}
        全用 {needText("4★", feed.needs.fourStar)}。按同职阶或 ALL 种火、不计大成功估算。
      </Text>}
      {capped.length > 0 && !running && !needsCheck && <Text as="p" size="2" color="gray" mt="2" mb="0">
        {capped.map(t => `${t.servant} 会先停在当前上限 Lv.${t.cap}`).join("，")}。
      </Text>}
      {feed?.needs && !running && !needsCheck && <Text as="p" size="2" color="gray" mt="2" mb="0">
        开始后不再逐批确认，到目标、种火用完或 QP 到保留线时停下。
      </Text>}
      {feed?.message && <Flex role="status" align="center" gap="2" mt="3">
        {running && <Spinner />}
        <Text size="2" color={needsCheck || feed.stage === "failed" ? "amber" : undefined}>{feed.message}</Text>
      </Flex>}
      {note && <Text as="p" size="2" mt="3" mb="0">{note}</Text>}
      <InlineError message={error || loadError || null} />
      <Flex mt="4" justify="end" gap="3" wrap="wrap">
        <Dialog.Close><Button variant="soft" color="gray">关闭</Button></Dialog.Close>
        {!running && <Button variant="soft" disabled={busy}
          onClick={() => void act(async () => {
            await onOpenPage();
            setNote("已打开游戏里的从者强化页");
          }).catch(report)}>打开游戏强化页</Button>}
        {needsCheck && <Button disabled={busy}
          onClick={() => void act(() => invoke<ServantFeed>("acknowledge_cn_servant_feed")).catch(report)}>
          已在游戏里核对</Button>}
        {running && <Button color="amber"
          onClick={() => void invoke<ServantFeed>("stop_cn_servant_feed").then(onFeed).catch(report)}>停止</Button>}
        {feed && !running && !needsCheck && <Button disabled={busy || feed.policy.targets.length === 0}
          onClick={() => {
            if (rejected.current) { rejected.current = false; return; }
            void act(() => invoke<ServantFeed>("start_cn_servant_feed")).catch(report);
          }}>
          开始强化</Button>}
      </Flex>
    </Dialog.Content>
  </Dialog.Root>;
}
