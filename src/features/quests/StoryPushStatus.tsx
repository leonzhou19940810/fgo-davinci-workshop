import { Badge, Text } from "@radix-ui/themes";
import type { ChapterClearStage, ChapterClearWorkflow } from "../../types/chapterClear";

const stages: Record<ChapterClearStage, string> = {
  scanning: "核对主线进度", entering: "推进剧情", battling: "战斗中", verifying: "核对阶段进度",
  waitingAp: "等待回体", completed: "主线推进完成", paused: "已暂停", stopped: "已停止", interrupted: "等待恢复",
};

export function StoryPushSafety({ allowAppleRecovery = false }: { allowAppleRecovery?: boolean }) {
  return <>
    <Badge size="1" color="amber" variant="soft">{allowAppleRecovery ? "自然体 · 自动吃苹果" : "消耗自然体力"}</Badge>
    <Badge size="1" color="teal" variant="soft">{allowAppleRecovery ? "禁石 · 禁令咒 · 禁茶壶/风暴罐" : "禁苹果 · 禁石 · 禁令咒"}</Badge>
  </>;
}

export function StoryPushStatus({ workflow }: { workflow: ChapterClearWorkflow }) {
  const wait = workflow.stage === "waitingAp" ? workflow.waitingAp : null;
  const wake = wait?.wakeAt != null ? new Date(wait.wakeAt * 1000) : null;
  return <>
    <Badge color={["paused", "interrupted", "waitingAp"].includes(workflow.stage) ? "amber" : "gray"}>
      {stages[workflow.stage]}
    </Badge>
    {wait && (
      <Text size="2">
        本节需要 {wait.neededAp} AP · 当前实测 {wait.observedAp == null ? "未知" : `${wait.observedAp} AP`} · 预计回体完成 {wake
          ? wake.toLocaleString("zh-CN", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false })
          : "待核对"}
      </Text>
    )}
  </>;
}
