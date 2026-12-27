import { useEffect, useRef, useState } from "react";
import { ArrowDownIcon, ArrowUpIcon, Cross2Icon, MagnifyingGlassIcon } from "@radix-ui/react-icons";
import { Box, Button, Dialog, Flex, Spinner, Switch, Text, TextField } from "@radix-ui/themes";
import { emit, invoke } from "../../tauri";
import type { EmberTarget, EnhancementChoices } from "../../types/emberWorkflow";
import type { InventoryEnhanceSettings as Policy } from "../../types/project";

type Limit = "maxBatches" | "maxTriggers" | "minQpReserve";
type Props = {
  policy: Policy;
  disabled: boolean;
  onChange: (key: keyof Policy, change: (current: Policy) => Partial<Policy>) => void;
  onCapture: (pick?: () => Promise<EmberTarget | null>) => Promise<void>;
  onError: (message: string) => void;
};

function EnhancementPicker({ disabled, onCapture }: Pick<Props, "disabled" | "onCapture">) {
  const [open, setOpen] = useState(false);
  const [data, setData] = useState<EnhancementChoices | null>(null);
  const [search, setSearch] = useState("");
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);
  const pending = useRef<AbortController | null>(null);

  useEffect(() => {
    if (!open) return;
    let live = true;
    void invoke<EnhancementChoices>("list_cn_enhancement_choices")
      .then(value => { if (live) setData(value); })
      .catch(e => { if (live) setError(String(e)); });
    return () => {
      live = false;
      pending.current?.abort();
    };
  }, [open]);

  async function pick(instanceId: string) {
    if (disabled || pending.current) return;
    const control = new AbortController();
    pending.current = control;
    control.signal.addEventListener("abort", () => {
      void emit("cancel-cn-ember-pick").catch(e => setError(String(e)));
    }, { once: true });
    setError("");
    setChecking(true);
    try {
      await onCapture(async () => {
        const target = await invoke<EmberTarget>("pick_cn_ember_target", { instanceId });
        pending.current = null;
        setChecking(false);
        return control.signal.aborted ? null : target;
      });
      setOpen(false);
    } catch (e) {
      if (!control.signal.aborted) setError(e instanceof Error ? e.message : String(e));
    } finally {
      pending.current = null;
      setChecking(false);
    }
  }

  const choices = data?.choices.filter(card => card.name.toLowerCase().includes(search.trim().toLowerCase()));
  return <Dialog.Root open={open} onOpenChange={next => {
    if (next) { setData(null); setSearch(""); setError(""); }
    else pending.current?.abort();
    setOpen(next);
  }}>
    <Dialog.Trigger><Button size="2" variant="soft" disabled={disabled}>从我的从者里选</Button></Dialog.Trigger>
    <Dialog.Content maxWidth="480px">
      <Dialog.Title mb="1">从我的从者里选</Dialog.Title>
      <Dialog.Description size="2" color="gray" mb="3">
        {data?.snapshotCapturedAt != null
          ? "上次同步 " + new Date(data.snapshotCapturedAt).toLocaleString("zh-CN")
          : data?.reason ?? (error ? "未能读取从者列表。" : "正在读取从者列表…")}
      </Dialog.Description>
      {!!data?.choices.length && <>
        <TextField.Root aria-label="搜索从者名字" placeholder="搜索从者名字" value={search} autoFocus
          onChange={e => setSearch(e.target.value)} disabled={checking}>
          <TextField.Slot><MagnifyingGlassIcon /></TextField.Slot>
        </TextField.Root>
        <Flex direction="column" gap="1" mt="3" maxHeight="45vh" overflowY="auto">
          {choices?.map(card => <Button key={card.instanceId} variant="surface" color="gray"
            disabled={disabled || checking} onClick={() => void pick(card.instanceId)}
            style={{ height: "auto", padding: "var(--space-2) var(--space-3)", whiteSpace: "normal" }}>
            <Flex direction="column" width="100%" gap="1" align="start">
              <Flex align="baseline" justify="between" width="100%" gap="2" wrap="wrap">
                <Text weight="medium">{card.name} · {card.className}</Text>
                <Text>Lv.{card.level ?? "?"}</Text>
              </Flex>
              <Text size="1" color="gray">
                {card.locked == null ? "锁定状态未知" : card.locked ? "已锁定" : "未锁定"} · 攻击 {card.atk ?? "—"} · 生命 {card.hp ?? "—"}
              </Text>
            </Flex>
          </Button>)}
          {!choices?.length && <Text size="2" color="gray">没有找到这名从者。</Text>}
        </Flex>
      </>}
      {data && !data.choices.length && !data.reason && <Text size="2">背包里没有可选的从者。</Text>}
      {error && <Text as="p" role="alert" color="red" size="2" mt="3">{error}</Text>}
      <Flex mt="4" align="center" justify="between" gap="3">
        {checking ? <Flex role="status" align="center" gap="2"><Spinner /><Text size="2">正在游戏里核对…</Text></Flex>
          : <Text size="1" color="gray">核对时不会消耗种火或 QP。</Text>}
        <Dialog.Close><Button variant="soft" color="gray">{checking ? "取消核对" : "关闭"}</Button></Dialog.Close>
      </Flex>
    </Dialog.Content>
  </Dialog.Root>;
}

