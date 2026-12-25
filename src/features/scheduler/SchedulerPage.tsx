import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Badge,
  Box,
  Button,
  Checkbox,
  Dialog,
  Flex,
  Select,
  Switch,
  Text,
  TextField,
} from "@radix-ui/themes";
import {
  GearIcon,
  Pencil1Icon,
  PlayIcon,
  ReloadIcon,
  StopIcon,
} from "@radix-ui/react-icons";
import { InlineError } from "../../components/common/InlineError";
import { PageHeader } from "../../components/common/PageHeader";
import { invoke, listen } from "../../tauri";
import { activityGroup, type ActivityQuest } from "../../types/activityQuest";
import { ActivityQuestOptions, RaidCatalogHint } from "../battle/ActivityQuestOptions";
import type { FreeChapterCatalog, ZeroApQueuePreset } from "../../types/chapterClear";
import type { Project } from "../../types/project";
import type {
  ScheduledTaskEntry,
  SchedulerPhase,
  SchedulerPolicyPatch,
  SchedulerState,
  SchedulerTaskConfig,
  SchedulerTaskPatch,
  TaskStatus,
} from "../../types/scheduler";
import { MainStoryFields } from "../quests/MainStoryFields";
import { useMainStory } from "../quests/useMainStory";
import { formatInvokeError } from "../../utils/formatInvokeError";

const PHASE_LABELS: Record<SchedulerPhase, { text: string; color: "gray" | "green" | "blue" | "amber" | "red" }> = {
  stopped: { text: "已停止", color: "gray" },
  running: { text: "运行中", color: "green" },
  sleeping: { text: "休眠待命", color: "blue" },
  paused: { text: "已暂停", color: "amber" },
  circuitBroken: { text: "熔断待确认", color: "red" },
};

const TASK_STATUS_LABELS: Record<TaskStatus, { text: string; color: "gray" | "green" | "blue" | "amber" | "red" }> = {
  idle: { text: "待命", color: "gray" },
  ready: { text: "就绪", color: "green" },
  running: { text: "执行中", color: "green" },
  waiting: { text: "等待排程", color: "blue" },
  completed: { text: "本轮完成", color: "green" },
  disabledByBreaker: { text: "失败熔断", color: "red" },
};

interface ChapterPresetOption {
  value: string;
  label: string;
  mode: string;
  chapterId?: number | null;
  chapterIds?: number[];
}

const STATIC_STORY_PRESETS: ChapterPresetOption[] = [
  { value: "storyChapter:8354", chapterId: 8354, label: "圣诞节2018（冥界的圣诞快乐 · 自动寻路）", mode: "storyChapter" },
  { value: "storyChapter:9135", chapterId: 9135, label: "非灵长生存圈 通古斯卡·圣域（自动寻路）", mode: "storyChapter" },
  { value: "storyChapter:9189", chapterId: 9189, label: "幸福累计都市 迪拜（自动寻路）", mode: "storyChapter" },
];

function formatClock(ts?: number | null): string {
  if (!ts) return "--:--";
  const d = new Date(ts * 1000);
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  return `${hh}:${mm}`;
}

function formatCountdown(ts?: number | null): string {
  if (!ts) return "无计划唤醒";
  const diffSec = Math.max(0, Math.round(ts - Date.now() / 1000));
  if (diffSec < 60) return `约 ${diffSec} 秒后（${formatClock(ts)}）`;
  const mins = Math.ceil(diffSec / 60);
  if (mins < 60) return `约 ${mins} 分钟后（${formatClock(ts)}）`;
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return m > 0 ? `约 ${h} 小时 ${m} 分后（${formatClock(ts)}）` : `约 ${h} 小时后（${formatClock(ts)}）`;
}

