import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { Badge, Box, Button, Checkbox, Flex, SegmentedControl, Select, Text } from "@radix-ui/themes";
import { Pencil1Icon, ReloadIcon } from "@radix-ui/react-icons";
import { InlineError } from "../../components/common/InlineError";
import { invoke, listen } from "../../tauri";
import type {
  ChapterClearMode,
  ChapterClearPlan,
  ChapterClearQuest,
  ChapterClearQuestStatus,
  ChapterClearSkipReason,
  ChapterClearStage,
  ChapterClearStart,
  ChapterClearWorkflow,
  FreeChapterCatalog,
  MainInterludeCatalog,
  MainInterludePlan,
  MainStoryPushOptions,
  ZeroApQueuePreset,
} from "../../types/chapterClear";
import { chapterCanDiscard, chapterCanResume, chapterPauseActions } from "../../types/chapterClear";
import type { SchedulerState } from "../../types/scheduler";
import type { Project } from "../../types/project";
import { formatInvokeError } from "../../utils/formatInvokeError";
import { MainStoryFields } from "./MainStoryFields";
import { FreeQuestApFields, FreeQuestSafety, TeapotField } from "./FreeQuestApFields";
import { teamApples } from "./freeQuestAp";
import { StoryPushSafety, StoryPushStatus } from "./StoryPushStatus";
import { useMainStory } from "./useMainStory";
import { QuestBattleIntelSummary } from "./QuestBattleIntelSummary";

const freeStageLabels: Record<ChapterClearStage, string> = {
  waitingAp: "等待自然回体",
  scanning: "核对首通状态", entering: "进入关卡", battling: "战斗中", verifying: "核对首通奖励",
  completed: "清理完成", paused: "已暂停", stopped: "已停止", interrupted: "等待恢复",
};
const storyStageLabels: Record<ChapterClearStage, string> = {
  waitingAp: "等待自然回体",
  scanning: "扫描剧情列表", entering: "推进剧情", battling: "战斗中", verifying: "核对阶段进度",
  completed: "当前列表完成", paused: "已暂停", stopped: "已停止", interrupted: "等待恢复",
};
const storyChapterStageLabels: Record<ChapterClearStage, string> = {
  waitingAp: "等待自然回体",
  scanning: "自动寻路核对", entering: "推进剧情", battling: "战斗中", verifying: "核对阶段进度",
  completed: "章节推进完成", paused: "已暂停", stopped: "已停止", interrupted: "等待恢复",
};
const questLabels: Record<ChapterClearQuestStatus, string> = {
  pending: "待核对", running: "进行中", completed: "首通完成", skipped: "已领取，跳过", paused: "待核对",
};
const skipReasonLabels: Record<ChapterClearSkipReason, string> = {
  alreadyClaimed: "已领跳过",
  claimedLedger: "台账跳过",
  notZeroAp: "非 0 AP 跳过",
  locked: "未开放跳过",
  chapterNotFound: "未找到章跳过",
  userStart: "起点前跳过",
  userSkipped: "手动跳过",
};
const storyQuestLabels: Record<ChapterClearQuestStatus, string> = {
  pending: "待推进", running: "推进中", completed: "本节完成", skipped: "已跳过", paused: "已暂停",
};
type PanelTab = "storyPush" | "story" | "free";
const initialPush: MainStoryPushOptions = {
  chapterId: 0, startFromQuestId: null, questTeamOverrides: {},
};
const unfinished = (value: ChapterClearWorkflow | null) =>
  value != null && (value.bondRotation?.needsVerification === true
    || (value.stage !== "completed" && value.stage !== "stopped"));
const workflowMode = (value: ChapterClearWorkflow | null): ChapterClearMode => value?.mode ?? "free";
const modeToTab = (mode: ChapterClearMode): PanelTab =>
  mode === "storyPush" ? "storyPush" : mode === "free" || mode === "freeQueue" ? "free" : "story";
const SPECIAL_QUEST_PAUSE_TOKEN = "__pause__";
const DEFAULT_TEAM_VALUE = "__default__";
const isSpecialStoryQuest = (quest: ChapterClearQuest): boolean => {
  if (quest.noBattle) return false;
  if (quest.battleIntel) {
    return quest.battleIntel.specialReasons.length > 0;
  }
  if (quest.noContinue || (quest.recommendLv ?? 0) >= 90) return true;
  return /攻略战|决战|强敌|高难|终战|魔神柱/.test(quest.name);
};

export interface StoryPushDraftProps {
  storyPushDraft?: MainStoryPushOptions;
  onStoryPushDraftChange?: Dispatch<SetStateAction<MainStoryPushOptions | undefined>>;
}

const queueGroupLabels = {
  part1: "第 1 部（特异点F～第七特异点）",
  part15: "1.5 部（亚种特异点Ⅰ～Ⅳ）",
  part2: "第 2 部（第1章～第7章 · 5.5/6.5）",
  ordealCall: "奏章（Ordeal Call Ⅰ～Ⅳ）",
};

