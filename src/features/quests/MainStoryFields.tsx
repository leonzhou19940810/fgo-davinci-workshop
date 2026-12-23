import type { ReactNode } from "react";
import { Badge, Box, Checkbox, Flex, Select, Switch, Text } from "@radix-ui/themes";
import { InlineError } from "../../components/common/InlineError";
import { AP_RECOVERY_OPTIONS } from "../battle/battleRecoveryOptions";
import type { ChapterClearStart, MainStoryEra } from "../../types/chapterClear";
import type { useMainStory } from "./useMainStory";

const eras: [MainStoryEra, string][] = [
  ["part1", "第 1 部"], ["part15", "1.5 部"], ["part2", "第 2 部"], ["ordealCall", "奏章"],
];

interface StoryDraft {
  allowAppleRecovery?: boolean;
  chapterId?: number | null;
  chapterLabel?: string | null;
  startFromQuestId?: number | null;
  storyUniversalAuto?: boolean;
  pauseOnSpecialQuests?: boolean | null;
}

export function MainStoryFields({
  story, draft, team, onAppleChange, onChapterChange, onStartChange, onOptionChange, disabled, dialogContainer, children,
}: {
  story: ReturnType<typeof useMainStory>;
  draft: StoryDraft;
  team?: ChapterClearStart;
  onAppleChange?: (enabled: boolean) => void;
  onChapterChange: (id: number, name: string) => void;
  onStartChange: (id: number | null) => void;
  onOptionChange: (field: "storyUniversalAuto" | "pauseOnSpecialQuests", enabled: boolean) => void;
  disabled: boolean;
  dialogContainer?: HTMLDivElement | null;
  children?: ReactNode;
}) {
  const { catalog, chapter, plan, catalogError, planError } = story;
  const scheduled = dialogContainer !== undefined;
  const autoWarning = !scheduled && draft.chapterId === 0
    ? "已开启：将忽略当前队伍的 3T 指令，每回合自动开可用技能并宝具优先（快速续推暂停换队会替换默认队伍并沿用此开关）"
    : "已开启：将忽略默认队伍的 3T 指令，每回合自动开可用技能并宝具优先（特殊关卡自选队伍仍按该队伍流程出击）";
  const manual = chapter?.routeMode === "manualOnly";
  const apples = AP_RECOVERY_OPTIONS.filter(({ value }) =>
    value !== "rainbow" && team?.apRecoveryItems?.includes(value)).map(({ label }) => label);
  const Toggle = scheduled ? Switch : Checkbox;
  const startId = draft.startFromQuestId;
  const menuClass = scheduled ? "scheduler-select-menu" : "quest-story-menu";
  return <>
    <Flex direction={scheduled ? "column" : "row"} gap="3" wrap="wrap">
      <Flex direction="column" gap="1" minWidth="0">
        <Text size="1" weight="medium">主线章节</Text>
        <Select.Root value={draft.chapterId?.toString() ?? ""} disabled={disabled}
          onValueChange={value => {
            const id = Number(value);
            const selected = catalog?.chapters.find(item => item.id === id);
            onChapterChange(id, selected?.name ?? "");
          }}>
          <Select.Trigger aria-label="主线章节" placeholder="选择主线章节" />
          <Select.Content container={dialogContainer} position="popper" className={menuClass}>
            {!scheduled && <Select.Item value="0">当前地图快速续推（原地按「下一个」与当前列表推进）</Select.Item>}
            {!!draft.chapterId && !chapter && (
              <Select.Item disabled value={String(draft.chapterId)}>{draft.chapterLabel || `章节 #${draft.chapterId}`}（已选）</Select.Item>
            )}
            {eras.map(([era, label]) => {
              const chapters = catalog?.chapters.filter(item => item.era === era);
              return chapters?.length ? (
                <Select.Group key={era}>
                  <Select.Label>{label}</Select.Label>
                  {chapters.map(item => (
                    <Select.Item key={item.id} value={String(item.id)} disabled={scheduled && item.routeMode === "manualOnly"}>
                      {item.name}{item.routeMode === "manualOnly" && "（仅手动）"}
                    </Select.Item>
                  ))}
                </Select.Group>
              ) : null;
            })}
          </Select.Content>
        </Select.Root>
      </Flex>
      {chapter && !manual && (
        <Flex direction="column" gap="1" minWidth="0">
          <Text size="1" weight="medium">起始节次</Text>
          <Select.Root value={startId?.toString() ?? "first"} disabled={disabled}
            onValueChange={value => onStartChange(value === "first" ? null : Number(value))}>
            <Select.Trigger aria-label="起始节次" />
            <Select.Content container={dialogContainer} position="popper" className={menuClass}>
              <Select.Item value="first">从首节开始</Select.Item>
              {startId != null && !plan?.quests.some(q => q.questId === startId) && (
                <Select.Item disabled value={String(startId)}>节次 #{startId}（已选）</Select.Item>
              )}
              {plan?.quests.map(q => (
                <Select.Item key={q.questId} value={String(q.questId)}>{q.name}{q.specialQuest && "（高难 / 特殊战）"}</Select.Item>
              ))}
            </Select.Content>
          </Select.Root>
        </Flex>
      )}
    </Flex>
    {!catalog && !catalogError && <Text size="1" color="gray" role="status">正在读取主线章节…</Text>}
    {chapter && !manual && !plan && !planError && <Text size="1" color="gray" role="status">正在读取节次…</Text>}
    {catalogError && <InlineError message={`主线目录读取失败：${catalogError}`} />}
    {planError && <InlineError message={`主线清单读取失败：${planError}`} />}
    {chapter && (!scheduled || manual) && (
      <Box>
        {manual && <Badge color="amber" mr="2">仅支持手动推进</Badge>}
        {!scheduled && <Text size="2">{chapter.questCount} 节 · 预计总 AP {chapter.totalAp} · 高难 {chapter.specialCount} 节</Text>}
        <Text as="div" size="1" color={manual ? "amber" : "gray"}>{chapter.gimmickNote}</Text>
      </Box>
    )}
    {children}
    {!manual && (
      <Flex direction="column" gap="2">
        <Text as="label" size="2">
          <Flex as="span" align="center" gap="2">
            <Toggle checked={draft.storyUniversalAuto === true} disabled={disabled}
              onCheckedChange={value => onOptionChange("storyUniversalAuto", value === true)} />
            强制主线通用自动打法（忽略队伍流程，自动开技能 + 宝具优先）
          </Flex>
        </Text>
        <Text size="1" color={draft.storyUniversalAuto ? "amber" : "gray"}>
          {draft.storyUniversalAuto
            ? autoWarning
            : "关闭时优先按当前队伍战斗流程出击；未配置指令或超时回合会自动开技能并宝具优先兜底"}
        </Text>
        <Text as="label" size="2">
          <Flex as="span" align="center" gap="2">
            <Toggle checked={draft.pauseOnSpecialQuests !== false} disabled={disabled}
              onCheckedChange={value => onOptionChange("pauseOnSpecialQuests", value === true)} />
            高难 / 特殊战进入前暂停
          </Flex>
        </Text>
        {!scheduled && <>
          <Text as="label" size="2">
            <Flex as="span" align="center" gap="2">
              <Checkbox checked={draft.allowAppleRecovery === true} disabled={disabled}
                onCheckedChange={value => onAppleChange?.(value === true)} />
              体力不足时允许自动吃苹果（沿用当前队伍苹果设置，禁圣晶石/令咒）
            </Flex>
          </Text>
          {draft.allowAppleRecovery && <Text size="1" color={apples.length ? "gray" : "amber"} role="status">
            {apples.length ? `将使用「${team?.teamName}」已配置苹果：${apples.join("、")}（自动排除圣晶石）`
              : "当前队伍未配置可用的苹果，请先在「编队出击」中配置苹果，或取消勾选自动吃苹果。"}
          </Text>}
        </>}
      </Flex>
    )}
  </>;
}
