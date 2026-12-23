import { ArrowDownIcon, ArrowUpIcon, Cross2Icon } from "@radix-ui/react-icons";
import { Box, Button, Flex, Switch, Text, TextField } from "@radix-ui/themes";
import type { InventoryEnhanceSettings as Policy } from "../../types/project";

type Limit = "maxBatches" | "maxTriggers" | "minQpReserve";
type Props = {
  policy: Policy;
  disabled: boolean;
  onChange: (key: keyof Policy, change: (current: Policy) => Partial<Policy>) => void;
  onCapture: () => void;
  onError: (message: string) => void;
};

export function InventoryEnhanceSettings({ policy, disabled, onChange, onCapture, onError }: Props) {
  const { targets } = policy;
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
  return <Box>
    <Text as="label" size="2"><Flex align="center" gap="2">
      <Switch checked={policy.enabled} disabled={disabled}
        onCheckedChange={enabled => onChange("enabled", () => ({ enabled }))} />
      从者背包满时自动强化
    </Flex></Text>
    <Text as="p" size="1" color="gray" mt="2" mb="0">
      仅手动编队出击可用。自动排程遇到满仓会暂停，不消耗种火和 QP。
    </Text>
    {policy.enabled && <Flex direction="column" gap="3" mt="3">
      <Flex align="center" justify="between" gap="2" wrap="wrap">
        <Text size="2" weight="medium">强化顺序（{targets.length}/5）</Text>
        <Button size="2" variant="soft" disabled={disabled || targets.length >= 5} onClick={onCapture}>
          记录当前强化页的从者
        </Button>
      </Flex>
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
      {targets.length === 0 && <Text size="1" color="gray">请在游戏的从者强化页选择目标，清空素材栏，至少记录 1 名从者后再开始。</Text>}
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
        {limit("maxBatches", "每次最多批数", 1, 4_294_967_295)}
        {limit("maxTriggers", "每个任务最多触发次数", 1, 4_294_967_295)}
        {limit("minQpReserve", "强化后至少保留 QP", 0, Number.MAX_SAFE_INTEGER)}
      </Flex>
    </Flex>}
  </Box>;
}
