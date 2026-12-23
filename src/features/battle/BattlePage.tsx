import {
  MinusIcon,
  PlusIcon,
} from "@radix-ui/react-icons";
import {
  AlertDialog,
  Badge,
  Box,
  Button,
  CheckboxCards,
  SegmentedControl,
  Flex,
  Text,
  TextField,
} from "@radix-ui/themes";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { HelpTooltip } from "../../components/common/HelpTooltip";
import { OptionCardRadioGroup } from "../../components/common/OptionCardRadioGroup";
import { PageHeader } from "../../components/common/PageHeader";
import { SectionHeading } from "../../components/common/SectionHeading";
import { StopAfterRoundButton } from "../../components/common/StopAfterRoundButton";
import { TaskActionButton } from "../../components/common/TaskActionButton";
import { invoke } from "../../tauri";
import type { PendingBattleRoute } from "../../types/battleRoute";
import { isBattleRunActive, type BattleRunStatus } from "../../types/battleRunStatus";
import type {
  BattleApRecoveryItem,
  BattleRepeatMode,
  GrandClass,
  GrandClassDefinition,
  Project,
  ProjectCatalog
} from "../../types/project";
import type { Servant } from "../../types/servant";
import type { Server } from "../../types/server";
import {
  grandClassDefinition,
  validateGrandServants as grandServantsAreValid,
} from "../advanced/grandClassModel";
import { ProjectBar } from "../projects/ProjectBar";
import { AccountResourceSnapshot } from "./AccountResourceSnapshot";
import { ActivityQuestSettings, type ActivitySelectionState } from "./ActivityQuestSettings";
import { BattleMaintenanceSettings } from "./BattleMaintenanceSettings";
import { StormPodPopover } from "./StormPodPopover";
import { AP_RECOVERY_OPTIONS, EMPTY_AP_RECOVERY_ITEMS, UNLIMITED_AP_RECOVERY_LIMITS } from "./battleRecoveryOptions";
import type { BattleProjectDraft } from "./battleRunDraft";
import { applyDraftToProject, projectDraftFromProject } from "./battleRunDraft";
import { buildProjectRunConfig } from "./projectRunConfig";
import { resourceQuantity, useAccountResourceCounts } from "./useAccountResourceCounts";

export const MAX_AP_RECOVERY_LIMIT = 4_294_967_295;

const AP_RECOVERY_HELP_TEXT =
  "选中恢复道具后默认为无限使用；点击无限图标可设置本次运行的使用数量。某种道具达到上限后会继续尝试其他已选道具，全部达到上限后停止。已勾选的圣晶石始终最后使用。";

interface BattlePageProps {
  projects: Project[];
  projectCatalog: ProjectCatalog;
  grandClassDefinitions: GrandClassDefinition[];
  servants: Servant[];
  activeProjectId: string | null;
  onProjectSelect: (id: string) => void;
  onCreateProject: (
    name: string,
    advancedMode?: boolean,
    grandClass?: GrandClass,
    groupId?: string | null,
  ) => void;
  onRenameProject: (id: string, name: string) => void;
  onDuplicateProject: (id: string, name: string) => void;
  onDeleteProject: (id: string) => void;
  onCreateProjectGroup: (name: string) => Promise<void>;
  onRenameProjectGroup: (groupId: string, name: string) => Promise<void>;
  onDeleteProjectGroup: (groupId: string) => Promise<void>;
  onMoveProjectToGroup: (projectId: string, groupId: string | null) => Promise<void>;
  onReorderProjectGroups: (groupIds: string[]) => Promise<void>;
  onReorderProjectsInGroup: (groupId: string | null, projectIds: string[]) => Promise<void>;
  onOpenProjectSettings: () => void;
  beforeShare?: (projectId: string) => Promise<void>;
  onFormationImported?: (project: Project) => void;
  onUpdateProject: (project: Project) => Promise<void>;
  onProjectSaved?: (project: Project) => void;
  onBack: () => void;
  onOpenHome?: () => void;
  onAutomationStart?: (maxRuns: number | null) => void;
  onAutomationStartFailed?: () => void;
  onLogEntry?: (message: string) => void;
  battleRunStatus?: BattleRunStatus | null;
  server?: Server;
}