/** Queue and limits, shared with the servant enhancement on the home page. */
export function EnhanceQueue({ policy, disabled, limits, onChange, onCapture, onError }: Props & { limits: Limit[] }) {
  const { targets } = policy;
  const [captureError, setCaptureError] = useState("");
  const capture: Props["onCapture"] = pick => {
    setCaptureError("");
    return onCapture(pick);
  };
  async function record() {
    try { await capture(); }
    catch (e) { setCaptureError(e instanceof Error ? e.message : String(e)); }
  }
  function move(index: number, to: number) {
    onChange("targets", current => {
      const ordered = [...current.targets];
      if (index >= ordered.length || to >= ordered.length || to < 0) return {};
      [ordered[index], ordered[to]] = [ordered[to], ordered[index]];
      return { targets: ordered };
    });
  }
  function limit(field: Limit, label: string, min: number, max: number) {
    return <Text as="label" size="2">
      {label}
      <TextField.Root key={policy[field]} size="2" aria-label={label} type="number"
        min={min} max={max} step={1} defaultValue={policy[field]} disabled={disabled}
        onKeyDown={event => { if (event.key === "Enter") event.currentTarget.blur(); }}
        onBlur={event => {
          const value = event.currentTarget.valueAsNumber;
          event.currentTarget.value = String(policy[field]);
          if (!Number.isSafeInteger(value) || value < min || value > max) {
            onError(label + "需填写" + (min ? "正整数" : "非负整数") + "，且不能超过 " + max);
          } else if (value !== policy[field]) {
            onChange(field, () => ({ [field]: value }));
          }
        }} />
    </Text>;
  }
  return <Flex direction="column" gap="3" mt="3">
    <Flex align="center" justify="between" gap="2" wrap="wrap">
      <Text size="2" weight="medium">强化顺序（{targets.length}/5）</Text>
      <Flex gap="2" wrap="wrap">
        <Button size="2" variant="soft" disabled={disabled || targets.length >= 5} onClick={() => void record()}>
          记录当前强化页的从者
        </Button>
        <EnhancementPicker disabled={disabled || targets.length >= 5} onCapture={capture} />
      </Flex>
    </Flex>
    {captureError && <Text as="p" role="alert" color="red" size="2" m="0">{captureError}</Text>}
    {targets.map((target, index) => <Flex align="center" gap="2" wrap="wrap"
      key={target.servant + "-" + index}>
      <Text size="2">{index + 1}. {target.servant} · Lv.{target.current}/{target.cap}</Text>
      <Button size="1" variant="ghost" aria-label={"上移强化目标" + (index + 1)}
        disabled={disabled || index === 0} onClick={() => move(index, index - 1)}><ArrowUpIcon /></Button>
      <Button size="1" variant="ghost" aria-label={"下移强化目标" + (index + 1)}
        disabled={disabled || index === targets.length - 1} onClick={() => move(index, index + 1)}><ArrowDownIcon /></Button>
      <Button size="1" variant="ghost" color="gray" aria-label={"移除强化目标" + (index + 1)}
        disabled={disabled} onClick={() => onChange("targets", current => ({
          targets: current.targets.filter((_, i) => i !== index),
        }))}><Cross2Icon /></Button>
    </Flex>)}
    {targets.length === 0 && <Text size="1" color="gray">请先清空游戏里的强化素材栏。至少记录 1 名从者后再开始。</Text>}
    <Text as="label" size="2"><Flex align="center" gap="2">
      <Switch checked={policy.preserveFiveStar} disabled={disabled}
        onCheckedChange={preserveFiveStar => onChange("preserveFiveStar", () => ({ preserveFiveStar }))} />
      保留 5★ 业火（仅使用 4★）
    </Flex></Text>
    <Text size="1" color="gray">
      {policy.preserveFiveStar ? "仅使用 4★ 猛火。" : "先使用 4★ 猛火，用完后再使用 5★ 业火。"}
      每批最多 20 张，消耗游戏显示的 QP。目标到达等级上限后顺延。
    </Text>
    <Flex gap="3" wrap="wrap">
      {limits.includes("maxBatches") && limit("maxBatches", "每次最多批数", 1, 4_294_967_295)}
      {limits.includes("maxTriggers") && limit("maxTriggers", "每个任务最多触发次数", 1, 4_294_967_295)}
      {limits.includes("minQpReserve") && limit("minQpReserve", "强化后至少保留 QP", 0, Number.MAX_SAFE_INTEGER)}
    </Flex>
  </Flex>;
}

export function InventoryEnhanceSettings(props: Props) {
  const { policy, disabled, onChange } = props;
  return <Box>
    <Text as="label" size="2"><Flex align="center" gap="2">
      <Switch checked={policy.enabled} disabled={disabled}
        onCheckedChange={enabled => onChange("enabled", () => ({ enabled }))} />
      从者背包满时自动强化
    </Flex></Text>
    <Text as="p" size="1" color="gray" mt="2" mb="0">
      仅手动编队出击可用。自动排程遇到满仓会暂停，不消耗种火和 QP。
    </Text>
    {policy.enabled && <EnhanceQueue {...props} limits={["maxBatches", "maxTriggers", "minQpReserve"]} />}
  </Box>;
}