function summarizeTaskConfig(task: ScheduledTaskEntry, projectNames: Map<string, string>): string {
  const parts: string[] = [];
  if (task.config.projectId) {
    parts.push(`队伍：${projectNames.get(task.config.projectId) ?? "已选队伍"}`);
  }
  if (task.kind === "terminalHudCheck") {
    parts.push(`巡检间隔 ${task.config.intervalMinutes} 分钟`);
  } else if (task.kind === "stormPodClear") {
    if (task.config.questId) parts.push(`关卡 ${task.config.questLabel || `#${task.config.questId}`}`);
    const pods = task.config.activityStormPods === 0 ? "不消耗风暴罐" : `起刷 ≥${task.config.minStormPods} 罐`;
    parts.push(`单场 ${task.config.apCost} AP · ${pods} · 单轮上限 ${task.config.maxRunsPerCycle} 场`);
  } else if (task.kind === "naturalApFarm") {
    if (task.config.questId) parts.push(`关卡 ${task.config.questLabel || `#${task.config.questId}`}`);
    parts.push(`单场 ${task.config.apCost} AP · 阈值 ${task.config.minApToStart} AP${task.config.apReserve > 0 ? `（预留 ${task.config.apReserve}）` : ""} · 单轮上限 ${task.config.maxRunsPerCycle} 场`);
  } else if (task.kind === "storyPush") {
    const config = task.config;
    if (!config.projectId) parts.push("未绑定队伍");
    parts.push(config.chapterId ? config.chapterLabel || `主线章节 #${config.chapterId}` : "未选择主线章节");
    parts.push(config.storyUniversalAuto ? "强制通用自动打法（忽略队伍流程）" : "按队伍流程出击");
    parts.push(config.pauseOnSpecialQuests ? "高难暂停开启" : "高难暂停关闭");
    parts.push(`预留 ${config.apReserve} AP`);
  } else if (task.kind === "zeroApChapterClear") {
    const modeText = task.config.chapterClearMode === "freeQueue"
      ? "多章自由关连清"
      : task.config.chapterClearMode === "free"
        ? "自由关首通"
        : task.config.chapterClearMode === "storyList"
          ? "当前剧情列表"
          : "主线物语自动寻路";
    parts.push(modeText);
    if (task.config.chapterClearMode === "freeQueue") {
      const count = task.config.chapterIds?.length ?? 0;
      parts.push(task.config.chapterLabel || (count > 0 ? `共 ${count} 章` : "未选章节"));
    } else if (task.config.chapterId) {
      parts.push(task.config.chapterLabel || `章节 #${task.config.chapterId}`);
    }
  } else if (task.kind === "dailyFriendSummon") {
    parts.push("每日国服 00:05 免费 10 连触发");
  }
  return parts.join(" · ");
}

export function SchedulerPage({
  onBack,
  projects,
  onEditTeam,
}: {
  onBack: () => void;
  projects: Project[];
  onEditTeam?: () => void;
}) {
  const [state, setState] = useState<SchedulerState | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [probingHud, setProbingHud] = useState(false);
  const [error, setError] = useState("");
  const [editingTask, setEditingTask] = useState<ScheduledTaskEntry | null>(null);
  const [policyOpen, setPolicyOpen] = useState(false);
  const alive = useRef(true);
  const policyDialogSessionRef = useRef(0);
  const stateRequestVersionRef = useRef(0);
  const appliedVersionRef = useRef(0);

  function changePolicyDialog(open: boolean) {
    ++policyDialogSessionRef.current;
    setPolicyOpen(open);
  }

  function beginMutation() {
    const version = ++stateRequestVersionRef.current;
    appliedVersionRef.current = version;
    return version;
  }

  const applySnapshot = useCallback((version: number, value: SchedulerState, mutation = false) => {
    if (!alive.current || version < appliedVersionRef.current) return;
    // A committed mutation invalidates pending reads, including ones
    // started while the IPC command was running.
    appliedVersionRef.current = mutation ? ++stateRequestVersionRef.current : version;
    setState(value);
    setError("");
  }, []);

  const normalProjects = useMemo(() => projects.filter((p) => !p.advancedMode), [projects]);
  const projectNames = useMemo(
    () => new Map(projects.map((p) => [p.id, p.name])),
    [projects],
  );

  const refresh = useCallback(async () => {
    const version = ++stateRequestVersionRef.current;
    try {
      const value = await invoke<SchedulerState>("get_cn_scheduler_snapshot");
      applySnapshot(version, value);
    } catch (err) {
      if (alive.current && version >= appliedVersionRef.current) setError(formatInvokeError(err));
    } finally {
      if (alive.current && version === stateRequestVersionRef.current) setLoading(false);
    }
  }, [applySnapshot]);

  useEffect(() => {
    alive.current = true;
    void refresh();
    const unlisten = listen("cn-scheduler-updated", () => {
      void refresh();
    });
    const unlistenProfile = listen("profile-changed", () => {
      appliedVersionRef.current = ++stateRequestVersionRef.current;
      changePolicyDialog(false);
      void refresh();
    });
    const timer = window.setInterval(() => {
      void refresh();
    }, 3000);
    return () => {
      alive.current = false;
      window.clearInterval(timer);
      void unlisten.then((stop) => stop()).catch(() => {});
      void unlistenProfile.then((stop) => stop()).catch(() => {});
    };
  }, [refresh]);

  async function runCommand(action: () => Promise<SchedulerState>) {
    const version = beginMutation();
    setBusy(true);
    setError("");
    try {
      const updated = await action();
      applySnapshot(version, updated, true);
    } catch (err) {
      if (alive.current && version >= appliedVersionRef.current) setError(formatInvokeError(err));
    } finally {
      if (alive.current) setBusy(false);
    }
  }

  async function handleProbeHud() {
    setProbingHud(true);
    setError("");
    try {
      await invoke("probe_cn_terminal_hud");
      await refresh();
    } catch (err) {
      if (alive.current) setError(formatInvokeError(err));
    } finally {
      if (alive.current) setProbingHud(false);
    }
  }

  async function handleToggleTask(task: ScheduledTaskEntry, enabled: boolean) {
    await runCommand(() =>
      invoke<SchedulerState>("update_cn_scheduler_task", {
        patch: { taskId: task.id, enabled } satisfies SchedulerTaskPatch,
      }),
    );
  }

  async function handleRunTaskNow(taskId: string) {
    await runCommand(() => invoke<SchedulerState>("run_cn_scheduler_task_now", { taskId }));
  }

  async function handleSaveTask(patch: SchedulerTaskPatch) {
    await runCommand(() => invoke<SchedulerState>("update_cn_scheduler_task", { patch }));
    setEditingTask(null);
  }

  async function handleSavePolicy(patch: SchedulerPolicyPatch) {
    const sessionId = policyDialogSessionRef.current;
    const version = beginMutation();
    const updated = await invoke<SchedulerState>("update_cn_scheduler_policy", { patch });
    applySnapshot(version, updated, true);
    if (alive.current && policyDialogSessionRef.current === sessionId) changePolicyDialog(false);
  }

  const active = state != null && (state.phase === "running" || state.phase === "sleeping");
  const phaseInfo = PHASE_LABELS[state?.phase ?? "stopped"];
  const hud = state?.hud ?? null;

  return (
    <Box className="main-content-inner workspace-page" role="region" aria-label="自动调度台">
      <PageHeader
        title="自动调度台"
        english="SCHEDULER"
        onBack={onBack}
        backLabel="主页"
      >
        {null}
      </PageHeader>

      <Box className="scheduler-body">
        {error && <InlineError message={error} />}

        <Flex
          className={`scheduler-control-bar${state?.phase === "circuitBroken" ? " scheduler-control-bar--alert" : ""}`}
          align="center"
          justify="between"
          gap="3"
          wrap="wrap"
        >
          <Flex direction="column" gap="1" style={{ minWidth: 0, flex: "1 1 280px" }}>
            <Flex align="center" gap="2" wrap="wrap">
              <Badge size="2" color={phaseInfo.color} variant="soft">
                {phaseInfo.text}
              </Badge>
              <Text size="2" weight="bold">FGO 版 Alas 调度中枢（国服）</Text>
              {state && state.consecutiveGlobalFailures > 0 && (
                <Badge size="1" color="amber" variant="soft">
                  连续异常 {state.consecutiveGlobalFailures}/{state.policy.maxConsecutiveGlobalFailures}
                </Badge>
              )}
            </Flex>
            <Text size="2" color="gray" role="status">
              {loading ? "正在加载调度状态…" : state?.message ?? "就绪"}
            </Text>
          </Flex>

          <Flex align="center" gap="2" wrap="wrap">
            {active ? (
              <Button
                size="2"
                color="red"
                variant="soft"
                disabled={busy}
                onClick={() => void runCommand(() => invoke<SchedulerState>("stop_cn_scheduler"))}
              >
                <StopIcon />停止自动调度
              </Button>
            ) : (
              <Button
                size="2"
                disabled={busy || loading}
                onClick={() => void runCommand(() => invoke<SchedulerState>("start_cn_scheduler"))}
              >
                <PlayIcon />启动自动调度
              </Button>
            )}

            <Button
              size="2"
              variant="soft"
              color="gray"
              disabled={probingHud || busy}
              onClick={() => void handleProbeHud()}
            >
              <ReloadIcon />{probingHud ? "读取中…" : "读取终端体力"}
            </Button>

            <Button
              size="2"
              variant="ghost"
              color="gray"
              disabled={busy || !state}
              onClick={() => changePolicyDialog(true)}
            >
              <GearIcon />熔断与通知
            </Button>
          </Flex>
        </Flex>

        <Box className="scheduler-metrics-grid">
          <Box className="scheduler-metric-card">
            <Text size="1" color="gray">自然体力（AP）</Text>
            <Text size="5" weight="bold">
              {hud?.apCurrent != null && hud?.apMax != null ? `${hud.apCurrent} / ${hud.apMax}` : "未读取"}
            </Text>
            <Text size="1" color="gray">
              {hud?.estimatedApFullAt && hud.apCurrent != null && hud.apMax != null && hud.apCurrent < hud.apMax
                ? `回满预计 ${formatClock(hud.estimatedApFullAt)}（5 分钟/点）`
                : hud?.apCurrent != null
                  ? "当前体力已满或溢出"
                  : "切到终端后点「读取终端体力」"}
            </Text>
          </Box>

          <Box className="scheduler-metric-card">
            <Text size="1" color="gray">白纸化风暴罐</Text>
            <Text size="5" weight="bold">
              {hud?.stormPods != null && hud?.stormPodsMax != null
                ? `${hud.stormPods} / ${hud.stormPodsMax}`
                : "未读取"}
            </Text>
            <Text size="1" color="gray">
              {hud?.masterLevel != null
                ? `御主 Lv.${hud.masterLevel}/${hud.masterLevelCap ?? "?"} · 每日 04:00 补发`
                : "国服每日 04:00 刷新 3 罐"}
            </Text>
          </Box>

          <Box className="scheduler-metric-card">
            <Text size="1" color="gray">下一次计划唤醒</Text>
            <Text size="3" weight="bold">
              {state?.nextWakeAt ? formatClock(state.nextWakeAt) : active ? "即时评估" : "未排程"}
            </Text>
            <Text size="1" color="gray">
              {state?.nextWakeAt ? formatCountdown(state.nextWakeAt) : "自然体不足时自动按 5 分钟/点休眠"}
            </Text>
          </Box>

          <Box className="scheduler-metric-card scheduler-metric-card--shield">
            <Text size="1" color="green" weight="medium">全局零误耗护盾</Text>
            <Text size="3" weight="bold">0 苹果 · 0 石 · 0 令咒</Text>
            <Text size="1" color="gray">
              任务级 {state?.policy.maxConsecutiveTaskFailures ?? 3} 次 / 全局 {state?.policy.maxConsecutiveGlobalFailures ?? 3} 次熔断
              {state?.policy.webhookUrl ? " · 已配 Webhook" : ""}
            </Text>
          </Box>
        </Box>

        <Box className="scheduler-section">
          <Flex align="center" justify="between" gap="2" wrap="wrap">
            <Text size="2" weight="bold">任务优先级队列（按优先级与体力状态自动接力）</Text>
            {onEditTeam && (
              <Button size="1" variant="ghost" color="gray" onClick={onEditTeam}>
                <Pencil1Icon />前往编辑队伍
              </Button>
            )}
          </Flex>

          <Box className="scheduler-task-list">
            {state?.tasks.map((task) => {
              const statusInfo = TASK_STATUS_LABELS[task.status];
              const isStory = task.kind === "storyPush";
              const unconfigured = isStory && (!task.config.projectId || !task.config.chapterId);
              // Waiting also covers HUD checks and retries. Only label confirmed recovery.
              const waitingAp = isStory && !unconfigured && task.status === "waiting"
                && /回体|自然恢复|自然体力?不足|AP 不足/.test(task.lastMessage);
              return (
                <Flex
                  key={task.id}
                  className="scheduler-task-row"
                  align="center"
                  justify="between"
                  gap="3"
                  wrap="wrap"
                >
                  <Flex align="center" gap="3" className="scheduler-task-main">
                    <Switch
                      aria-label={`启用 ${task.title}`}
                      checked={task.enabled}
                      disabled={busy}
                      onCheckedChange={(checked) => void handleToggleTask(task, checked)}
                    />
                    <Box style={{ minWidth: 0, flex: 1 }}>
                      <Flex align="center" gap="2" wrap="wrap">
                        <Badge size="1" color="gray" variant="surface">P{task.priority}</Badge>
                        <Text size="2" weight="medium">{task.title}</Text>
                        <Badge size="1" color={statusInfo.color} variant="soft">{waitingAp ? "等待回体" : statusInfo.text}</Badge>
                        {unconfigured && <Badge size="1" color="amber">未配置</Badge>}
                        <Badge size="1" color="gray" variant="soft">
                          {task.resumePolicy === "restart" ? "边界可重启" : "人工核对"}
                        </Badge>
                        {task.totalRuns > 0 && (
                          <Text size="1" color="gray">累计 {task.totalRuns} 次</Text>
                        )}
                      </Flex>
                      <Text as="div" size="1" color="gray" mt="1">
                        {summarizeTaskConfig(task, projectNames)}
                      </Text>
                      <Text as="div" size="1" color="gray">
                        {task.lastMessage}
                        {task.nextRunAt ? ` · 下次 ${formatClock(task.nextRunAt)}` : ""}
                      </Text>
                    </Box>
                  </Flex>

                  <Flex align="center" gap="2" className="scheduler-task-actions">
                    <Button
                      size="1"
                      variant="soft"
                      disabled={busy || probingHud}
                      onClick={() => void handleRunTaskNow(task.id)}
                    >
                      立即执行
                    </Button>
                    <Button
                      size="1"
                      variant="ghost"
                      color="gray"
                      disabled={busy}
                      onClick={() => setEditingTask(task)}
                    >
                      配置
                    </Button>
                  </Flex>
                </Flex>
              );
            })}
          </Box>
        </Box>

        <Box className="scheduler-section">
          <Text size="2" weight="bold">调度日志</Text>
          <Box className="scheduler-log-box" role="log" aria-label="自动调度运行日志">
            {state && state.logs.length > 0 ? (
              [...state.logs].reverse().map((entry, idx) => (
                <Box key={`${entry.timestamp}-${idx}`} className="scheduler-log-row">
                  <span className="scheduler-log-time">{formatClock(entry.timestamp)}</span>
                  <Badge
                    size="1"
                    color={entry.level === "error" ? "red" : entry.level === "warn" ? "amber" : "gray"}
                    variant="soft"
                  >
                    {entry.level === "error" ? "熔断" : entry.level === "warn" ? "提醒" : "调度"}
                  </Badge>
                  <Text size="1">{entry.message}</Text>
                </Box>
              ))
            ) : (
              <Text size="1" color="gray">暂无调度记录；开启需要执行的任务并点击「启动自动调度」后这里会实时记录每次休眠与出击。</Text>
            )}
          </Box>
        </Box>
      </Box>

      {editingTask && (
        <TaskConfigDialog
          task={editingTask}
          projects={editingTask.kind === "stormPodClear" ? projects : normalProjects}
          onClose={() => setEditingTask(null)}
          onSave={handleSaveTask}
        />
      )}

      {policyOpen && state && (
        <PolicyDialog
          state={state}
          onClose={() => changePolicyDialog(false)}
          onSave={handleSavePolicy}
        />
      )}
    </Box>
  );
}

function TaskConfigDialog({
  task,
  projects,
  onClose,
  onSave,
}: {
  task: ScheduledTaskEntry;
  projects: Project[];
  onClose: () => void;
  onSave: (patch: SchedulerTaskPatch) => Promise<void>;
}) {
  const [priority, setPriority] = useState(String(task.priority));
  const isStory = task.kind === "storyPush";
  const [config, setConfig] = useState<SchedulerTaskConfig>(() => ({ ...task.config }));
  const mainStory = useMainStory(isStory, config.chapterId);
  const [saving, setSaving] = useState(false);
  const [dialogContainer, setDialogContainer] = useState<HTMLDivElement | null>(null);
  const [chapterOptions, setChapterOptions] = useState<ChapterPresetOption[]>(STATIC_STORY_PRESETS);
  const [activities, setActivities] = useState<ActivityQuest[] | null>(null);
  const [refreshCatalog, setRefreshCatalog] = useState(0);
  const [grandWar, setGrandWar] = useState("all");
  const grandWarInitialized = useRef(false);
  const [activityError, setActivityError] = useState("");
  const [draftingTarget, setDraftingTarget] = useState(false);
  const [targetError, setTargetError] = useState("");

  const isPodTask = task.kind === "stormPodClear";
  const isActivity = isPodTask && config.activityStormPods != null;
  const hasRaids = activities?.some(q => q.kind === "raid");
  const missingActivity = isActivity && !activities?.some((q) => q.questId === config.questId);
  const grandWars = useMemo(() => {
    const seen = new Set<string>();
    const list: { war: string; label: string }[] = [];
    for (const q of activities ?? []) {
      const war = activityGroup(q);
      if (!seen.has(war)) {
        seen.add(war);
        list.push({ war, label: q.kind === "raid" ? war : war.trim().split("\n").pop() || war });
      }
    }
    return list;
  }, [activities]);
  const visibleActivities = useMemo(() => {
    const list = activities ?? [];
    if (grandWar === "all") return list;
    return list.filter((q) => activityGroup(q) === grandWar || (isActivity && q.questId === config.questId));
  }, [activities, grandWar, isActivity, config.questId]);
  const needsQuest = isPodTask || task.kind === "naturalApFarm";
  const needsChapter = task.kind === "zeroApChapterClear";
  const needsTeam = needsQuest || needsChapter || isStory;

  useEffect(() => {
    if (!isPodTask) return;
    let live = true;
    setActivityError("");
    const request = refreshCatalog ? invoke<ActivityQuest[]>("get_cn_activity_quests", { refresh: true })
      : invoke<ActivityQuest[]>("get_cn_activity_quests");
    void request
      .then((quests) => {
        if (!live) return;
        const resolved = quests ?? [];
        setActivities(resolved);
        if (!grandWarInitialized.current && task.config.activityStormPods != null && task.config.questId != null) {
          const matched = resolved.find((q) => q.questId === task.config.questId);
          if (matched) setGrandWar(activityGroup(matched));
          grandWarInitialized.current = true;
        }
      })
      .catch((err) => { if (live) setActivityError(formatInvokeError(err)); });
    return () => { live = false; };
  }, [refreshCatalog, isPodTask, task.config.activityStormPods, task.config.questId]);

  async function selectPodQuest(value: string) {
    setDraftingTarget(true);
    setTargetError("");
    try {
      setConfig(await invoke<SchedulerTaskConfig>("draft_cn_scheduler_pod_target", {
        config, activityQuestId: value === "manual" ? null : Number(value),
      }));
    } catch (err) {
      setTargetError(formatInvokeError(err));
    } finally {
      setDraftingTarget(false);
    }
  }

  function editNumber(field: "apReserve" | "apCost" | "minApToStart" | "maxRunsPerCycle" | "minStormPods", value: string) {
    if (/^\d*$/.test(value)) setConfig((c) => ({ ...c, [field]: Number(value) }));
  }

  useEffect(() => {
    if (!needsChapter) return;
    let live = true;
    void Promise.all([
      invoke<ZeroApQueuePreset | null>("get_cn_zero_ap_queue_preset").catch(() => null),
      invoke<FreeChapterCatalog | null>("list_cn_free_chapters").catch(() => null),
    ]).then(([preset, freeCatalog]) => {
      if (!live) return;
      const dynamic: ChapterPresetOption[] = [];
      if (preset && Array.isArray(preset.chapterIds) && preset.chapterIds.length > 0) {
        dynamic.push({
          value: `freeQueue:${preset.presetId}`,
          label: `${preset.label}（自由关 0 AP 连清）`,
          mode: "freeQueue",
          chapterId: null,
          chapterIds: preset.chapterIds,
        });
      }
      dynamic.push(...STATIC_STORY_PRESETS);
      if (freeCatalog && Array.isArray(freeCatalog.chapters)) {
        for (const ch of freeCatalog.chapters) {
          dynamic.push({
            value: `free:${ch.id}`,
            label: `${ch.name}（自由关 0 AP · ${ch.questCount} 关）`,
            mode: "free",
            chapterId: ch.id,
          });
        }
      }
      setChapterOptions(dynamic);
    });
    return () => { live = false; };
  }, [needsChapter]);

  async function submit(resetBreaker = false) {
    setSaving(true);
    try {
      await onSave({
        taskId: task.id,
        priority: Math.max(1, Number(priority) || task.priority),
        resetBreaker,
        config,
      });
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog.Root open onOpenChange={(open) => { if (!open) onClose(); }}>
      <Dialog.Content ref={setDialogContainer} maxWidth="460px">
        <Dialog.Title>配置任务 · {task.title}</Dialog.Title>
        <Dialog.Description size="2" color="gray">{task.description}</Dialog.Description>

        <Flex direction="column" gap="3" mt="3">
          <Box className="scheduler-field-row">
            <Text size="1" weight="medium">优先级（数字越小越先执行）</Text>
            <TextField.Root
              aria-label="任务优先级"
              value={priority}
              onChange={(e) => setPriority(e.target.value)}
            />
          </Box>

          {task.kind === "terminalHudCheck" && (
            <Box className="scheduler-field-row">
              <Text size="1" weight="medium">巡检间隔（分钟，最小 5）</Text>
              <TextField.Root
                aria-label="巡检间隔"
                value={String(config.intervalMinutes)}
                onChange={(e) => setConfig((c) => ({ ...c, intervalMinutes: Math.max(5, Number(e.target.value) || 15) }))}
              />
            </Box>
          )}

          {needsTeam && (
            <Box className="scheduler-field-row">
              <Text size="1" weight="medium">{isPodTask ? "绑定出击队伍" : "绑定普通队伍"}</Text>
              <Select.Root
                disabled={draftingTarget}
                value={config.projectId ?? ""}
                onValueChange={(value) => setConfig((c) => ({ ...c, projectId: value || null }))}
              >
                <Select.Trigger aria-label="绑定队伍" placeholder={isPodTask ? "选择出击队伍" : "选择普通队伍"} />
                <Select.Content container={dialogContainer} position="popper" className="scheduler-select-menu">
                  {projects.map((p) => (
                    <Select.Item key={p.id} value={p.id}>{p.name}{p.advancedMode ? "（戴冠/高级）" : ""}</Select.Item>
                  ))}
                </Select.Content>
              </Select.Root>
            </Box>
          )}

          {isPodTask && (
            <Box className="scheduler-field-row">
              <Text size="1" weight="medium">冠位戴冠战 / 柱子战</Text>
              {grandWars.length > 1 && (
                <Select.Root
                  disabled={draftingTarget || saving}
                  value={grandWar}
                  onValueChange={(value) => {
                    grandWarInitialized.current = true;
                    setGrandWar(value);
                  }}
                >
                  <Select.Trigger aria-label={hasRaids ? "活动地点或戴冠职阶" : "戴冠职阶"} placeholder="全部职阶" style={{ width: "100%", minWidth: 0 }} />
                  <Select.Content container={dialogContainer} position="popper" className="scheduler-select-menu">
                    <Select.Item value="all">{hasRaids ? "全部地点与职阶" : "全部职阶"}</Select.Item>
                    {grandWars.map((item) => (
                      <Select.Item key={item.war} value={item.war}>{item.label}</Select.Item>
                    ))}
                  </Select.Content>
                </Select.Root>
              )}
              <Select.Root
                disabled={draftingTarget || saving}
                value={isActivity ? String(config.questId) : "manual"}
                onValueChange={selectPodQuest}
              >
                <Select.Trigger aria-label={hasRaids ? "冠位戴冠战与柱子战" : "冠位戴冠战"} style={{ width: "100%", minWidth: 0 }} />
                <Select.Content container={dialogContainer} position="popper" className="scheduler-select-menu">
                  <Select.Item value="manual">手动输入普通白纸化自由本 ID</Select.Item>
                  {missingActivity && (
                    <Select.Item value={String(config.questId)} disabled>
                      {config.questLabel || `#${config.questId}`}（已保存）
                    </Select.Item>
                  )}
                  <ActivityQuestOptions quests={visibleActivities} grandLabel={q =>
                    [q.war.trim().split("\n").pop(), q.title, q.ap + " AP", q.stormPods + " 风暴罐"].join(" · ")} />
                </Select.Content>
              </Select.Root>
              {(activities || activityError) && <RaidCatalogHint quests={activities ?? []} disabled={draftingTarget || saving}
                refresh={() => { setActivities(null); setGrandWar("all"); setRefreshCatalog(n => n + 1); }} />}
              {isActivity && activities?.some(q => q.questId === config.questId && q.kind === "raid") && (
                <Text size="1" color="amber">终章柱子战首日建议先在「编队出击」有人值守跑通 2 场确认国服界面，再开启无人值守；柱子击退后将自动停机通知</Text>
              )}
              {draftingTarget && <Text size="1" color="gray">正在核对关卡费用…</Text>}
              {isActivity && !draftingTarget && (
                <Text size="1">本次配置的单场上限为 {config.apCost} AP、{config.activityStormPods} 风暴罐。</Text>
              )}
              {targetError && <Text size="1" color="red" role="alert">未切换关卡，请重试。{targetError}</Text>}
              {activityError ? (
                <Text size="1" color="red" role="alert">活动关卡目录读取失败，仍可手动配置自由本。{activityError}</Text>
              ) : activities == null ? (
                <Text size="1" color="gray">正在读取活动关卡目录…</Text>
              ) : missingActivity ? (
                <Text size="1" color="amber" role="alert">已选关卡不在当前开放目录中，请重新选择并核对费用。</Text>
              ) : activities.length === 0 && (
                <Text size="1" color="gray">当前暂无开放的活动关卡。</Text>
              )}
            </Box>
          )}

          {needsQuest && (
            <>
              <Flex gap="2">
                <Box className="scheduler-field-row" style={{ flex: 1 }}>
                  <Text size="1" weight="medium">国服关卡 ID</Text>
                  <TextField.Root
                    aria-label="目标关卡 ID"
                    disabled={draftingTarget}
                    readOnly={isActivity}
                    placeholder="如 93040401"
                    value={config.questId != null ? String(config.questId) : ""}
                    onChange={(e) => {
                      const n = Number(e.target.value);
                      setConfig((c) => ({ ...c, questId: Number.isInteger(n) && n > 0 ? n : null }));
                    }}
                  />
                  {!isActivity && <Text size="1" color="gray">在「工坊总览 → 国服关卡资料与种火」搜索关卡名，每关后面都写着 ID。</Text>}
                </Box>
                <Box className="scheduler-field-row" style={{ flex: 1 }}>
                  <Text size="1" weight="medium">备注名称（可选）</Text>
                  <TextField.Root
                    aria-label="关卡备注名"
                    disabled={draftingTarget}
                    placeholder="如 弓术极级 / 戴冠战"
                    value={config.questLabel ?? ""}
                    onChange={(e) => setConfig((c) => ({ ...c, questLabel: e.target.value || null }))}
                  />
                </Box>
              </Flex>

              <Flex gap="2">
                <Box className="scheduler-field-row" style={{ flex: 1 }}>
                  <Text size="1" weight="medium">单场 AP 消耗</Text>
                  <TextField.Root
                    aria-label="单场 AP"
                    disabled={draftingTarget}
                    readOnly={isActivity}
                    value={isActivity ? String(config.apCost) : config.apCost || ""}
                    onChange={(e) => editNumber("apCost", e.target.value)}
                  />
                </Box>
                <Box className="scheduler-field-row" style={{ flex: 1 }}>
                  <Text size="1" weight="medium">起刷 AP 阈值</Text>
                  <TextField.Root
                    aria-label="起刷 AP 阈值"
                    disabled={draftingTarget}
                    value={config.minApToStart || ""}
                    onChange={(e) => editNumber("minApToStart", e.target.value)}
                  />
                </Box>
                <Box className="scheduler-field-row" style={{ flex: 1 }}>
                  <Text size="1" weight="medium">单轮上限（场）</Text>
                  <TextField.Root
                    aria-label="单轮上限"
                    disabled={draftingTarget}
                    value={config.maxRunsPerCycle || ""}
                    onChange={(e) => editNumber("maxRunsPerCycle", e.target.value)}
                  />
                </Box>
              </Flex>

              {task.kind === "naturalApFarm" && (
                <Box className="scheduler-field-row">
                  <Text size="1" weight="medium">保留体力（AP 预留，不刷光）</Text>
                  <TextField.Root
                    aria-label="保留体力"
                    value={String(config.apReserve)}
                    onChange={(e) => setConfig((c) => ({ ...c, apReserve: Math.max(0, Number(e.target.value) || 0) }))}
                  />
                </Box>
              )}

              {isPodTask && (
                <Box className="scheduler-field-row">
                  <Text size="1" weight="medium">最低风暴罐起刷数</Text>
                  <TextField.Root
                    aria-label="最低风暴罐起刷数"
                    disabled={draftingTarget}
                    readOnly={config.activityStormPods === 0}
                    value={config.activityStormPods === 0 ? String(config.minStormPods) : config.minStormPods || ""}
                    onChange={(e) => editNumber("minStormPods", e.target.value)}
                  />
                  {config.activityStormPods === 0 && <Text size="1" color="gray">本关不消耗风暴罐，忽略此阈值。</Text>}
                </Box>
              )}
            </>
          )}

          {isStory && (
            <MainStoryFields
              story={mainStory}
              draft={config}
              disabled={saving}
              dialogContainer={dialogContainer}
              onChapterChange={(chapterId, chapterLabel) => setConfig(c => ({
                ...c, chapterId, chapterLabel, startFromQuestId: null,
              }))}
              onStartChange={id => setConfig(c => ({ ...c, startFromQuestId: id }))}
              onOptionChange={(field, value) => setConfig(c => ({ ...c, [field]: value }))}
            >
              <Box className="scheduler-field-row">
                <Text size="1" weight="medium">预留自然体力（AP）</Text>
                <TextField.Root aria-label="预留自然体力" inputMode="numeric" value={String(config.apReserve)}
                  onChange={event => editNumber("apReserve", event.target.value)} />
              </Box>
            </MainStoryFields>
          )}

          {needsChapter && (
            <>
              <Box className="scheduler-field-row">
                <Text size="1" weight="medium">目标 0 AP 章节 / 多章队列</Text>
                <Select.Root
                  value={
                    config.chapterClearMode === "freeQueue" && (config.chapterIds?.length ?? 0) > 0
                      ? (chapterOptions.find((o) => o.mode === "freeQueue")?.value ?? "freeQueue:part2_to_oc4")
                      : config.chapterId != null
                        ? `${config.chapterClearMode ?? "storyChapter"}:${config.chapterId}`
                        : ""
                  }
                  onValueChange={(value) => {
                    const preset = chapterOptions.find((item) => item.value === value);
                    if (preset) {
                      setConfig((c) => ({
                        ...c,
                        chapterId: preset.mode === "freeQueue" ? null : (preset.chapterId ?? null),
                        chapterIds: preset.mode === "freeQueue" ? (preset.chapterIds ?? []) : [],
                        chapterLabel: preset.label,
                        chapterClearMode: preset.mode,
                      }));
                    }
                  }}
                >
                  <Select.Trigger aria-label="目标 0 AP 章节" placeholder="选择多章连清队列、主线物语或单章自由关" />
                  <Select.Content container={dialogContainer} position="popper" className="scheduler-select-menu">
                    {chapterOptions.map((item) => (
                      <Select.Item key={item.value} value={item.value}>
                        {item.label}
                      </Select.Item>
                    ))}
                  </Select.Content>
                </Select.Root>
              </Box>
              {config.chapterClearMode === "freeQueue" && (
                <Text as="label" size="1" color="gray" style={{ display: "inline-flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
                  <Checkbox
                    size="1"
                    checked={Boolean(config.ignoreLedger)}
                    onCheckedChange={(checked) => setConfig((c) => ({ ...c, ignoreLedger: checked === true }))}
                  />
                  忽略已领台账，全部重新核对
                </Text>
              )}
            </>
          )}
        </Flex>

        <Flex justify="between" align="center" gap="2" mt="4">
          {task.status === "disabledByBreaker" || task.consecutiveFailures > 0 ? (
            <Button size="2" color="amber" variant="soft" disabled={saving || draftingTarget} onClick={() => void submit(true)}>
              保存并重置熔断
            </Button>
          ) : (
            <span />
          )}
          <Flex gap="2">
            <Button size="2" variant="soft" color="gray" onClick={onClose}>取消</Button>
            <Button size="2" disabled={saving || draftingTarget} onClick={() => void submit(false)}>保存配置</Button>
          </Flex>
        </Flex>
      </Dialog.Content>
    </Dialog.Root>
  );
}

function PolicyDialog({
  state,
  onClose,
  onSave,
}: {
  state: SchedulerState;
  onClose: () => void;
  onSave: (patch: SchedulerPolicyPatch) => Promise<void>;
}) {
  const [taskLimit, setTaskLimit] = useState<string>();
  const [globalLimit, setGlobalLimit] = useState<string>();
  const [webhookDraft, setWebhookDraft] = useState<string>();
  const webhookUrl = webhookDraft ?? state.policy.webhookUrl ?? "";
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [error, setError] = useState("");
  const [feedback, setFeedback] = useState("");

  async function testWebhook() {
    setTesting(true);
    setError("");
    setFeedback("");
    try {
      setFeedback(await invoke<string>("test_webhook_notification", { webhookUrl: webhookUrl.trim() }));
    } catch (err) {
      setError(formatInvokeError(err));
    } finally {
      setTesting(false);
    }
  }

  async function submit() {
    setSaving(true);
    setError("");
    setFeedback("");
    try {
      const patch: SchedulerPolicyPatch = {};
      if (webhookDraft !== undefined) patch.webhookUrl = webhookDraft.trim();
      if (taskLimit !== undefined) {
        patch.maxConsecutiveTaskFailures = Math.max(1, Number(taskLimit) || 3);
      }
      if (globalLimit !== undefined) {
        patch.maxConsecutiveGlobalFailures = Math.max(1, Number(globalLimit) || 3);
      }
      await onSave(patch);
    } catch (err) {
      setError(formatInvokeError(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog.Root open onOpenChange={(open) => { if (!open) onClose(); }}>
      <Dialog.Content maxWidth="460px">
        <Dialog.Title>熔断保护与异常推送</Dialog.Title>
        <Dialog.Description size="2" color="gray">
          全局强制锁定：0 苹果回复、0 圣晶石 / 0 令咒续关。达到熔断阈值时整机挂起。
        </Dialog.Description>

        <Flex direction="column" gap="3" mt="3">
          <Flex gap="2">
            <Box className="scheduler-field-row" style={{ flex: 1 }}>
              <Text size="1" weight="medium">单任务熔断阈值（次）</Text>
              <TextField.Root
                aria-label="单任务熔断阈值"
                value={taskLimit ?? String(state.policy.maxConsecutiveTaskFailures)}
                onChange={(e) => setTaskLimit(e.target.value)}
              />
            </Box>
            <Box className="scheduler-field-row" style={{ flex: 1 }}>
              <Text size="1" weight="medium">全局熔断阈值（次）</Text>
              <TextField.Root
                aria-label="全局熔断阈值"
                value={globalLimit ?? String(state.policy.maxConsecutiveGlobalFailures)}
                onChange={(e) => setGlobalLimit(e.target.value)}
              />
            </Box>
          </Flex>

          <Box className="scheduler-field-row">
            <Text size="2" weight="medium">运行状态通知 · Webhook</Text>
            <Text size="1" color="gray">自动调度、推图、编队连战的异常暂停与完成通知。支持飞书、钉钉、企业微信和通用 JSON Webhook。</Text>
            <Flex gap="2" align="center">
              <TextField.Root
                aria-label="异常推送 Webhook"
                placeholder="留空并保存即可关闭通知"
                style={{ flex: 1, minWidth: 0 }}
                disabled={saving || testing}
                value={webhookUrl}
                onChange={(e) => { setWebhookDraft(e.target.value); setError(""); setFeedback(""); }}
              />
              <Button variant="soft" disabled={saving || testing || !webhookUrl.trim()}
                onClick={() => void testWebhook()}>{testing ? "推送中…" : "测试推送"}</Button>
            </Flex>
            {feedback && <Text role="status" size="1" color="green">{feedback}</Text>}
            <InlineError message={error} />
          </Box>
        </Flex>

        <Flex justify="end" gap="2" mt="4">
          <Button size="2" variant="soft" color="gray" onClick={onClose}>取消</Button>
          <Button size="2" disabled={saving || testing} onClick={() => void submit()}>保存设置</Button>
        </Flex>
      </Dialog.Content>
    </Dialog.Root>
  );
}