export function BattlePage({
  projects,
  projectCatalog,
  grandClassDefinitions,
  activeProjectId,
  onProjectSelect,
  onCreateProject,
  onRenameProject,
  onDuplicateProject,
  onDeleteProject,
  onCreateProjectGroup,
  onRenameProjectGroup,
  onDeleteProjectGroup,
  onMoveProjectToGroup,
  onReorderProjectGroups,
  onReorderProjectsInGroup,
  onOpenProjectSettings,
  beforeShare,
  onFormationImported,
  onUpdateProject,
  onProjectSaved,
  onBack,
  onOpenHome,
  onAutomationStart,
  onAutomationStartFailed,
  onLogEntry,
  battleRunStatus = null,
  server = "JP"
}: BattlePageProps) {
  const running = isBattleRunActive(battleRunStatus);
  const [rainbowConfirmOpen, setRainbowConfirmOpen] = useState(false);
  const [stopAfterCurrentRun, setStopAfterCurrentRun] = useState<number | null>(null);
  const activeRunStartedAt = battleRunStatus?.startedAtMs;
  const stopAfterCurrentRequested = running && stopAfterCurrentRun === activeRunStartedAt;
  const [draft, setDraft] = useState<BattleProjectDraft | null>(null);
  const [startError, setStartError] = useState<{ message: string; editGrand?: boolean } | null>(null);
  const [savingMaintenance, setSavingMaintenance] = useState(false);
  const [savingStormPod, setSavingStormPod] = useState(false);
  const resources = useAccountResourceCounts(`${server}:${activeProjectId ?? "none"}`);
  const [starting, setStarting] = useState(false);
  const startingRef = useRef(false);
  const [savingRunConfig, setSavingRunConfig] = useState(false);
  const savingRunConfigRef = useRef(0);
  const [activityState, setActivityState] = useState<ActivitySelectionState | null>(null);
  const activityStateRef = useRef<ActivitySelectionState | null>(null);
  const onActivityStateChange = useCallback((state: ActivitySelectionState) => {
    activityStateRef.current = state;
    setActivityState(state);
  }, []);
  useEffect(() => {
    if (!running) startingRef.current = false;
  }, [running]);
  const draftRef = useRef<BattleProjectDraft | null>(null);
  useEffect(() => {
    if (draftRef.current && draftRef.current.projectId !== activeProjectId) {
      draftRef.current = null;
    }
  }, [activeProjectId]);
  const handleProjectSelect = useCallback(
    (id: string) => {
      if (id !== activeProjectId) {
        draftRef.current = null;
        setDraft(null);
      }
      onProjectSelect(id);
    },
    [activeProjectId, onProjectSelect]
  );
  // A new attempt or project needs its own read, even when returning to the same team.
  const routeRequest = useMemo(() => (
    server === "CN" && !running && !starting ? { projectId: activeProjectId } : null
  ), [server, running, starting, activeProjectId]);
  const [routeSnapshot, setRouteSnapshot] = useState<{
    request: NonNullable<typeof routeRequest>;
    route: PendingBattleRoute | null;
    failed?: boolean;
  } | null>(null);
  const [bindPendingRoute, setBindPendingRoute] = useState(true);
  // A resolved null route allows manual start. An absent snapshot is still loading.
  const currentRoute = routeSnapshot?.request === routeRequest ? routeSnapshot : null;
  const routeLoading = routeRequest !== null && !currentRoute;
  useEffect(() => {
    if (!routeLoading) return;
    let current = true;
    void invoke<PendingBattleRoute | null>("get_pending_bond_route").then(route => {
      if (!current) return;
      setRouteSnapshot({ request: routeRequest, route });
      setBindPendingRoute(true);
    }).catch(error => {
      if (!current) return;
      console.error(error);
      setRouteSnapshot({ request: routeRequest, route: null, failed: true });
      setBindPendingRoute(true);
    });
    return () => { current = false; };
  }, [routeRequest, routeLoading]);
  const pendingRoute = currentRoute?.route;
  const savedActivity = server === "CN" ? projects.find(project => project.id === activeProjectId)?.activityQuest : null;
  const routeBlocked = !savedActivity && (routeLoading || (currentRoute?.failed && bindPendingRoute));
  const selectedRoute = !savedActivity && bindPendingRoute ? pendingRoute : null;
  const activeActivityState = activityState?.projectId === activeProjectId ? activityState : null;
  const activityBlocked = activeActivityState?.blocked || (savedActivity != null && !activeActivityState);
  const controlsBusy = running || starting || Boolean(activeActivityState?.busy) || savingStormPod;

  const selectedProject = projects.find((project) => project.id === activeProjectId) ?? null;
  const projectDraft = useMemo(
    () => (selectedProject ? projectDraftFromProject(selectedProject) : null),
    [selectedProject]
  );
  const activeDraft =
    selectedProject && draft?.projectId === selectedProject.id
      ? draft
      : projectDraft;
  const repeatMode = activeDraft?.repeatMode ?? "single";
  const repeatCount = activeDraft?.repeatCount ?? null;
  const apRecoveryItems = activeDraft?.apRecoveryItems ?? EMPTY_AP_RECOVERY_ITEMS;
  const apRecoveryLimits =
    activeDraft?.apRecoveryLimits ?? UNLIMITED_AP_RECOVERY_LIMITS;

  const saveProject = useCallback(
    (nextProject: Project) => {
      savingRunConfigRef.current += 1;
      setSavingRunConfig(true);
      onUpdateProject(nextProject).catch(console.error).finally(() => {
        savingRunConfigRef.current -= 1;
        setSavingRunConfig(savingRunConfigRef.current > 0);
      });
    },
    [onUpdateProject]
  );

  const validateGrandServants = useCallback(() => {
    if (selectedProject?.advancedMode !== true) return true;
    const definition = grandClassDefinition(grandClassDefinitions, selectedProject.grandClass);
    if (!definition || !grandServantsAreValid(selectedProject.grandServants ?? [], definition)) {
      setStartError({ message: definition?.validationMessage ?? "无法读取冠位职阶定义", editGrand: Boolean(definition) });
      return false;
    }
    return true;
  }, [grandClassDefinitions, selectedProject]);

  const updateSelectedProject = useCallback(
    (updater: (project: Project) => Project) => {
      if (!selectedProject || (activityStateRef.current?.projectId === selectedProject.id && activityStateRef.current.busy)) return;
      const baseProject =
        draftRef.current?.projectId === selectedProject.id
          ? applyDraftToProject(selectedProject, draftRef.current)
          : selectedProject;
      const nextProject = updater(baseProject);
      const nextDraft = projectDraftFromProject(nextProject);
      draftRef.current = nextDraft;
      setDraft(nextDraft);
      saveProject(nextProject);
    },
    [saveProject, selectedProject]
  );

  const startAutomation = useCallback(() => {
    const activity = activityStateRef.current;
    if (!selectedProject || running || startingRef.current || routeBlocked || savingMaintenance || savingStormPod
      || (server === "CN" && (activity?.projectId === selectedProject.id ? activity.blocked : selectedProject.activityQuest != null))) return;
    if (!validateGrandServants()) return;
    startingRef.current = true;
    setStarting(true);
    const latestDraft =
      draftRef.current?.projectId === selectedProject.id
        ? draftRef.current
        : projectDraftFromProject(selectedProject);
    const maxMissionRuns =
      latestDraft.repeatMode === "count" ? latestDraft.repeatCount : null;
    setRouteSnapshot(null);
    onAutomationStart?.(maxMissionRuns);

    const config = buildProjectRunConfig(selectedProject, {
      repeatMission: latestDraft.repeatMode === "infinite",
      maxMissionRuns,
      apRecoveryItems: latestDraft.apRecoveryItems,
      apRecoveryOrder: latestDraft.apRecoveryOrder,
      apRecoveryLimits: latestDraft.apRecoveryLimits,
    });

    invoke("start_automation", { config, ...(selectedRoute ? { routeToken: selectedRoute.token } : {}) }).then(() => { setStarting(false); }).catch((err) => {
      startingRef.current = false;
      setStarting(false);
      setRouteSnapshot(null);
      setStartError({ message: String(err) });
      onLogEntry?.(`启动失败: ${String(err)}`);
      onAutomationStartFailed?.();
    });
  }, [
    onAutomationStart,
    onAutomationStartFailed,
    onLogEntry,
    selectedProject,
    selectedRoute,
    routeBlocked,
    running,
    savingMaintenance,
    savingStormPod,
    server,
    validateGrandServants,
  ]);

  const handleStart = useCallback(() => {
    if (!selectedProject || controlsBusy || activityBlocked || routeBlocked || savingMaintenance) return;
    if (!validateGrandServants()) return;
    const latestDraft =
      draftRef.current?.projectId === selectedProject.id
        ? draftRef.current
        : projectDraftFromProject(selectedProject);
    if (latestDraft.apRecoveryItems.includes("rainbow")) {
      setRainbowConfirmOpen(true);
      return;
    }
    startAutomation();
  }, [activityBlocked, controlsBusy, routeBlocked, savingMaintenance, selectedProject, startAutomation, validateGrandServants]);

  const handleStop = useCallback(() => {
    invoke("stop_automation")
      .then(() => {
        onLogEntry?.("已请求停止自动化");
      })
      .catch(console.error);
  }, [onLogEntry]);

  const handleStopAfterCurrent = useCallback(() => {
    if (activeRunStartedAt == null) return;
    invoke("stop_automation_after_current")
      .then(() => {
        setStopAfterCurrentRun(activeRunStartedAt);
        onLogEntry?.("已设置：运行完当前轮次后停止");
      })
      .catch(console.error);
  }, [activeRunStartedAt, onLogEntry]);

  const handleRepeatModeChange = useCallback(
    (nextMode: BattleRepeatMode) => {
      if (!selectedProject || running) return;
      if (nextMode === "count") {
        updateSelectedProject((project) => ({
          ...project,
          repeatMission: true,
          repeatMode: "count",
          repeatCount: projectDraftFromProject(project).repeatCount ?? 1,
        }));
        return;
      }
      updateSelectedProject((project) => ({
        ...project,
        repeatMission: nextMode !== "single",
        repeatMode: nextMode,
        repeatCount: null,
      }));
    },
    [running, selectedProject, updateSelectedProject]
  );

  const setRepeatCountValue = useCallback(
    (nextCount: number) => {
      if (!selectedProject || running) return;
      const normalized = Math.max(1, Math.floor(nextCount));
      updateSelectedProject((project) => ({
        ...project,
        repeatMission: true,
        repeatMode: "count",
        repeatCount: normalized,
      }));
    },
    [running, selectedProject, updateSelectedProject]
  );

  const handleRepeatCountStep = useCallback(
    (delta: number) => {
      if (!selectedProject || running) return;
      updateSelectedProject((project) => {
        const currentCount = projectDraftFromProject(project).repeatCount ?? 1;
        return {
          ...project,
          repeatMission: true,
          repeatMode: "count",
          repeatCount: Math.max(1, Math.floor(currentCount + delta)),
        };
      });
    },
    [running, selectedProject, updateSelectedProject]
  );

  const handleRepeatCountInput = useCallback(
    (value: string) => {
      if (!value.trim()) return;
      const parsed = Number(value);
      if (!Number.isInteger(parsed) || parsed <= 0) return;
      setRepeatCountValue(parsed);
    },
    [setRepeatCountValue]
  );

  const enableRepeatCount = useCallback(() => {
    if (!selectedProject || running) return;
    updateSelectedProject((project) => ({
      ...project,
      repeatMission: true,
      repeatMode: "count",
      repeatCount: projectDraftFromProject(project).repeatCount ?? 1,
    }));
  }, [running, selectedProject, updateSelectedProject]);

  const setApRecoveryItems = useCallback(
    (
      itemsOrUpdater:
        | BattleApRecoveryItem[]
        | ((current: BattleApRecoveryItem[]) => BattleApRecoveryItem[])
    ) => {
      updateSelectedProject((project) => {
        const current = projectDraftFromProject(project);
        const nextItems =
          typeof itemsOrUpdater === "function"
            ? itemsOrUpdater(current.apRecoveryItems)
            : itemsOrUpdater;
        return {
          ...project,
          apRecoveryItems: AP_RECOVERY_OPTIONS.map((option) => option.value).filter((value) =>
            nextItems.includes(value)
          ),
          apRecoveryLimits: current.apRecoveryLimits,
        };
      });
    },
    [updateSelectedProject]
  );

  const setApRecoveryLimit = useCallback(
    (item: BattleApRecoveryItem, limit: number | null) => {
      if (!selectedProject || running) return;
      const normalized =
        limit == null
          ? null
          : Math.min(MAX_AP_RECOVERY_LIMIT, Math.max(1, Math.floor(limit)));
      updateSelectedProject((project) => {
        const current = projectDraftFromProject(project);
        return {
          ...project,
          apRecoveryItems: current.apRecoveryItems,
          apRecoveryLimits: {
            ...current.apRecoveryLimits,
            [item]: normalized,
          },
        };
      });
    },
    [running, selectedProject, updateSelectedProject]
  );

  const displayedRepeatCount = repeatCount ?? 1;
  const runProgressText =
    running && repeatMode === "count"
      ? `${battleRunStatus?.completedRuns ?? 0}/${battleRunStatus?.maxRuns ?? displayedRepeatCount}`
      : null;

  return (
    <Flex direction="column" className="battle-page workspace-page">
      <Box className="battle-topbar">
        <PageHeader title="运行设置" english="RUN SETTINGS" onBack={onBack} backDisabled={controlsBusy}><ProjectBar
          headerStyle
          beforeShare={beforeShare}
          onFormationImported={onFormationImported}
          projects={projects}
          projectCatalog={projectCatalog}
          grandClassDefinitions={grandClassDefinitions}
          activeProjectId={activeProjectId}
          disabled={controlsBusy}
          onProjectSelect={handleProjectSelect}
          onCreateProject={onCreateProject}
          onRenameProject={onRenameProject}
          onDuplicateProject={onDuplicateProject}
          onDeleteProject={onDeleteProject}
          onCreateProjectGroup={onCreateProjectGroup}
          onRenameProjectGroup={onRenameProjectGroup}
          onDeleteProjectGroup={onDeleteProjectGroup}
          onMoveProjectToGroup={onMoveProjectToGroup}
          onReorderProjectGroups={onReorderProjectGroups}
          onReorderProjectsInGroup={onReorderProjectsInGroup}
          onOpenProjectSettings={onOpenProjectSettings}
          onOpenHome={onOpenHome}
        /></PageHeader>
      </Box>

      {server === "CN" && selectedProject && <Flex justify="end" align="center" className="battle-resource-toolbar">
        <StormPodPopover
          project={selectedProject}
          compact
          disabled={running || starting || savingMaintenance || savingRunConfig || Boolean(activeActivityState?.busy)}
          onUpdate={onUpdateProject}
          onSavingChange={setSavingStormPod}
        />
      </Flex>}
      <Flex direction="column" className="battle-body battle-body-scroll">
        {server === "CN" && selectedProject && <ActivityQuestSettings
          key={`activity-${selectedProject.id}`}
          project={selectedProject}
          disabled={running || starting || savingMaintenance || savingRunConfig || savingStormPod}
          onUpdate={onUpdateProject}
          onStateChange={onActivityStateChange}
        />}
        <Box className="battle-panel battle-repeat-panel">
          <SectionHeading rail stacked english="REPEAT">重复任务</SectionHeading>
          <OptionCardRadioGroup
            indicator="diamond"
            value={repeatMode}
            className="battle-repeat-cards"
            disabled={controlsBusy || !selectedProject}
            onValueChange={(value) => handleRepeatModeChange(value as BattleRepeatMode)}
            options={[
              {
                value: "single",
                title: "不重复",
                description: "任务执行完毕后停止",
              },
              {
                value: "infinite",
                title: "无限",
                description: "无限重复执行任务",
                accessory: <span className="battle-repeat-symbol">∞</span>,
              },
              {
                value: "count",
                title: "设置次数",
                description: "按指定次数执行任务",
                className: "battle-repeat-card-count",
                onSelect: enableRepeatCount,
                accessory: (
                  <div className="battle-repeat-counter" aria-label="重复次数">
                    <Button
                      color="indigo"
                      disabled={controlsBusy || !selectedProject || displayedRepeatCount <= 1}
                      aria-label="减少重复次数"
                      onClick={(event) => {
                        event.stopPropagation();
                        handleRepeatCountStep(-1);
                      }}
                    >
                      <MinusIcon width={15} height={15} />
                    </Button>
                    {runProgressText != null ? (
                      <Text
                        className="battle-counter-progress"
                        aria-label={`运行进度 ${runProgressText}`}
                      >
                        {runProgressText}
                      </Text>
                    ) : (
                      <TextField.Root
                        className="battle-counter-value"
                        type="number"
                        min="1"
                        step="1"
                        variant="soft"
                        radius="none"
                        inputMode="numeric"
                        aria-label="重复次数"
                        value={displayedRepeatCount}
                        disabled={controlsBusy || !selectedProject}
                        onClick={(event) => event.stopPropagation()}
                        onChange={(event) => handleRepeatCountInput(event.target.value)}
                      />
                    )}
                    <Button
                      disabled={controlsBusy || !selectedProject}
                      color="indigo"
                      aria-label="增加重复次数"
                      onClick={(event) => {
                        event.stopPropagation();
                        handleRepeatCountStep(1);
                      }}
                    >
                      <PlusIcon width={15} height={15} />
                    </Button>
                  </div>
                ),
              },
            ]}
          />
        </Box>

        <Box className="battle-panel">
          {(() => {
            const allAppleItems: BattleApRecoveryItem[] = ["gold", "silver", "bronze", "copper"];
            const allApplesSelected = allAppleItems.every((item) => apRecoveryItems.includes(item));
            const toggleAllApples = () => {
              setApRecoveryItems((current) => {
                const keepRainbow = current.includes("rainbow");
                const currentAllSelected = allAppleItems.every((item) => current.includes(item));
                if (currentAllSelected) {
                  return keepRainbow ? ["rainbow"] : [];
                }
                return keepRainbow ? [...allAppleItems, "rainbow"] : [...allAppleItems];
              });
            };
            return (
              <>
                <SectionHeading
                  rail
                  stacked
                  english="AP RECOVERY"
                  accessory={
                    <HelpTooltip
                      ariaLabel="行动力恢复说明"
                      content={AP_RECOVERY_HELP_TEXT}
                    />
                  }
                >
                  行动力恢复
                </SectionHeading>
                <Flex align="center" justify="between" wrap="wrap" gap="2">
                  <AccountResourceSnapshot {...resources} />
                  {selectedProject && (
                    <Flex align="center" justify="end" wrap="wrap" gap="2" className="battle-recovery-actions">
                      {apRecoveryItems.length === 0 ? (
                        <Badge size="1" radius="full" color="amber" variant="soft">未勾选苹果（体力不足将停止）</Badge>
                      ) : (
                        <Badge size="1" radius="full" color="gray" variant="soft">已勾选 {apRecoveryItems.length} 项</Badge>
                      )}
                      <Button
                        type="button"
                        size="1"
                        variant={allApplesSelected ? "outline" : "solid"}
                        className="battle-recovery-quick-action"
                        disabled={controlsBusy || !selectedProject}
                        onClick={toggleAllApples}
                      >
                        {allApplesSelected ? "清空苹果" : "一键勾选全部苹果（不含圣晶石）"}
                      </Button>
                    </Flex>
                  )}
                </Flex>
                <CheckboxCards.Root
                  value={apRecoveryItems}
                  className="battle-recovery-cards"
                  disabled={controlsBusy || !selectedProject}
                  onValueChange={(items) => setApRecoveryItems(items as BattleApRecoveryItem[])}
                >
                  {AP_RECOVERY_OPTIONS.map((option) => {
                    const checked = apRecoveryItems.includes(option.value);
                    const limit = apRecoveryLimits[option.value];
                    return (
                      <div
                        className={`battle-recovery-option ${checked ? "is-selected" : ""} ${checked && limit != null ? "is-limited" : ""
                          }`}
                        key={option.value}
                      >
                        <CheckboxCards.Item
                          value={option.value}
                          className="battle-recovery-card"
                          aria-label={`${option.label} ${option.recoveryLabel}`}
                        >
                          <img src={option.imageSrc} alt="" className="battle-recovery-image" />
                          <Text size="3" weight="bold">{option.label}</Text>
                          <Text size="2" weight="bold" className="battle-recovery-amount">
                            {option.recoveryLabel}
                          </Text>
                          <Text size="1" className="battle-recovery-balance" aria-label={`${option.label}余量`}>余量 {resourceQuantity(resources.snapshot?.status === "available" ? resources.snapshot.counts[option.balanceKey] : null)}</Text>
                        </CheckboxCards.Item>
                        {checked && (
                          <div className="battle-recovery-limit" aria-label={`${option.label}使用限制`}>
                            <div className="battle-recovery-limit-modes">
                              <button
                                type="button"
                                className={`battle-recovery-infinity ${limit == null ? "is-active" : ""}`}
                                disabled={controlsBusy || !selectedProject}
                                aria-pressed={limit == null}
                                aria-label={limit == null ? `${option.label}无限使用` : `${option.label}当前限量使用，点击改为无限`}
                                onClick={() => { if (limit != null) setApRecoveryLimit(option.value, null); }}
                              >∞ 无限</button>
                              <button
                                type="button"
                                className={`battle-recovery-infinity ${limit != null ? "is-active" : ""}`}
                                disabled={controlsBusy || !selectedProject}
                                aria-pressed={limit != null}
                                aria-label={limit == null ? `${option.label}当前无限使用，点击设置数量` : `${option.label}数量使用`}
                                onClick={() => { if (limit == null) setApRecoveryLimit(option.value, 1); }}
                              >数量</button>
                            </div>
                            {limit != null && (
                              <div className="battle-recovery-counter">
                                <Button
                                  color="indigo"
                                  disabled={controlsBusy || !selectedProject || limit <= 1}
                                  aria-label={`减少${option.label}使用数量`}
                                  onClick={() => setApRecoveryLimit(option.value, limit - 1)}
                                >
                                  <MinusIcon width={15} height={15} />
                                </Button>
                                <TextField.Root
                                  className="battle-recovery-counter-value"
                                  type="number"
                                  min="1"
                                  max={String(MAX_AP_RECOVERY_LIMIT)}
                                  step="1"
                                  variant="soft"
                                  radius="none"
                                  inputMode="numeric"
                                  aria-label={`${option.label}使用数量`}
                                  value={limit}
                                  disabled={controlsBusy || !selectedProject}
                                  onChange={(event) => {
                                    const parsed = Number(event.target.value);
                                    if (Number.isInteger(parsed) && parsed > 0) {
                                      setApRecoveryLimit(option.value, parsed);
                                    }
                                  }}
                                />
                                <Button
                                  color="indigo"
                                  disabled={
                                    controlsBusy ||
                                    !selectedProject ||
                                    limit >= MAX_AP_RECOVERY_LIMIT
                                  }
                                  aria-label={`增加${option.label}使用数量`}
                                  onClick={() => setApRecoveryLimit(option.value, limit + 1)}
                                >
                                  <PlusIcon width={15} height={15} />
                                </Button>
                              </div>
                            )}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </CheckboxCards.Root>
                <div className="battle-recovery-order">
                  <SegmentedControl.Root
                    size="1"
                    aria-label="苹果使用顺序"
                    className="battle-recovery-order-control"
                    value={activeDraft?.apRecoveryOrder ?? "largeFirst"}
                    disabled={controlsBusy || !selectedProject || apRecoveryItems.length === 0}
                    onValueChange={(value) => {
                      if (value === "largeFirst" || value === "smallFirst") {
                        updateSelectedProject(project => ({ ...project, apRecoveryOrder: value }));
                      }
                    }}
                  >
                    <SegmentedControl.Item value="largeFirst">大苹果优先<wbr />（金→银→青铜→赤铜）</SegmentedControl.Item>
                    <SegmentedControl.Item value="smallFirst">小苹果优先<wbr />（赤铜→青铜→银→金）</SegmentedControl.Item>
                  </SegmentedControl.Root>
                  {selectedProject && apRecoveryItems.length === 0 && (
                    <Text size="1" color="gray" as="div" className="battle-recovery-order-hint">
                      勾选苹果后可设置使用顺序
                    </Text>
                  )}
                </div>
              </>
            );
          })()}
        </Box>
        {server === "CN" && selectedProject && <BattleMaintenanceSettings
          key={`maintenance-${selectedProject.id}`}
          project={selectedProject}
          disabled={controlsBusy || savingRunConfig}
          onUpdate={onUpdateProject}
          onProjectSaved={onProjectSaved}
          onSavingChange={setSavingMaintenance}
        />}
      </Flex>

      <Flex justify="end" align="center" className="battle-footer" gap="3">
        {!savedActivity && currentRoute?.failed && (
          <Flex align="center" gap="2">
            <Text size="2">{bindPendingRoute ? "关卡绑定读取失败" : "本次任务不关联返关路线"}</Text>
            <Button size="1" variant="ghost" onClick={() => setRouteSnapshot(null)}>重新读取</Button>
            {bindPendingRoute && (
              <Button size="1" variant="ghost" color="gray" onClick={() => setBindPendingRoute(false)}>不关联此关卡</Button>
            )}
          </Flex>
        )}
        {!running && savedActivity && pendingRoute && (
          <Text size="1" color="gray" style={{ flex: 1, minWidth: 0, overflowWrap: "anywhere" }}>
            本次使用队伍选关；不关联此前的「{pendingRoute.title}」路线
          </Text>
        )}
        {!running && !savedActivity && pendingRoute && (
          <Flex direction="column" align="end" gap="1" style={{ minWidth: 0, flex: 1 }}>
            <Text size="2" weight="medium" style={{ overflowWrap: "anywhere", textAlign: "right" }}>
              {bindPendingRoute ? `${pendingRoute.awaitingEntry ? "待进入关卡" : "本次关卡"}：${pendingRoute.title}` : "本次任务不关联返关路线"}
            </Text>
            <Button size="1" variant="ghost" color="gray" disabled={controlsBusy} onClick={() => setBindPendingRoute(value => !value)}>
              {bindPendingRoute ? "不关联此关卡" : `关联「${pendingRoute.title}」`}
            </Button>
          </Flex>
        )}
        <Flex align="center" justify="end" className={`battle-task-actions${!running && selectedRoute ? " battle-task-actions-route" : ""}`}>
          {running && (
            <>
              <StopAfterRoundButton selected={stopAfterCurrentRequested} onClick={handleStopAfterCurrent} />
              <span className="battle-task-action-divider" aria-hidden="true" />
            </>
          )}
          <TaskActionButton
            running={running}
            label={!running && selectedRoute ? `开始「${selectedRoute.title}」` : undefined}
            disabled={!running && (!selectedProject || savingMaintenance || controlsBusy || routeBlocked || Boolean(activityBlocked))}
            onClick={running ? handleStop : handleStart}
          />
        </Flex>
      </Flex>

      <AlertDialog.Root open={rainbowConfirmOpen} onOpenChange={setRainbowConfirmOpen}>
        <AlertDialog.Content maxWidth="420px">
          <AlertDialog.Title>确认开始任务</AlertDialog.Title>
          <AlertDialog.Description size="2">
            当前已勾选圣晶石。开始后若行动力不足，自动化可能会消耗圣晶石补充行动力。确认继续开始吗？
          </AlertDialog.Description>
          <Flex justify="end" gap="3" mt="4">
            <AlertDialog.Cancel>
              <Button type="button" variant="soft" color="gray">
                取消
              </Button>
            </AlertDialog.Cancel>
            <AlertDialog.Action>
              <Button
                type="button"
                color="red"
                disabled={routeBlocked}
                onClick={() => {
                  setRainbowConfirmOpen(false);
                  startAutomation();
                }}
              >
                确认开始
              </Button>
            </AlertDialog.Action>
          </Flex>
        </AlertDialog.Content>
      </AlertDialog.Root>

      <AlertDialog.Root open={startError != null} onOpenChange={(open) => {
        if (!open) setStartError(null);
      }}>
        <AlertDialog.Content maxWidth="420px">
          <AlertDialog.Title>无法开始战斗</AlertDialog.Title>
          <AlertDialog.Description size="2">
            {startError?.message}
          </AlertDialog.Description>
          <Flex justify="end" gap="3" mt="4">
            {startError?.editGrand && <AlertDialog.Action>
              <Button type="button" variant="soft" onClick={() => { setStartError(null); onBack(); }}>
                检查冠位配置
              </Button>
            </AlertDialog.Action>}
            <AlertDialog.Action>
              <Button type="button" onClick={() => setStartError(null)}>
                知道了
              </Button>
            </AlertDialog.Action>
          </Flex>
        </AlertDialog.Content>
      </AlertDialog.Root>
    </Flex>
  );
}
