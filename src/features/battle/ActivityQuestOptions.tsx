import { Button, Flex, Select, Text } from "@radix-ui/themes";
import { activityGroup, type ActivityQuest } from "../../types/activityQuest";

export function ActivityQuestOptions({ quests, grandLabel }: {
  quests: ActivityQuest[];
  grandLabel: (quest: ActivityQuest) => string;
}) {
  const trees = new Map<string, ActivityQuest[]>();
  for (const quest of quests) {
    if (quest.kind !== "raid") continue;
    const key = activityGroup(quest);
    const group = trees.get(key) ?? [];
    group.push(quest);
    trees.set(key, group);
  }
  return <>
    {Array.from(trees, ([tree, group]) => (
      <Select.Group key={tree}>
        <Select.Label>{tree}</Select.Label>
        {group.map(q => (
          <Select.Item key={q.questId} value={String(q.questId)}>
            {[q.title, q.recommendLv && "推荐 Lv." + q.recommendLv, q.ap + " AP"].filter(Boolean).join(" · ")}
          </Select.Item>
        ))}
      </Select.Group>
    ))}
    {quests.filter(q => q.kind !== "raid").map(q => (
      <Select.Item key={q.questId} value={String(q.questId)}>{grandLabel(q)}</Select.Item>
    ))}
  </>;
}

export function RaidCatalogHint({ quests, disabled, refresh }: {
  quests: ActivityQuest[];
  disabled: boolean;
  refresh: () => void;
}) {
  const hasFinalRaid = quests.some(q => q.kind === "raid" && q.questId >= 4000801 && q.questId <= 4000848);
  return <Flex gap="2" align="center" wrap="wrap">
    {!hasFinalRaid && <Text size="1" color="amber">未看到终章柱子战？请先刷新关卡目录</Text>}
    <Button type="button" variant="soft" size="1" disabled={disabled} onClick={refresh}>刷新关卡目录</Button>
  </Flex>;
}
