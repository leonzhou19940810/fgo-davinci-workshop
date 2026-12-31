import { Badge, Checkbox, Flex, Text } from "@radix-ui/themes";
import type { ChapterClearStart } from "../../types/chapterClear";
import { freeQuestApLabel, resourceLimits, teamApples } from "./freeQuestAp";

export function FreeQuestApFields({
  story = false, team, spendAp, eatApples, locked, disabled, onSpendApChange, onEatApplesChange,
}: {
  /** Main Interlude stories, where every quest costs 5 AP outside a campaign. */
  story?: boolean;
  team?: ChapterClearStart;
  spendAp: boolean;
  eatApples: boolean;
  locked: boolean;
  disabled: boolean;
  onSpendApChange: (enabled: boolean) => void;
  onEatApplesChange: (enabled: boolean) => void;
}) {
  const apples = teamApples(team);
  return <Flex direction="column" gap="2">
    <Text as="label" size="2">
      <Flex as="span" gap="2" align="center">
        <Checkbox checked={spendAp} disabled={disabled} onCheckedChange={value => onSpendApChange(value === true)} />
        照常消耗体力
      </Flex>
    </Text>
    <Text size="1" color="gray">
      {story ? spendAp
        ? "0 AP 只在限时活动期间有，平时每个阶段 5 AP。超过 5 AP 的关卡会暂停，不会误进讨伐战。"
        : "只推 0 AP 的剧情关，适合活动期间用。遇到要体力的关卡会暂停。"
        : spendAp
        ? "首通 0 AP 只在限时活动期间有，平时按关卡原价消耗体力。只打还没领首通圣晶石的关卡。"
        : "只打首通 0 AP 的关卡，适合活动期间用。多章连清会跳过要体力的关卡，连续 3 关都要体力时暂停。"}
    </Text>
    {spendAp && <>
      <Text as="label" size="2">
        <Flex as="span" gap="2" align="center">
          <Checkbox checked={eatApples} disabled={disabled || (!locked && !apples.length)}
            onCheckedChange={value => onEatApplesChange(value === true)} />
          体力不足时自动吃苹果
        </Flex>
      </Text>
      {!locked && <Text size="1" color={eatApples ? "amber" : "gray"} role="status">
        {eatApples ? `按「${team?.teamName}」的设置使用：${apples.join("、")}，数量上限也按队伍设置，每个阶段最多 3 个。不会用圣晶石。`
          : apples.length ? "体力不足时暂停，不吃苹果。"
            : "当前队伍没有设置苹果，体力不足时会暂停。需要的话在「编队出击」里设置。"}
      </Text>}
    </>}
  </Flex>;
}

export function TeapotField({ checked, disabled, onChange }: {
  checked: boolean;
  disabled: boolean;
  onChange: (enabled: boolean) => void;
}) {
  return <Flex direction="column" gap="2">
    <Text as="label" size="2">
      <Flex as="span" gap="2" align="center">
        <Checkbox checked={checked} disabled={disabled} onCheckedChange={value => onChange(value === true)} />
        每场使用茶壶
      </Flex>
    </Text>
    {checked && <Text size="1" color="amber" role="status">每场战斗用 1 个，用完后照常继续打。</Text>}
  </Flex>;
}

export function FreeQuestSafety({ spendAp, eatApples, useTeapot }: {
  spendAp: boolean;
  eatApples: boolean;
  useTeapot: boolean;
}) {
  return <>
    <Badge size="1" color={spendAp ? "amber" : "teal"} variant="soft">{freeQuestApLabel(spendAp, eatApples)}</Badge>
    <Badge size="1" color="teal" variant="soft">{resourceLimits(useTeapot)}</Badge>
  </>;
}