export function ChapterClearPanel({
  start,
  onEditTeam,
  onLockedChange,
  storyPushDraft,
  onStoryPushDraftChange,
}: StoryPushDraftProps & {
  start?: ChapterClearStart;
  onEditTeam?: () => void;
  onLockedChange?: (locked: boolean) => void;
}) {
  const [tab, setTab] = useState<PanelTab>("storyPush");
  const [localDraft, setLocalDraft] = useState<MainStoryPushOptions>();
  const pushDraft = storyPushDraft ?? localDraft ?? initialPush;
  const setPush = onStoryPushDraftChange ?? setLocalDraft;
  const [reloadCatalog, setReloadCatalog] = useState(0);
  const [pushDefaults, setPushDefaults] = useState<Pick<MainStoryPushOptions, "pauseOnSpecialQuests" | "storyUniversalAuto">>({});
  const push = { ...pushDefaults, ...pushDraft };
  useEffect(() => {
    let active = true;
    void invoke<SchedulerState>("get_cn_scheduler_snapshot", { defaultsOnly: true }).then(({ tasks }) => {
      const storyPushDefaults = tasks.find(task => task.kind === "storyPush")?.config;
      if (active && storyPushDefaults) setPushDefaults({
        pauseOnSpecialQuests: storyPushDefaults.pauseOnSpecialQuests ?? undefined,
        storyUniversalAuto: storyPushDefaults.storyUniversalAuto,
      });
    }).catch(error => {
      if (active) setActionError(formatInvokeError(error));
    });
    return () => { active = false; };
  }, [reloadCatalog]);
  const [catalog, setCatalog] = useState<FreeChapterCatalog | null>(null);
  const [chapterId, setChapterId] = useState<number>();
  const [useTeapot, setUseTeapot] = useState(false);
  const [queuePresets, setQueuePresets] = useState<ZeroApQueuePreset[]>([]);
  const [selectedQueueIds, setSelectedQueueIds] = useState<number[]>([]);
  const [queuePickerOpen, setQueuePickerOpen] = useState(false);
  const [allowNaturalAp, setAllowNaturalAp] = useState(true);
  // Null follows the team, like a normal sortie.
  const [appleChoice, setAppleChoice] = useState<boolean | null>(null);
  const [ignoreLedger, setIgnoreLedger] = useState(false);
  const [queueChapterFilter, setQueueChapterFilter] = useState<number | null>(null);
  const [plan, setPlan] = useState<ChapterClearPlan | null>(null);
  const [catalogBusy, setCatalogBusy] = useState(true);
  const [planBusy, setPlanBusy] = useState(false);
  const [catalogError, setCatalogError] = useState("");
  const [planError, setPlanError] = useState("");
  const [reloadPlan, setReloadPlan] = useState(0);

  const [storyCatalog, setStoryCatalog] = useState<MainInterludeCatalog | null>(null);
  const [storyChapterId, setStoryChapterId] = useState<number>(0);
  const [storyQueueIds, setStoryQueueIds] = useState<number[]>([]);
  const [storyPickerOpen, setStoryPickerOpen] = useState(false);
  const [storyPlan, setStoryPlan] = useState<MainInterludePlan | null>(null);
  const [startFromQuestId, setStartFromQuestId] = useState<number | null>(null);
  const [questTeamOverrides, setQuestTeamOverrides] = useState<Record<number, string>>({});
  const [pauseOnSpecialQuests, setPauseOnSpecialQuests] = useState(false);
  const [savedNormalTeams, setSavedNormalTeams] = useState<Project[]>([]);
  const [resumeTeamOverride, setResumeTeamOverride] = useState("");
  const [storyCatalogBusy, setStoryCatalogBusy] = useState(false);
  const [storyPlanBusy, setStoryPlanBusy] = useState(false);
  const [storyCatalogError, setStoryCatalogError] = useState("");
  const [storyPlanError, setStoryPlanError] = useState("");

  const [workflow, setWorkflow] = useState<ChapterClearWorkflow | null>(null);
  const [workflowLoaded, setWorkflowLoaded] = useState(false);
  const [workflowError, setWorkflowError] = useState("");
  const [actionError, setActionError] = useState("");
  const [diagnosticFeedback, setDiagnosticFeedback] = useState<{ workflowId: string; text: string; isError: boolean } | null>(null);
  const [exportingDiagnosticId, setExportingDiagnosticId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const alive = useRef(true);
  const workflowRequest = useRef(0);
  const diagnosticRequest = useRef(0);
  const actionBusy = useRef(false);

  const showWorkflow = useCallback((value: ChapterClearWorkflow) => {
    const nextTab = modeToTab(workflowMode(value));
    setTab(nextTab);
    if (nextTab === "free") setChapterId(value.chapterId);
    if (nextTab === "story") {
      setStoryChapterId(value.chapterId);
      setStoryQueueIds([]);
      setStoryPickerOpen(false);
    }
    // The locked view reads its chapter directly from the workflow. A
    // profile-wide workflow must never seed or edit a team's story draft.
  }, []);

  const refreshWorkflow = useCallback(async () => {
    if (actionBusy.current) return;
    const request = ++workflowRequest.current;
    try {
      const value = await invoke<ChapterClearWorkflow | null>("get_cn_chapter_clear_workflow");
      if (!alive.current || request !== workflowRequest.current) return;
      setWorkflow(value);
      setWorkflowLoaded(true);
      setWorkflowError("");
      if (value && unfinished(value)) showWorkflow(value);
    } catch (error) {
      if (alive.current && request === workflowRequest.current) setWorkflowError(formatInvokeError(error));
    }
  }, [showWorkflow]);

  useEffect(() => {
    alive.current = true;
    void refreshWorkflow();
    const changes = listen("cn-chapter-clear-workflow", () => { void refreshWorkflow(); });
    const profiles = listen("profile-changed", () => {
      workflowRequest.current++;
      setWorkflow(null); setWorkflowLoaded(false); setActionError("");
      setQuestTeamOverrides({}); setResumeTeamOverride(""); setPush(undefined); setPushDefaults({});
      setStoryQueueIds([]); setStoryPickerOpen(false);
      setReloadCatalog(n => n + 1);
      void refreshWorkflow();
    });
    const timer = window.setInterval(() => { void refreshWorkflow(); }, 1500);
    return () => {
      alive.current = false;
      window.clearInterval(timer);
      void changes.then(unlisten => unlisten()).catch(() => {});
      void profiles.then(unlisten => unlisten()).catch(() => {});
    };
  }, [refreshWorkflow, setPush]);

  useEffect(() => {
    let live = true;
    setCatalogBusy(true); setCatalogError("");
    void invoke<FreeChapterCatalog>("list_cn_free_chapters").then(value => {
      if (!live) return;
      setCatalog(value);
      setChapterId(current => current ?? value.chapters.find(chapter => /奏章\s*(Ⅲ|III|3)/i.test(chapter.name))?.id ?? value.chapters[0]?.id);
    }).catch(error => { if (live) setCatalogError(formatInvokeError(error)); })
      .finally(() => { if (live) setCatalogBusy(false); });
    void invoke<ZeroApQueuePreset[] | null>("list_cn_free_queue_presets")
      .then(presets => { if (live && Array.isArray(presets)) setQueuePresets(presets); })
      .catch(() => { /* Keep single-chapter UI working even when preset command is unavailable. */ });
    return () => { live = false; };
  }, [reloadCatalog]);

  useEffect(() => {
    if (chapterId == null) return;
    let live = true;
    setPlan(null); setPlanBusy(true); setPlanError("");
    void invoke<ChapterClearPlan>("get_cn_chapter_clear_plan", { chapterId }).then(value => {
      if (live) setPlan(value);
    }).catch(error => { if (live) setPlanError(formatInvokeError(error)); })
      .finally(() => { if (live) setPlanBusy(false); });
    return () => { live = false; };
  }, [chapterId, reloadPlan]);

  useEffect(() => {
    if (tab !== "story") return;
    let live = true;
    setStoryCatalogBusy(true); setStoryCatalogError("");
    void invoke<MainInterludeCatalog>("list_cn_main_interludes").then(value => {
      if (live) setStoryCatalog(value);
    }).catch(error => { if (live) setStoryCatalogError(formatInvokeError(error)); })
      .finally(() => { if (live) setStoryCatalogBusy(false); });
    return () => { live = false; };
  }, [tab, reloadCatalog]);

  useEffect(() => {
    let live = true;
    void invoke<Project[] | null>("list_projects")
      .then(value => {
        if (!live) return;
        setSavedNormalTeams(Array.isArray(value) ? value.filter(project => !project.advancedMode) : []);
      })
      .catch(() => {
        if (live) setSavedNormalTeams([]);
      });
    return () => { live = false; };
  }, [reloadCatalog]);

  useEffect(() => {
    setStartFromQuestId(null);
    setQuestTeamOverrides({});
    if (tab !== "story") return;
    if (storyChapterId === 0) {
      setStoryPlan(null); setStoryPlanBusy(false); setStoryPlanError("");
      return;
    }
    let live = true;
    setStoryPlan(null); setStoryPlanBusy(true); setStoryPlanError("");
    void invoke<MainInterludePlan>("get_cn_main_interlude_plan", { chapterId: storyChapterId }).then(value => {
      if (live) setStoryPlan(value);
    }).catch(error => { if (live) setStoryPlanError(formatInvokeError(error)); })
      .finally(() => { if (live) setStoryPlanBusy(false); });
    return () => { live = false; };
  }, [tab, storyChapterId, reloadPlan]);

  async function act(action: () => Promise<ChapterClearWorkflow | null>) {
    if (actionBusy.current) return;
    actionBusy.current = true;
    const request = ++workflowRequest.current;
    setBusy(true); setActionError("");
    try {
      const value = await action();
      if (alive.current && request === workflowRequest.current) {
        setWorkflow(value); setWorkflowLoaded(true); setWorkflowError("");
        if (value) showWorkflow(value);
      }
    } catch (error) {
      if (alive.current && request === workflowRequest.current) setActionError(formatInvokeError(error));
    } finally {
      actionBusy.current = false;
      if (alive.current) { setBusy(false); void refreshWorkflow(); }
    }
  }

  const locked = unfinished(workflow);
  useEffect(() => {
    onLockedChange?.(locked);
  }, [locked, onLockedChange]);
  useEffect(() => () => onLockedChange?.(false), [onLockedChange]);

  const mainStory = useMainStory(tab === "storyPush" && !locked, push.chapterId, reloadCatalog);
  const selectedChapterId = tab === "free" ? chapterId : tab === "storyPush" ? push.chapterId : storyChapterId;
  const selectedWorkflow = workflow && modeToTab(workflowMode(workflow)) === tab
    && (locked || workflow.mode === "freeQueue" || workflow.chapterId === selectedChapterId) ? workflow : null;
  const natural = tab !== "storyPush" && (locked ? selectedWorkflow?.allowNaturalAp === true : allowNaturalAp);
  const eatApples = natural && (locked ? selectedWorkflow?.allowAppleRecovery === true
    : teamApples(start).length > 0 && appleChoice !== false);
  const freeAp = { allowNaturalAp, allowAppleRecovery: eatApples };
  const teapot = tab === "free" && (locked ? selectedWorkflow?.useTeapot === true : useTeapot);
  const zeroAp = natural ? "" : " 0 AP ";
  const selectedWorkflowMode = workflowMode(selectedWorkflow);
  const presetChapters = queuePresets.flatMap(preset => preset.chapters);
  const selectQueueChapters = (ids: number[], want: boolean) => setSelectedQueueIds(prev => {
    const next = new Set(want ? [...prev, ...ids] : prev.filter(id => !ids.includes(id)));
    return presetChapters.map(ch => ch.id).filter(id => next.has(id));
  });
  const selectedQueueQuestCount = selectedQueueIds.reduce((sum, id) => {
    const ch = presetChapters.find(item => item.id === id)
      ?? catalog?.chapters.find(item => item.id === id);
    return sum + (ch?.questCount ?? 0);
  }, 0);
  const hasQueueSelection = selectedQueueIds.length > 0;
  const retryableSkippedCount = (selectedWorkflowMode === "free" || selectedWorkflowMode === "freeQueue") && selectedWorkflow
    ? selectedWorkflow.quests.filter(
      q => q.status === "skipped"
        && (q.skipReason === "notZeroAp" || q.skipReason === "locked" || q.skipReason === "chapterNotFound"),
    ).length
    : 0;
  const visibleWorkflowQuests = selectedWorkflow
    ? (selectedWorkflowMode === "freeQueue" && queueChapterFilter != null
      ? selectedWorkflow.quests.filter(q => (q.chapterId ?? selectedWorkflow.chapterId) === queueChapterFilter)
      : selectedWorkflow.quests)
    : [];
  const resumable = selectedWorkflow != null && chapterCanResume(selectedWorkflow);
  const running = selectedWorkflow != null && ["scanning", "entering", "battling", "verifying"].includes(selectedWorkflow.stage);
  const stageLabels = selectedWorkflowMode === "storyChapter"
    ? storyChapterStageLabels
    : tab === "story" ? storyStageLabels : freeStageLabels;
  const rowStatusLabels = tab === "free" ? questLabels : storyQuestLabels;
  const selectedMainInterlude = storyCatalog?.chapters.find(chapter => chapter.id === storyChapterId) ?? null;
  const autoStories = storyCatalog?.chapters.filter(chapter =>
    chapter.autoRouteMode === "gateList" || chapter.autoRouteMode === "singleMap") ?? [];
  const multiStory = storyQueueIds.length > 1;
  const selectStories = (ids: number[]) => {
    const ordered = autoStories.map(chapter => chapter.id).filter(id => ids.includes(id));
    setStoryQueueIds(ordered);
    if (ordered.length) setStoryChapterId(ordered[0]);
    setActionError("");
  };
  const autoRouteMode = storyPlan?.autoRouteMode ?? selectedMainInterlude?.autoRouteMode ?? "listOnly";
  const canAutoRoute = storyChapterId > 0 && (autoRouteMode === "gateList" || autoRouteMode === "singleMap");
  const effectiveStartQuestId = startFromQuestId ?? storyPlan?.quests[0]?.questId ?? null;
  const specialQuestIds = (storyPlan?.quests ?? [])
    .filter(isSpecialStoryQuest)
    .map(quest => quest.questId);
  const allSpecialPaused = specialQuestIds.length > 0
    && specialQuestIds.every(id => questTeamOverrides[id] === SPECIAL_QUEST_PAUSE_TOKEN);
  const activeDataPack = tab === "storyPush" ? mainStory.catalog?.dataPack
    : (tab === "story" ? storyCatalog?.dataPack : catalog?.dataPack) ?? catalog?.dataPack ?? storyCatalog?.dataPack ?? null;

  useEffect(() => {
    setResumeTeamOverride("");
    setQueueChapterFilter(null);
  }, [workflow?.id]);

  async function exportDiagnosticBundle() {
    if (!selectedWorkflow) return;
    const workflowId = selectedWorkflow.id;
    const req = ++diagnosticRequest.current;
    setExportingDiagnosticId(workflowId);
    setDiagnosticFeedback(null);
    try {
      const savedPath = await invoke<string | null>("export_workflow_diagnostic_bundle", {
        workflowKind: "chapterClear",
        reason: selectedWorkflow.message,
      });
      if (alive.current && diagnosticRequest.current === req) {
        setDiagnosticFeedback({
          workflowId,
          text: savedPath ? `已保存脱敏诊断包：${savedPath}` : "已取消导出",
          isError: false,
        });
      }
    } catch (error) {
      if (alive.current && diagnosticRequest.current === req) {
        setDiagnosticFeedback({
          workflowId,
          text: formatInvokeError(error),
          isError: true,
        });
      }
    } finally {
      if (alive.current && diagnosticRequest.current === req) {
        setExportingDiagnosticId(current => (current === workflowId ? null : current));
      }
    }
  }

  return <Flex direction="column" gap="3" minHeight="0" flexGrow="1" role="region" aria-label="推图">
    <Flex gap="3" align="center" wrap="wrap">
      <SegmentedControl.Root
        size="2"
        value={tab}
        style={locked ? { pointerEvents: "none", opacity: 0.65 } : undefined}
        aria-disabled={locked || undefined}
        onValueChange={value => {
          if (locked) return;
          setTab(value as PanelTab);
          setActionError("");
        }}
      >
        <SegmentedControl.Item value="storyPush">主线推进</SegmentedControl.Item>
        <SegmentedControl.Item value="story">主线物语</SegmentedControl.Item>
        <SegmentedControl.Item value="free">自由关首通</SegmentedControl.Item>
      </SegmentedControl.Root>

      <Button size="1" color="gray" variant="ghost" disabled={catalogBusy || storyCatalogBusy || busy} onClick={() => {
        setReloadCatalog(n => n + 1); setReloadPlan(n => n + 1); void refreshWorkflow();
      }}><ReloadIcon />刷新清单与进度</Button>

      {activeDataPack && (
        <Badge size="1" color={activeDataPack.staleDays > 14 ? "amber" : "gray"} variant="soft">
          {activeDataPack.staleDays > 14
            ? `离线包 ${activeDataPack.dataVersion}（已过 ${activeDataPack.staleDays} 天，建议刷新）`
            : `离线包 ${activeDataPack.dataVersion}`}
        </Badge>
      )}

      {start && !locked && (
        <Flex align="center" gap="2" wrap="wrap">
          <Text size="2" color="gray">使用队伍：{start.teamName}</Text>
          {tab === "free" && (
            <Text size="1" color="gray">
              满绊换人：{start.bondRotationSummary?.enabled
                ? `已开启（${start.bondRotationSummary.autoFill ? "自动补全" : "手动候补"}）`
                : "未开启（满绊时核对本关后暂停）"}
            </Text>
          )}
          {onEditTeam && (
            <Button type="button" size="1" variant="soft" onClick={onEditTeam}>
              <Pencil1Icon />编辑编队
            </Button>
          )}
        </Flex>
      )}
    </Flex>

    {tab === "storyPush" ? (
      locked ? <Text size="2" weight="medium">{selectedWorkflow?.chapterName}</Text> : (
        <MainStoryFields
          story={mainStory}
          draft={push}
          team={start}
          onAppleChange={allowAppleRecovery => setPush((current = initialPush) => ({ ...current, allowAppleRecovery }))}
          disabled={busy}
          onChapterChange={id => {
            setPush((current = initialPush) => ({ ...current, chapterId: id, startFromQuestId: null, questTeamOverrides: {} }));
            setActionError("");
          }}
          onStartChange={id => setPush((current = initialPush) => ({ ...current, startFromQuestId: id }))}
          onOptionChange={(field, value) => setPush((current = initialPush) => ({ ...current, [field]: value }))}
        />
      )
    ) : tab === "free" ? (
      <>
        <Flex gap="2" align="center" wrap="wrap">
          <Select.Root value={chapterId?.toString() ?? ""} disabled={catalogBusy || busy || locked}
            onValueChange={value => { setChapterId(Number(value)); setActionError(""); }}>
            <Select.Trigger aria-label="首通章节" placeholder="选择章节" style={{ maxWidth: "100%" }} />
            <Select.Content>
              {catalog?.chapters.map(chapter => (
                <Select.Item key={chapter.id} value={String(chapter.id)}>
                  {chapter.name} · {chapter.questCount} 关
                </Select.Item>
              ))}
            </Select.Content>
          </Select.Root>

          {!locked && start?.startQueue && presetChapters.length > 0 && (
            <>
              {queuePresets.map(preset => {
                const selected = preset.chapterIds.every(id => selectedQueueIds.includes(id));
                return (
                  <Button
                    key={preset.presetId}
                    type="button"
                    size="2"
                    variant={selected ? "solid" : "soft"}
                    color="purple"
                    disabled={busy}
                    onClick={() => {
                      selectQueueChapters(preset.chapterIds, !selected);
                      if (!selected) setQueuePickerOpen(true);
                      setActionError("");
                    }}
                  >
                    {selected ? "取消勾选" : "一键勾选"} {preset.label}
                  </Button>
                );
              })}
              <Button
                type="button"
                size="1"
                variant="ghost"
                color="gray"
                disabled={busy}
                onClick={() => setQueuePickerOpen(open => !open)}
              >
                {queuePickerOpen ? "收起多章勾选" : "自定义多章勾选"}
              </Button>
            </>
          )}
        </Flex>

        {!locked && queuePickerOpen && presetChapters.length > 0 && (
          <Box
            p="3"
            style={{
              border: "1px solid var(--gray-a5)",
              borderRadius: "var(--radius-3)",
              background: "var(--gray-a2)",
            }}
          >
            <Flex direction="column" gap="2">
              <Flex align="center" justify="between" wrap="wrap" gap="2">
                <Text size="2" weight="medium">
                  多章{zeroAp}连续首通队列（已选 {selectedQueueIds.length} 章 · {selectedQueueQuestCount} 关）
                </Text>
                <Text as="label" size="1" color="gray" style={{ display: "inline-flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
                  <Checkbox
                    size="1"
                    checked={ignoreLedger}
                    disabled={busy}
                    onCheckedChange={checked => setIgnoreLedger(checked === true)}
                  />
                  忽略已领台账，全部重新核对
                </Text>
              </Flex>
              {(["part1", "part15", "part2", "ordealCall"] as const).map(groupKey => {
                const items = presetChapters.filter(ch => ch.group === groupKey);
                if (items.length === 0) return null;
                return (
                  <Box key={groupKey}>
                    <Text as="div" size="1" weight="medium" color="gray" mb="1">
                      {queueGroupLabels[groupKey]}
                    </Text>
                    <Flex gap="2" wrap="wrap">
                      {items.map(ch => {
                        const checked = selectedQueueIds.includes(ch.id);
                        return (
                          <Text
                            key={ch.id}
                            as="label"
                            size="1"
                            style={{
                              display: "inline-flex",
                              alignItems: "center",
                              gap: 6,
                              cursor: "pointer",
                              padding: "4px 8px",
                              borderRadius: "var(--radius-2)",
                              border: `1px solid ${checked ? "var(--purple-8)" : "var(--gray-a5)"}`,
                              background: checked ? "var(--purple-a3)" : "var(--color-surface)",
                            }}
                          >
                            <Checkbox
                              size="1"
                              checked={checked}
                              disabled={busy}
                              onCheckedChange={next => selectQueueChapters([ch.id], next === true)}
                            />
                            <span>
                              {ch.name} · {ch.questCount} 关
                              {ch.claimedCount > 0 ? `（台账已领 ${ch.claimedCount}）` : ""}
                            </span>
                          </Text>
                        );
                      })}
                    </Flex>
                  </Box>
                );
              })}
            </Flex>
          </Box>
        )}

        <FreeQuestApFields team={start} spendAp={natural} eatApples={eatApples} locked={locked} disabled={locked || busy}
          onSpendApChange={setAllowNaturalAp} onEatApplesChange={setAppleChoice} />
        <TeapotField checked={teapot} disabled={locked || busy} onChange={setUseTeapot} />
        {catalogError && <InlineError message={`章节读取失败：${catalogError}`} />}
        {planError && <InlineError message={`清单读取失败：${planError}`} />}
      </>
    ) : (
      <>
        <Flex gap="3" align="center" wrap="wrap">
          <Select.Root
            value={String(storyChapterId)}
            disabled={storyCatalogBusy || busy || locked}
            onValueChange={value => { setStoryQueueIds([]); setStoryChapterId(Number(value)); setActionError(""); }}
          >
            <Select.Trigger aria-label="主线物语参考章节" placeholder="选择主线物语" style={{ maxWidth: "100%" }} />
            <Select.Content>
              <Select.Item value="0">当前游戏画面的剧情列表（全主线物语通用）</Select.Item>
              {storyCatalog?.chapters.map(chapter => (
                <Select.Item key={chapter.id} value={String(chapter.id)}>
                  {chapter.name} · {chapter.questCount} 关 · {chapter.quartzTotal} 石
                </Select.Item>
              ))}
            </Select.Content>
          </Select.Root>
          {selectedMainInterlude && (
            <Badge size="1" color={canAutoRoute ? "purple" : "gray"} variant="soft">
              {canAutoRoute ? "支持全自动寻路" : "仅推当前列表"}
            </Badge>
          )}
          {!locked && start?.startStoryChapter && autoStories.length > 0 && (
            <Button type="button" size="1" variant="ghost" color="gray" disabled={busy}
              aria-expanded={storyPickerOpen} onClick={() => setStoryPickerOpen(open => !open)}>
              {storyPickerOpen ? "收起多章勾选" : "多章勾选"}
            </Button>
          )}
          {!locked && !multiStory && canAutoRoute && specialQuestIds.length > 0 && (
            <Button
              size="1"
              variant={allSpecialPaused ? "solid" : "soft"}
              color="amber"
              disabled={busy}
              onClick={() => {
                setQuestTeamOverrides(prev => {
                  const next = { ...prev };
                  if (allSpecialPaused) {
                    for (const id of specialQuestIds) {
                      if (next[id] === SPECIAL_QUEST_PAUSE_TOKEN) delete next[id];
                    }
                  } else {
                    for (const id of specialQuestIds) {
                      next[id] = SPECIAL_QUEST_PAUSE_TOKEN;
                    }
                  }
                  return next;
                });
              }}
            >
              {allSpecialPaused ? "取消全部特殊关暂停" : `全部特殊关暂停选队（${specialQuestIds.length}）`}
            </Button>
          )}
          {!locked && (multiStory || start?.startStoryList) && (
            <Text as="label" size="1" color="gray" style={{ display: "inline-flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
              <Checkbox
                size="1"
                checked={pauseOnSpecialQuests}
                disabled={busy}
                onCheckedChange={checked => setPauseOnSpecialQuests(checked === true)}
              />
              {multiStory ? "特殊关先暂停选队" : "当前列表遇特殊/高难关先暂停选队"}
            </Text>
          )}
        </Flex>
        {!locked && storyPickerOpen && autoStories.length > 0 && (
          <Box p="3" style={{ border: "1px solid var(--gray-a5)", borderRadius: "var(--radius-3)", background: "var(--gray-a2)" }}>
            <Flex gap="2" align="center" wrap="wrap">
              <Button type="button" size="1" color="purple" variant="soft" disabled={busy}
                onClick={() => selectStories(storyQueueIds.length === autoStories.length ? [] : autoStories.map(ch => ch.id))}>
                {storyQueueIds.length === autoStories.length ? "取消全部" : "全部勾选"}
              </Button>
              {autoStories.map(ch => {
                const checked = storyQueueIds.includes(ch.id);
                return (
                  <Text key={ch.id} as="label" size="1" style={{
                    display: "inline-flex", alignItems: "center", gap: 6, cursor: "pointer",
                    padding: "4px 8px", borderRadius: "var(--radius-2)",
                    border: `1px solid ${checked ? "var(--purple-8)" : "var(--gray-a5)"}`,
                    background: checked ? "var(--purple-a3)" : "var(--color-surface)",
                  }}>
                    <Checkbox size="1" checked={checked} disabled={busy}
                      onCheckedChange={next => selectStories(next === true
                        ? [...storyQueueIds, ch.id] : storyQueueIds.filter(id => id !== ch.id))} />
                    <span>{ch.name} · {ch.questCount} 关</span>
                  </Text>
                );
              })}
            </Flex>
          </Box>
        )}
        <Text size="1" color="gray">
          {canAutoRoute
            ? "支持自动切图与跨地点寻路；若已推到中途，可在下方列表点「从此节开始」指定起点。每阶段进入前核对体力，遇到特殊限制编队（如固定助战/自动编成/仅限先发）自动切通用宝具优先打法；遇到 AP 未知、普通关编队不符或战败续关自动暂停，不用茶壶、风暴罐和令咒。"
            : "若当前画面无待推剧情关，将自动巡扫地图「下一个」/橙标地点，或回到终端「主线物语」查找未通关章节；每阶段进入前核对体力（大奥御铃行灯等道具关暂停），自动跳过自由关、自动跳剧情、处理特殊限制编队（自动编成/固定助战/仅限先发）与福利从者加入流程；遇到普通关编队不符、战败续关、无法确认零消耗的声呐格或不明分支自动暂停，不用茶壶、风暴罐和令咒。"}
        </Text>
        <FreeQuestApFields story team={start} spendAp={natural} eatApples={eatApples} locked={locked} disabled={locked || busy}
          onSpendApChange={setAllowNaturalAp} onEatApplesChange={setAppleChoice} />
        {selectedMainInterlude && (
          <Text size="1" color="gray">提示：{selectedMainInterlude.gimmickNote}</Text>
        )}
        {storyCatalogError && <InlineError message={`主线物语目录读取失败：${storyCatalogError}`} />}
        {storyPlanError && <InlineError message={`主线物语清单读取失败：${storyPlanError}`} />}
      </>
    )}

    {workflowError && <InlineError message={`进度读取失败：${workflowError}`} />}
    {actionError && <InlineError message={actionError} />}
    {selectedWorkflow && diagnosticFeedback?.workflowId === selectedWorkflow.id && (
      diagnosticFeedback.isError
        ? <InlineError message={diagnosticFeedback.text} />
        : <Text size="1" color="gray" role="status">{diagnosticFeedback.text}</Text>
    )}

    <Flex gap="2" align="center" wrap="wrap" aria-label="安全护栏">
      {tab === "storyPush" ? <StoryPushSafety allowAppleRecovery={locked ? selectedWorkflow?.allowAppleRecovery : push.allowAppleRecovery === true} /> : <FreeQuestSafety spendAp={natural} eatApples={eatApples} useTeapot={teapot} />}
    </Flex>

    {!locked && start?.supportPinned === false && (
      <Text size="1" color="amber" role="status">
        提示：当前队伍「{start.teamName}」尚未在助战槽指定从者；未指定助战从者时，将按已配置的礼装筛选，未指定礼装时默认选择首位。如需固定好友助战（如杀狐、奥伯龙），请先点「编队出击」在助战槽选定从者。
      </Text>
    )}

    <Flex gap="3" align="center" wrap="wrap">
      {selectedWorkflow && <>
        {selectedWorkflowMode === "storyPush"
          ? <StoryPushStatus workflow={selectedWorkflow} />
          : <Badge color={resumable ? "amber" : "gray"}>{stageLabels[selectedWorkflow.stage]}</Badge>}
        {selectedWorkflowMode === "storyChapter" || (selectedWorkflowMode === "storyPush" && selectedWorkflow.chapterId > 0) ? (
          <>
            {selectedWorkflowMode === "storyChapter" && selectedWorkflow.storyChapterCount != null && (
              <Badge size="1" color="purple" variant="soft">
                第 {selectedWorkflow.storyChapterCount - (selectedWorkflow.queuedChapterIds?.length ?? 0)}/{selectedWorkflow.storyChapterCount} 章 · {selectedWorkflow.chapterName}
              </Badge>
            )}
            <Text size="2">已完成 {selectedWorkflow.completedQuests} 节 · 已跳过 {selectedWorkflow.skippedQuests} 节 · 共 {selectedWorkflow.totalQuests} 节</Text>
            <Text size="1" color="gray">累计完成 {selectedWorkflow.battleRuns} 场战斗</Text>
          </>
        ) : selectedWorkflowMode === "storyList" || selectedWorkflowMode === "storyPush" ? (
          <Text size="2">已完成 {selectedWorkflow.completedQuests} 节 · 累计完成 {selectedWorkflow.battleRuns} 场战斗</Text>
        ) : selectedWorkflowMode === "freeQueue" ? (
          <>
            <Badge size="1" color="purple" variant="soft">
              第 {(selectedWorkflow.currentChapterIndex ?? 0) + 1}/{selectedWorkflow.chapters?.length || selectedWorkflow.queuedChapterIds?.length || 1} 章 · {selectedWorkflow.chapterName}
            </Badge>
            <Text size="2">本轮首通 {selectedWorkflow.completedQuests} 关 · 已跳过 {selectedWorkflow.skippedQuests} 关 · 共 {selectedWorkflow.totalQuests} 关</Text>
            <Text size="1" color="gray">累计完成 {selectedWorkflow.battleRuns} 场</Text>
          </>
        ) : (
          <>
            <Text size="2">本轮首通 {selectedWorkflow.completedQuests} 关 · 已领跳过 {selectedWorkflow.skippedQuests} 关 · 共 {selectedWorkflow.totalQuests} 关</Text>
            <Text size="1" color="gray">累计完成 {selectedWorkflow.battleRuns} 场</Text>
          </>
        )}
      </>}

      {!locked && start && tab === "storyPush" && (
        <Button size="2"
          disabled={busy || !workflowLoaded || !start.startStoryPush || mainStory.chapter?.routeMode === "manualOnly"}
          onClick={() => void act(async () => {
            const created = await start.startStoryPush!(push);
            // Only the saved workflow keeps this run's consent, including on resume.
            setPush(current => current?.allowAppleRecovery ? { ...current, allowAppleRecovery: false } : current);
            return created;
          })}>
          用「{start.teamName}」开始主线推进
        </Button>
      )}

      {!locked && start && tab === "free" && hasQueueSelection && start.startQueue && (
        <Button
          size="2"
          disabled={busy || !workflowLoaded || selectedQueueIds.length === 0}
          onClick={() => void act(() => start.startQueue!({ chapterIds: selectedQueueIds, ignoreLedger, ...freeAp, useTeapot }))}
        >
          用「{start.teamName}」开始多章{zeroAp}连清（{selectedQueueIds.length} 章 · {selectedQueueQuestCount} 关）
        </Button>
      )}

      {!locked && start && tab === "free" && !hasQueueSelection && (
        <Button size="2" disabled={busy || !workflowLoaded || planBusy || !!planError || !plan?.quests.length}
          onClick={() => { if (chapterId != null) void act(() => start.start(chapterId, { ...freeAp, useTeapot })); }}>
          用「{start.teamName}」开始{zeroAp}首通清理
        </Button>
      )}

      {!locked && start && tab === "story" && canAutoRoute && start.startStoryChapter && (
        <Button
          size="2"
          disabled={busy || !workflowLoaded || storyPlanBusy || !!storyPlanError || !storyPlan?.quests.length}
          onClick={() => {
            const hasOverrides = Object.keys(questTeamOverrides).length > 0;
            void act(() => start.startStoryChapter!({
              chapterId: storyChapterId,
              ...(multiStory ? { queuedChapterIds: storyQueueIds.slice(1), pauseOnSpecialQuests } : {}),
              startFromQuestId,
              ...freeAp,
              ...(hasOverrides ? { questTeamOverrides } : {}),
            }));
          }}
        >
          用「{start.teamName}」{multiStory ? `连推 ${storyQueueIds.length} 章` : "全自动章节推进（自动寻路）"}
        </Button>
      )}

      {!locked && start && tab === "story" && (
        <Button
          size="2"
          variant={canAutoRoute && start.startStoryChapter ? "soft" : "solid"}
          disabled={busy || !workflowLoaded || !start.startStoryList}
          onClick={() => {
            if (!start.startStoryList) return;
            const name = selectedMainInterlude?.name ?? "当前主线物语剧情列表";
            void act(() => start.startStoryList!({
              chapterId: storyChapterId,
              chapterName: name,
              ...freeAp,
              ...(pauseOnSpecialQuests ? { pauseOnSpecialQuests: true } : {}),
            }));
          }}
        >
          {canAutoRoute && start.startStoryChapter
            ? "仅推当前打开列表"
            : `用「${start.teamName}」开始当前列表${zeroAp}剧情推进`}
        </Button>
      )}

      {!locked && !start && (
        <Flex align="center" gap="2" wrap="wrap">
          <Text size="2" color="gray">{tab === "storyPush" ? "请先选择出击队伍。" : "先在编队配置队伍与战斗指令，再开始首通清理。"}</Text>
          {onEditTeam && (
            <Button type="button" size="1" variant="soft" onClick={onEditTeam}>
              <Pencil1Icon />前往编队
            </Button>
          )}
        </Flex>
      )}

      {resumable && selectedWorkflow.bondRotation?.blocked && onEditTeam && (
        <Button type="button" size="2" variant="soft" disabled={busy} onClick={onEditTeam}>
          <Pencil1Icon />编辑编队
        </Button>
      )}
      {resumable && !selectedWorkflow.bondRotation?.needsVerification && selectedWorkflowMode !== "free" && savedNormalTeams.length > 0 && (
        <Select.Root
          size="2"
          value={resumeTeamOverride || DEFAULT_TEAM_VALUE}
          disabled={busy}
          onValueChange={value => setResumeTeamOverride(value === DEFAULT_TEAM_VALUE ? "" : value)}
        >
          <Select.Trigger aria-label="继续时切换队伍" style={{ maxWidth: 200 }} />
          <Select.Content>
            <Select.Item value={DEFAULT_TEAM_VALUE}>继续使用当前队伍</Select.Item>
            {savedNormalTeams.map(team => (
              <Select.Item key={team.id} value={team.id}>切换队伍：{team.name}</Select.Item>
            ))}
          </Select.Content>
        </Select.Root>
      )}

      {resumable && (
        <Button
          size="2"
          disabled={busy}
          onClick={() => void act(async () => {
            const payload = resumeTeamOverride && !selectedWorkflow.bondRotation?.needsVerification
              ? { workflowId: selectedWorkflow.id, overrideProjectId: resumeTeamOverride }
              : { workflowId: selectedWorkflow.id };
            const updated = await invoke<ChapterClearWorkflow>("resume_cn_chapter_clear_workflow", payload);
            setResumeTeamOverride("");
            return updated;
          })}
        >
          重新核对并继续
        </Button>
      )}
      {selectedWorkflow && chapterPauseActions(selectedWorkflow).map(({ command, label, title, pauseId }) => (
        <Button
          key={pauseId ?? command}
          title={title}
          size="2"
          variant="soft"
          color="gray"
          disabled={busy}
          onClick={() => void act(async () => {
            const canChangeTeam = command === "continue_cn_chapter_clear_without_rotation" || !!pauseId;
            const updated = await invoke<ChapterClearWorkflow>(command, {
              workflowId: selectedWorkflow.id,
              ...(pauseId && { pauseId }),
              ...(canChangeTeam && resumeTeamOverride && !selectedWorkflow.bondRotation?.needsVerification
                && { overrideProjectId: resumeTeamOverride }),
            });
            if (canChangeTeam) {
              setResumeTeamOverride("");
            }
            return updated;
          })}
        >
          {label}
        </Button>
      ))}
      {selectedWorkflow && chapterCanDiscard(selectedWorkflow) && (
        <Button size="2" color="red" variant="soft" disabled={busy}
          onClick={() => void act(async () => {
            await invoke("cancel_cn_chapter_clear_workflow", { workflowId: selectedWorkflow.id });
            return null;
          })}>取消并清除任务</Button>
      )}
      {(running || (resumable && selectedWorkflow.stage !== "stopped")) && (
        <Button size="2" color="gray" variant="soft" disabled={busy} onClick={() => void act(() => invoke<ChapterClearWorkflow>("stop_cn_chapter_clear_workflow", { workflowId: selectedWorkflow.id }))}>
          {tab === "storyPush" ? "停止" : "停止清理"}
        </Button>
      )}
      {!running && retryableSkippedCount > 0 && selectedWorkflow && !selectedWorkflow.bondRotation?.blocked && !selectedWorkflow.bondRotation?.needsVerification && (
        <Button
          size="2"
          variant="soft"
          color="purple"
          disabled={busy}
          onClick={() => void act(() => invoke<ChapterClearWorkflow>("retry_skipped_cn_chapter_clear_workflow", {
            workflowId: selectedWorkflow.id, allowNaturalAp: natural, allowAppleRecovery: eatApples, useTeapot: teapot,
          }))}
        >
          仅重试跳过关卡（{retryableSkippedCount}）
        </Button>
      )}
      {resumable && (
        <Button
          size="2"
          color="gray"
          variant="soft"
          disabled={busy || exportingDiagnosticId === selectedWorkflow.id}
          onClick={() => void exportDiagnosticBundle()}
        >
          {exportingDiagnosticId === selectedWorkflow.id ? "导出中…" : "导出脱敏诊断包"}
        </Button>
      )}
    </Flex>

    {selectedWorkflow && <Text size="2" role="status">{selectedWorkflow.message}</Text>}
    {selectedWorkflow?.bondRotation && (selectedWorkflow.bondRotation.enabled || selectedWorkflow.bondRotation.rotations > 0) && (
      <Text size="1" color="gray">已换人 {selectedWorkflow.bondRotation.rotations} 次</Text>
    )}
    {Object.entries(selectedWorkflow?.bondRotation?.advice ?? {}).map(([slot, advice]) =>
      <Text key={slot} size="1" color="amber">{advice}</Text>)}
    {selectedWorkflowMode === "freeQueue" && selectedWorkflow?.chapters && selectedWorkflow.chapters.length > 0 && (
      <Flex gap="2" wrap="wrap" aria-label="多章进度分组">
        <Button
          type="button"
          size="1"
          variant={queueChapterFilter == null ? "solid" : "soft"}
          color="gray"
          onClick={() => setQueueChapterFilter(null)}
        >
          全部章节（{selectedWorkflow.chapters.length}）
        </Button>
        {selectedWorkflow.chapters.map(ch => {
          const active = queueChapterFilter === ch.chapterId;
          const doneCount = ch.completedQuests + ch.skippedQuests;
          const color = ch.status === "completed" || ch.status === "skipped"
            ? "green"
            : ch.status === "running"
              ? "purple"
              : ch.status === "paused"
                ? "amber"
                : "gray";
          return (
            <Button
              key={ch.chapterId}
              type="button"
              size="1"
              variant={active ? "solid" : "soft"}
              color={color}
              onClick={() => setQueueChapterFilter(active ? null : ch.chapterId)}
            >
              {ch.chapterName} {doneCount}/{ch.totalQuests}
              {ch.skippedNotZeroAp > 0 ? ` · 非0AP ${ch.skippedNotZeroAp}` : ""}
              {ch.skippedLocked + ch.skippedNotFound > 0 ? ` · 缺/锁 ${ch.skippedLocked + ch.skippedNotFound}` : ""}
            </Button>
          );
        })}
      </Flex>
    )}
    {!selectedWorkflow && tab === "free" && (
      <Text size="1" color="gray" role="status">
        {catalogBusy || planBusy
          ? "正在读取自由关卡清单…"
          : hasQueueSelection
            ? `已勾选 ${selectedQueueIds.length} 章共 ${selectedQueueQuestCount} 个自由关，开始后逐章核对，自动跳过已领、${natural ? "" : "要体力和"}未开放的关卡。`
            : `候选 ${plan?.quests.length ?? 0} 关，实际首通状态将在开始后逐关核对。`}
      </Text>
    )}
    {!selectedWorkflow && tab === "story" && (
      <Text size="1" color="gray" role="status">
        {storyCatalogBusy || storyPlanBusy
          ? "正在读取主线物语清单…"
          : storyChapterId > 0 && storyPlan
            ? canAutoRoute
              ? `本章共 ${storyPlan.quests.length} 节（合计 ${storyPlan.quartzTotal} 圣晶石${specialQuestIds.length > 0 ? `，含 ${specialQuestIds.length} 个特殊/高难关可自选队伍或暂停` : ""}）；可直接全自动按序寻路推进，或点任意节「从此节开始」。`
              : `参考清单共 ${storyPlan.quests.length} 节（合计 ${storyPlan.quartzTotal} 圣晶石${specialQuestIds.length > 0 ? `，含 ${specialQuestIds.length} 个特殊/高难关` : ""}）；开始后将按当前游戏列表逐阶段核对体力推进。`
            : `已收录 ${storyCatalog?.chapters.length ?? 0} 部常驻主线物语；可在上方切换参考章节，或直接在游戏打开列表后开始。`}
      </Text>
    )}

    <Box className="quest-scroll-list">
      {selectedWorkflow && (locked || tab !== "storyPush") ? (
        visibleWorkflowQuests.length > 0 ? visibleWorkflowQuests.map(quest => (
          <Flex key={quest.questId} gap="3" align="center" justify="between" py="2" className="quest-list-row">
            <Box className="quest-list-row-main">
              <Flex align="center" gap="2" wrap="wrap">
                {selectedWorkflowMode === "freeQueue" && quest.chapterName && (
                  <Badge size="1" color="gray" variant="soft">{quest.chapterName}</Badge>
                )}
                <Text as="span" size="2" weight="medium">{quest.title}</Text>
                {quest.specialQuest && <Badge size="1" color="amber" variant="soft">特殊关卡</Badge>}
                {quest.assignedTeamName && <Badge size="1" color="purple" variant="soft">队伍：{quest.assignedTeamName}</Badge>}
              </Flex>
              <Text as="div" size="1" color="gray">
                {quest.spot}
                {quest.completedRuns > 0 && ` · 本轮 ${quest.completedRuns} 场`}
                {quest.observedRemaining != null && ` · 剩余 ${quest.observedRemaining} 个进行度`}
              </Text>
              {quest.message && <Text as="div" size="1" color="gray">{quest.message}</Text>}
            </Box>
            <Badge
              className="quest-list-row-badge"
              color={
                quest.status === "completed"
                  ? "green"
                  : quest.status === "skipped"
                    ? (quest.skipReason === "userSkipped" || quest.skipReason === "notZeroAp" || quest.skipReason === "locked" || quest.skipReason === "chapterNotFound" ? "amber" : "green")
                    : quest.status === "paused"
                      ? "amber"
                      : "gray"
              }
            >
              {quest.status === "skipped" && quest.skipReason
                ? skipReasonLabels[quest.skipReason]
                : rowStatusLabels[quest.status]}
            </Badge>
          </Flex>
        )) : (
          <Box py="3">
            <Text as="div" size="2" color="gray">
              {selectedWorkflow.stage === "waitingAp"
                ? "回体后可重新核对并继续"
                : resumable
                  ? "当前已暂停，核对游戏画面后可点上方「重新核对并继续」"
                  : selectedWorkflow.stage === "stopped"
                    ? "当前流程已停止，可重新选择章节开始推进"
                    : selectedWorkflow.stage === "completed"
                      ? "当前列表推进已完成"
                      : "正在读取当前游戏画面的剧情关卡列表…"}
            </Text>
          </Box>
        )
      ) : tab === "free" ? (
        plan?.quests.map(quest => (
          <Flex key={quest.questId} gap="3" align="center" justify="between" py="2" className="quest-list-row">
            <Box className="quest-list-row-main">
              <Text as="div" size="2" weight="medium">{quest.name}</Text>
              <Text as="div" size="1" color="gray">
                {quest.spot}{quest.rewardCount != null && ` · 首通奖励 ${quest.rewardCount} 个圣晶石`}
              </Text>
            </Box>
            <Badge color="gray" className="quest-list-row-badge">待核对</Badge>
          </Flex>
        ))
      ) : tab === "storyPush" ? (
        mainStory.plan?.quests.map(quest => (
          <Flex key={quest.questId} gap="3" align="center" justify="between" py="2" wrap="wrap" className="quest-list-row">
            <Box className="quest-list-row-main">
              <Flex align="center" gap="2" wrap="wrap">
                <Text size="2" weight="medium">{quest.name}</Text>
                {quest.specialQuest && <Badge color="amber">高难 / 特殊战</Badge>}
                {quest.questId === (push.startFromQuestId ?? mainStory.plan?.quests[0]?.questId) && (
                  <Badge color="purple">起始节次</Badge>
                )}
              </Flex>
              <Text as="div" size="1" color="gray">
                {quest.ap == null ? "AP 待核对" : `预计 ${quest.ap} AP`}{quest.spot && ` · ${quest.spot}`}
              </Text>
              {quest.battleIntel && <QuestBattleIntelSummary intel={quest.battleIntel} compact />}
            </Box>
            {quest.specialQuest && (
              <StoryTeamOverride quest={quest} teams={savedNormalTeams} busy={busy}
                defaultLabel={push.pauseOnSpecialQuests ? "默认暂停" : "默认队伍"}
                overrides={push.questTeamOverrides ?? {}}
                onChange={overrides => setPush((current = initialPush) => ({ ...current, questTeamOverrides: overrides }))} />
            )}
          </Flex>
        ))
      ) : storyChapterId > 0 ? (
        storyPlan?.quests.map(quest => {
          const isStart = canAutoRoute && effectiveStartQuestId === quest.questId;
          const special = isSpecialStoryQuest(quest);
          return (
            <Flex key={quest.questId} gap="3" align="center" justify="between" py="2" className="quest-list-row">
              <Box className="quest-list-row-main">
                <Flex align="center" gap="2" wrap="wrap">
                  <Text as="span" size="2" weight="medium">{quest.name}</Text>
                  {special && (
                    <Badge size="1" color="amber" variant="soft">
                      {quest.battleIntel?.supportOnly ? "特殊关卡 · 固定助战" : "特殊关卡 · 可自选队伍"}
                    </Badge>
                  )}
                  {quest.battleIntel && quest.battleIntel.maxBreakBars >= 2 && (
                    <Badge size="1" color="purple" variant="soft">Break {quest.battleIntel.maxBreakBars}管</Badge>
                  )}
                  {quest.battleIntel && quest.battleIntel.restrictions.length > 0 && (
                    <Badge size="1" color="red" variant="soft">编队限制</Badge>
                  )}
                  {quest.noBattle && <Badge size="1" color="green" variant="soft">纯剧情</Badge>}
                  {!quest.noBattle && quest.recommendLv != null && (
                    <Badge size="1" color="gray" variant="soft">推荐 Lv.{quest.recommendLv}</Badge>
                  )}
                  {quest.noContinue && <Badge size="1" color="amber" variant="soft">不可续关</Badge>}
                </Flex>
                <Text as="div" size="1" color="gray">
                  {quest.spot && quest.spot !== "0" ? quest.spot : "章节入口"}
                  {quest.phaseCount != null && ` · ${quest.phaseCount} 阶段`}
                  {quest.rewardCount != null ? ` · 圣晶石 ×${quest.rewardCount}` : " · 必经剧情节"}
                </Text>
                {quest.battleIntel && <QuestBattleIntelSummary intel={quest.battleIntel} compact />}
              </Box>
              <Flex align="center" gap="2" wrap="wrap" justify="end">
                {canAutoRoute && special && (
                  <StoryTeamOverride quest={quest} teams={savedNormalTeams} busy={busy}
                    defaultLabel={multiStory && pauseOnSpecialQuests ? "默认暂停" : "默认队伍"}
                    overrides={questTeamOverrides} onChange={setQuestTeamOverrides} />
                )}
                {canAutoRoute ? (
                  isStart ? (
                    <Badge color="purple" variant="soft" className="quest-list-row-badge">起始节次</Badge>
                  ) : (
                    <Button size="1" variant="ghost" color="gray" onClick={() => setStartFromQuestId(quest.questId)}>
                      从此节开始
                    </Button>
                  )
                ) : (
                  <Badge color="gray" className="quest-list-row-badge">参考清单</Badge>
                )}
              </Flex>
            </Flex>
          );
        })
      ) : (
        storyCatalog?.chapters.map(chapter => {
          const chapterAuto = chapter.autoRouteMode === "gateList" || chapter.autoRouteMode === "singleMap";
          return (
            <Flex key={chapter.id} gap="3" align="center" justify="between" py="2" className="quest-list-row">
              <Box className="quest-list-row-main">
                <Flex align="center" gap="2" wrap="wrap">
                  <Text as="span" size="2" weight="medium">{chapter.name}</Text>
                  <Badge size="1" color={chapterAuto ? "purple" : "gray"} variant="soft">
                    {chapterAuto ? "支持全自动寻路" : "仅推当前列表"}
                  </Badge>
                </Flex>
                <Text as="div" size="1" color="gray">
                  {chapter.questCount} 关 · 合计 {chapter.quartzTotal} 圣晶石 · {chapter.gimmickNote}
                </Text>
              </Box>
              <Button size="1" variant="soft" onClick={() => setStoryChapterId(chapter.id)}>查看清单</Button>
            </Flex>
          );
        })
      )}
    </Box>
  </Flex>;
}

function StoryTeamOverride({ quest, teams, busy, overrides, onChange, defaultLabel = "默认队伍" }: {
  quest: ChapterClearQuest;
  teams: Project[];
  busy: boolean;
  overrides: Record<number, string>;
  onChange: (value: Record<number, string>) => void;
  defaultLabel?: string;
}) {
  return (
    <Select.Root size="1" value={overrides[quest.questId] ?? DEFAULT_TEAM_VALUE} disabled={busy}
      onValueChange={value => {
        const next = { ...overrides };
        if (value === DEFAULT_TEAM_VALUE) delete next[quest.questId];
        else next[quest.questId] = value;
        onChange(next);
      }}>
      <Select.Trigger aria-label={`${quest.name} 队伍`} style={{ maxWidth: 168 }} />
      <Select.Content position="popper" className="quest-story-menu">
        <Select.Item value={DEFAULT_TEAM_VALUE}>{defaultLabel}</Select.Item>
        <Select.Item value={SPECIAL_QUEST_PAUSE_TOKEN}>到本关暂停选队</Select.Item>
        {teams.map(team => (
          <Select.Item key={team.id} value={team.id}>指定：{team.name}</Select.Item>
        ))}
      </Select.Content>
    </Select.Root>
  );
}
