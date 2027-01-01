import { Box, Flex, Spinner, Text } from "@radix-ui/themes";
import type { UpdateCheckPreferences } from "./types/applicationUpdate";
import { Suspense, useCallback, useEffect, useRef, useState, useSyncExternalStore, type SetStateAction } from "react";
import teapotIcon from "./assets/teapot.png";
import { LazyPageErrorBoundary } from "./components/common/LazyPageErrorBoundary";
import { retryableLazy } from "./utils/retryableLazy";
import { ObservatoryBackground } from "./components/common/ObservatoryBackground";
import { PageHeader } from "./components/common/PageHeader";
import { TaskActionButton } from "./components/common/TaskActionButton";
import { featureToggles } from "./featureToggles";
import type { AppProps, View } from "./features/app/appTypes";
import { useAppAutomationSubscriptions } from "./features/app/useAppAutomationSubscriptions";
import { useAppCatalogs } from "./features/app/useAppCatalogs";
import { SettingsLockedReasonContext, useAppMenuEvents, useNavigationLocks } from "./features/app/useAppMenuEvents";
import { useAppRunEvents } from "./features/app/useAppRunEvents";
import { useAppTools, type UpdateCheckNotice } from "./features/app/useAppTools";
import { useProjectWorkspace } from "./features/app/useProjectWorkspace";
import { BattlePage } from "./features/battle/BattlePage";
import { StormPodPopover } from "./features/battle/StormPodPopover";
import { TeamVerificationDialog } from "./features/battle/TeamVerificationDialog";
import { useChaldeaAccountSnapshot } from "./features/chaldea/useChaldeaAccountSnapshot";
import { DeviceResolutionDialog } from "./features/device-resolution/DeviceResolutionDialog";
import { HomePage } from "./features/home/HomePage";
import { StartupWelcomeGuide } from "./features/home/WelcomeGuideDialog";
import { WorkshopTopNav } from "./features/navigation/WorkshopTopNav";
import type { WorkshopCompanionSettings } from "./features/settings/SettingsBasicPage";
import { ProjectBar } from "./features/projects/ProjectBar";
import { ProjectSettingsDialog } from "./features/projects/ProjectSettingsDialog";
import { ProjectSaveQueue } from "./features/projects/projectSaveQueue";
import { WorkflowDock } from "./features/workflows/WorkflowDock";
import { SelfCheckDialog } from "./features/settings/SelfCheckDialog";
import type { SettingsSection } from "./features/settings/SettingsPage";
import { projectThresholdScope, waitForThresholdWrites } from "./features/settings/recognitionThresholdQueue";
import { SetupPage } from "./features/setup/SetupPage";
import { StatusBar } from "./features/status/StatusBar";
import { UpdateReminderBanner } from "./features/status/UpdateReminderBanner";
import { ApNoticePopover } from "./features/team/ApNoticePopover";
import { ContentGrid } from "./features/team/ContentGrid";
import { NoTeam } from "./features/team/NoTeam";
import { FormationNavigationWheel } from "./features/team/FormationNavigationWheel";
import { MysticCodeSelector } from "./features/team/MysticCodeSelector";

const CommandEditor = retryableLazy(() => import("./features/battle/CommandEditor").then(m => ({ default: m.CommandEditor })));
const ChaldeaSyncPage = retryableLazy(() => import("./features/chaldea/ChaldeaSyncPage").then(m => ({ default: m.ChaldeaSyncPage })));
const CraftEssenceEnhancementPage = retryableLazy(() => import("./features/craft-essence-enhancement/CraftEssenceEnhancementPage").then(m => ({ default: m.CraftEssenceEnhancementPage })));
const DebugPage = retryableLazy(() => import("./features/debug/DebugPage").then(m => ({ default: m.DebugPage })));
const EnhancementPage = retryableLazy(() => import("./features/enhancement/EnhancementPage").then(m => ({ default: m.EnhancementPage })));
const FriendPointSummonPage = retryableLazy(() => import("./features/friend-point-summon/FriendPointSummonPage").then(m => ({ default: m.FriendPointSummonPage })));
const LotteryDrawPage = retryableLazy(() => import("./features/lottery-draw/LotteryDrawPage").then(m => ({ default: m.LotteryDrawPage })));
const PacketCapturePage = retryableLazy(() => import("./features/packet-capture/PacketCapturePage").then(m => ({ default: m.PacketCapturePage })));
const QuestGuide = retryableLazy(() => import("./features/quests/QuestGuide").then(m => ({ default: m.QuestGuide })));
const RankUpQuestPage = retryableLazy(() => import("./features/rank-up-quest/RankUpQuestPage").then(m => ({ default: m.RankUpQuestPage })));
const SchedulerPage = retryableLazy(() => import("./features/scheduler/SchedulerPage").then(m => ({ default: m.SchedulerPage })));
const SettingsPage = retryableLazy(() => import("./features/settings/SettingsPage").then(m => ({ default: m.SettingsPage })));

const lazyPageFallback = (
  <Flex align="center" justify="center" style={{ flex: 1, minHeight: 200 }}>
    <Spinner size="3" />
  </Flex>
);
import {
  type OperationLogEntry
} from "./operationLog";
import { invoke, listen } from "./tauri";
import { useRunNoticeSound } from "./features/status/useRunNoticeSound";
import {
  DEFAULT_BATTLE_START_PANEL,
  type BattleStartPanel,
  type SkillEditorLayout
} from "./types/appUiSettings";
import type { RunRequest } from "./types/automation";
import type { PendingBattleRoute } from "./types/battleRoute";
import {
  isBattleRunActive,
  type BattleDailyStatistics,
  type BattleRunStatus
} from "./types/battleRunStatus";
import type { ChapterClearWorkflow, MainStoryPushOptions } from "./types/chapterClear";
import type { CraftEssence } from "./types/craftEssence";
import type { EmberContinuationDraft } from "./types/emberWorkflow";
import type { MysticCode } from "./types/mysticCode";
import type {
  GrandClassDefinition,
  Project,
  ProjectCatalog
} from "./types/project";
import type { SelfCheckStatus } from "./types/selfCheck";
import type { Servant } from "./types/servant";
import type { Server } from "./types/server";

function App({
  theme,
  themePreference,
  onThemeChange,
  colorTheme,
  colorThemeError,
  onColorThemeReload,
  onColorThemeChange,
  showWorkshopCompanion = true,
  onShowWorkshopCompanionChange,
  mysticCodeGender = "female",
  onMysticCodeGenderChange = () => { },
  startupReady = true
}: AppProps & WorkshopCompanionSettings) {
  const [projectWrites] = useState(() => new ProjectSaveQueue(
    project => invoke<Project>("update_project", { project }),
  ));
  const projects = useSyncExternalStore(projectWrites.subscribe, projectWrites.snapshot);
  const waitForProject = useCallback(async (projectId: string) => {
    await waitForThresholdWrites(projectThresholdScope(projectId));
    return projectWrites.wait(projectId);
  }, [projectWrites]);
  const beforeFormationShare = useCallback(async (projectId: string) => {
    await waitForProject(projectId);
  }, [waitForProject]);
  const [commandBusy, setCommandBusy] = useState(false);
  const [taskBusy, setTaskBusy] = useState(false);
  const {
    settingsLockedReason, isNavigationLocked, isCaptureLocked,
    handlePacketCaptureNavigationLockChange, handleSetupNavigationLockChange, handleSettingsNavigationLockChange,
  } = useNavigationLocks();
  const navigationLocked = settingsLockedReason !== undefined;
  const [emberQuery, setEmberQuery] = useState<string>();
  const [chapterClearRequest, setChapterClearRequest] = useState(0);
  const [storyPushDrafts, setStoryPushDrafts] = useState(() => new Map<string, MainStoryPushOptions>());
  useRunNoticeSound();
  // The editor unmounts the chapter panel, so profile changes must be
  // observed here even if the new profile reuses the same project ids.
  useEffect(() => {
    const subscription = listen("profile-changed", () => setStoryPushDrafts(new Map()));
    return () => { void subscription.then(stop => stop()).catch(() => {}); };
  }, []);
  const [emberContinuation, setEmberContinuation] = useState<EmberContinuationDraft>();
  const [view, setView] = useState<View>("home");
  const [openCalculator, setOpenCalculator] = useState(false);
  const [server, setServer] = useState<Server | null>(null);
  const handleServerChange = useCallback((next: Server) => {
    setServer(next);
    if (next !== "CN") {
      setStoryPushDrafts(new Map());
      setView(current => current === "questGuide" || current === "scheduler" ? "home" : current);
    }
  }, []);

  const openChapterClear = () => {
    setEmberQuery(undefined);
    setEmberContinuation(undefined);
    // Re-entering from the search tab must also select chapter clear.
    setChapterClearRequest(request => request + 1);
    setView("questGuide");
  };

  const openQuestSearch = (query?: string, draft?: EmberContinuationDraft) => {
    setChapterClearRequest(0);
    setEmberQuery(query);
    setEmberContinuation(draft);
    setView("questGuide");
  };
  const [homeMasterFigureId, setHomeMasterFigureId] = useState(470);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const handleOpenPacketCapture = useCallback(() => {
    if (isCaptureLocked()) return;
    setSettingsOpen(false);
    setView("packetCapture");
  }, [isCaptureLocked]);
  const [projectSettingsOpen, setProjectSettingsOpen] = useState(false);
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("basic");
  const [activeProjectId, setActiveProjectId] = useState<string | null>(null);
  const activeProjectIdRef = useRef<string | null>(null);
  const projectRefreshIdRef = useRef(0);
  const [projectCatalog, setProjectCatalog] = useState<ProjectCatalog>({
    schemaVersion: 1,
    groups: [],
    ungroupedProjectIds: [],
  });
  const [grandClassDefinitions, setGrandClassDefinitions] = useState<GrandClassDefinition[]>([]);
  const [servants, setServants] = useState<Servant[]>([]);
  const [craftEssences, setCraftEssences] = useState<CraftEssence[]>([]);
  const [mysticCodes, setMysticCodes] = useState<MysticCode[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [setupChecking, setSetupChecking] = useState(true);
  const [setupReady, setSetupReady] = useState(false);
  const handleSetupReady = useCallback(() => setSetupReady(true), []);
  const { snapshot: accountSnapshot, refresh: refreshAccountSnapshot } = useChaldeaAccountSnapshot(setupReady);
  const [assetsRefreshKey, setAssetsRefreshKey] = useState(0);
  const [operationLogs, setOperationLogs] = useState<OperationLogEntry[]>([]);
  const [bottomPanel, setBottomPanel] = useState<BattleStartPanel | "updateLog">("none");
  const [battleRunStatus, setBattleRunStatus] = useState<BattleRunStatus | null>(null);
  const topNavigationLocked = navigationLocked || taskBusy || commandBusy || isBattleRunActive(battleRunStatus);
  const [battleDailyStatistics, setBattleDailyStatistics] =
    useState<BattleDailyStatistics | null>(null);
  const [skillEditorLayout, setSkillEditorLayout] = useState<SkillEditorLayout>("guided");
  const [battleStartPanel, setBattleStartPanel] = useState<BattleStartPanel>(
    DEFAULT_BATTLE_START_PANEL
  );
  const [updateInstalling, setUpdateInstalling] = useState(false);
  const [updateProgressText, setUpdateProgressText] = useState<string | null>(null);
  const [updateInstallError, setUpdateInstallError] = useState<string | null>(null);
  const [updateCheckNotice, setUpdateCheckNotice] = useState<UpdateCheckNotice>(null);
  const [selfCheckOpen, setSelfCheckOpen] = useState(false);
  const [deviceResolutionOpen, setDeviceResolutionOpen] = useState(false);
  const [selfCheckLoading, setSelfCheckLoading] = useState(false);
  const [selfCheckStatus, setSelfCheckStatus] = useState<SelfCheckStatus | null>(null);
  const [selfCheckError, setSelfCheckError] = useState<string | null>(null);
  const automationListenerGenerationRef = useRef(0);

  const {
    appendOperationLog,
    handleAutomationStart,
    handleBattleAutomationStart,
    handleBattleAutomationStartFailed,
    handleBattleRunStatusOpenChange,
    handleOperationLogOpenChange,
    handleStandaloneAutomationStart,
    handleStopBattle,
    handleUpdateLogOpenChange,
    refreshBattleDailyStatistics
  } = useAppRunEvents({
    battleStartPanel,
    setBattleDailyStatistics,
    setBattleRunStatus,
    setBottomPanel,
    setOperationLogs,
    startupReady,
  });

  const {
    availableUpdate, checkForUpdates, handleInstallUpdate, retryWhenOnlineRef,
    updateCheckMode, manualCheck, clearManualReminder, snoozedVersion, setSnoozedVersion, runSelfCheck, saveAdbScreenshot,
  } = useAppTools({
    appendOperationLog,
    handleOperationLogOpenChange,
    handleUpdateLogOpenChange,
    setSelfCheckError,
    setSelfCheckLoading,
    setSelfCheckOpen,
    setSelfCheckStatus,
    setUpdateCheckNotice,
    setUpdateInstallError,
    setUpdateInstalling,
    setUpdateProgressText,
  });

  const updateChecking = updateCheckMode !== null;

  useAppAutomationSubscriptions({
    appendOperationLog,
    automationListenerGenerationRef,
    refreshBattleDailyStatistics,
    setBattleRunStatus,
    startupReady,
  });

  const handleOpenSettings = useCallback(() => {
    if (isNavigationLocked()) return;
    setSettingsSection("basic");
    setSettingsOpen(true);
  }, [isNavigationLocked]);

  const { preferences, setPreferences } = useAppMenuEvents({
    appendOperationLog,
    retryWhenOnlineRef,
    clearManualReminder,
    handleOpenSettings,
    checkForUpdates,
    handleOpenPacketCapture,
    isNavigationLocked,
    runSelfCheck,
    saveAdbScreenshot,
    setDeviceResolutionOpen,
    setSettingsOpen,
    setSettingsSection,
  });

  const skipUpdate = async (version: string) => {
    try {
      const saved = await invoke<UpdateCheckPreferences>("dismiss_update_reminder", { version });
      setPreferences(saved);
      clearManualReminder(version);
      handleUpdateLogOpenChange(false);
    } catch (err) {
      appendOperationLog(`跳过版本失败：${String(err)}`, "warn");
    }
  };

  useAppCatalogs({
    assetsRefreshKey,
    server,
    setAssetsRefreshKey,
    setCraftEssences,
    setError,
    setHomeMasterFigureId,
    setLoading,
    setMysticCodes,
    setServants,
    setSetupChecking,
    setSetupReady,
    setupReady,
    startupReady,
  });

  const {
    activeProject,
    handleClearSupportServant,
    handleCreateProject,
    handleCreateProjectGroup,
    handleDeleteProject,
    handleDeleteProjectGroup,
    handleDeleteSlotServant,
    handleDuplicateProject,
    handleMoveProjectToGroup,
    handleProjectSelect,
    handleRenameProject,
    handleRenameProjectGroup,
    handleReorderProjectGroups,
    handleReorderProjectsInGroup,
    handleSaveProjectThreshold,
    handleFormationChange,
    handleUpdateOwnedGrandSlot,
    handleUpdateProject,
    loadProjects,
    partyLineup,
    partyMembers,
    partyServantIds,
    projectError,
    projectsLoaded,
    refreshProjectCatalog,
    refreshProjects,
    slots
  } = useProjectWorkspace({
    activeProjectId,
    activeProjectIdRef,
    craftEssences,
    projectRefreshIdRef,
    projectWrites,
    projects,
    servants,
    setActiveProjectId,
    setBattleStartPanel,
    setGrandClassDefinitions,
    setProjectCatalog,
    setSkillEditorLayout,
    startupReady,
  });

  const unsavedEdit = projectWrites.failure(activeProjectId);
  const draftKey = JSON.stringify([server, activeProject?.id ?? null]);
  const storyPushDraft = storyPushDrafts.get(draftKey);
  const setStoryPushDraft = useCallback((update: SetStateAction<MainStoryPushOptions | undefined>) => {
    setStoryPushDrafts(previous => {
      const current = previous.get(draftKey);
      const next = typeof update === "function" ? update(current) : update;
      if (next === current) return previous;
      const drafts = new Map(previous);
      if (next) drafts.set(draftKey, next);
      else drafts.delete(draftKey);
      return drafts;
    });
  }, [draftKey]);

  const handleGotoRunSettings = useCallback(() => {
    if (!activeProject || commandBusy) return;
    setView("battle");
  }, [activeProject, commandBusy]);

  const handleProjectsImported = useCallback((importedProjects: Project[]) => {
    void refreshProjects()
      .then(() => {
        const firstImported = importedProjects[0];
        if (firstImported) {
          handleProjectSelect(firstImported.id);
        }
      })
      .catch(console.error);
  }, [handleProjectSelect, refreshProjects]);

  const handleFormationImported = useCallback((project: Project) => {
    projectWrites.add(project);
    handleProjectSelect(project.id);
    setSettingsOpen(false);
    setView("team");
    void refreshProjectCatalog().catch(console.error);
  }, [handleProjectSelect, projectWrites, refreshProjectCatalog]);

  const handleOpenDebug = useCallback(() => {
    if (!featureToggles.cvDebug || isNavigationLocked()) return;
    setView("debug");
  }, [isNavigationLocked]);

  const handleOpenCraftEssenceEnhancement = useCallback(() => {
    if (!featureToggles.craftEssenceEnhancement) return;
    setView("craftEssenceEnhancement");
  }, []);

  const handleOpenFriendPointSummon = useCallback(() => {
    if (!featureToggles.friendPointSummon) return;
    setView("friendPointSummon");
  }, []);

  const handleOpenRankUpQuest = useCallback(() => {
    if (!featureToggles.rankUpQuest) return;
    setView("rankUpQuest");
  }, []);

  const handleOpenProjectSettings = useCallback(() => {
    if (!activeProject) return;
    setProjectSettingsOpen(true);
  }, [activeProject]);

  // After the runner exits we return to the team page (the start of
  // the linear flow) rather than to "config", which no longer exists.
  const handleBackToConfig = useCallback(() => {
    setView("team");
  }, []);

  const handleOpenHome = useCallback(() => {
    if (isNavigationLocked()) return;
    setView("home");
  }, [isNavigationLocked]);

  const handleSelectHomeFigure = useCallback(async (id: number) => {
    const savedId = await invoke<number>("set_home_master_figure_id", { id });
    setHomeMasterFigureId(savedId);
  }, []);

  const handleGotoCommand = useCallback(() => {
    if (!activeProject) return;
    setView("command");
  }, [activeProject]);

  const handleBackToTeam = useCallback(() => {
    setView("team");
  }, []);

  const deviceResolutionDialog = (
    <DeviceResolutionDialog open={deviceResolutionOpen} onOpenChange={setDeviceResolutionOpen} onLogEntry={appendOperationLog} />
  );

  const sharedProjectBarProps = {
    projects,
    projectCatalog,
    grandClassDefinitions,
    activeProjectId,
    onProjectSelect: handleProjectSelect,
    onCreateProject: handleCreateProject,
    onRenameProject: handleRenameProject,
    onDuplicateProject: handleDuplicateProject,
    onDeleteProject: handleDeleteProject,
    onCreateProjectGroup: handleCreateProjectGroup,
    onRenameProjectGroup: handleRenameProjectGroup,
    onDeleteProjectGroup: handleDeleteProjectGroup,
    onMoveProjectToGroup: handleMoveProjectToGroup,
    onReorderProjectGroups: handleReorderProjectGroups,
    onReorderProjectsInGroup: handleReorderProjectsInGroup,
    onOpenProjectSettings: handleOpenProjectSettings,
    beforeShare: beforeFormationShare,
    onFormationImported: handleFormationImported,
    onOpenHome: handleOpenHome,
  };

  const handleSelectMysticCode = useCallback(
    (id: number | null) => {
      if (!activeProject) return;
      if (
        id != null &&
        activeProject.mysticCodeId != null &&
        id !== activeProject.mysticCodeId &&
        !window.confirm(
          "更换御主礼装后，已配置的御主礼装行动仍会保留，但技能名称和图标会按新礼装显示。是否继续？",
        )
      ) {
        return;
      }
      void handleUpdateProject(activeProject.id, "mysticCodeId", () => ({ mysticCodeId: id })).catch(console.error);
    },
    [activeProject, handleUpdateProject],
  );

  /** The backend reads the team from disk, so edits still on their way are saved first. */
  const savedTeamId = useCallback(async () => {
    if (!activeProject) throw new Error("请先选择队伍");
    await beforeFormationShare(activeProject.id);
    return activeProject.id;
  }, [activeProject, beforeFormationShare]);

  if (setupChecking) {
    return (
      <Flex direction="column" className="app-root" data-theme={theme}>
        <Flex align="center" justify="center" style={{ flex: 1 }}>
          <Spinner size="3" />
        </Flex>
        <SelfCheckDialog
          open={selfCheckOpen}
          loading={selfCheckLoading}
          status={selfCheckStatus}
          error={selfCheckError}
          onOpenChange={setSelfCheckOpen}
        />
        {deviceResolutionDialog}
      </Flex>
    );
  }

  return (
    <Flex direction="column" className="app-root" data-theme={theme}>
      <ObservatoryBackground
        composition={setupReady && !settingsOpen && view === "home" ? "home" : "observatory"}
        density={!setupReady || settingsOpen || view === "command" ? "minimal" : "observatory"}
      />
      {setupReady && !settingsOpen && (
        <WorkshopTopNav
          view={view}
          server={server}
          navigationLocked={topNavigationLocked}
          settingsLockedReason={settingsLockedReason}
          onNavigate={destination => {
            if (topNavigationLocked || isNavigationLocked()) return;
            if (destination === "chaldea") setOpenCalculator(false);
            if ((view === "chaldea" || view === "packetCapture") && destination !== view) void refreshAccountSnapshot();
            if (destination === "questGuide") openChapterClear();
            else setView(destination);
          }}
          onOpenSettings={handleOpenSettings}
        />
      )}
      <Flex className="app-container">
        <Box className="main-content">
          {availableUpdate && snoozedVersion !== availableUpdate.version &&
            (manualCheck || preferences?.dismissedVersion !== availableUpdate.version) && (
              <UpdateReminderBanner
                update={availableUpdate}
                checking={updateChecking}
                installing={updateInstalling}
                progress={updateProgressText}
                onInstall={handleInstallUpdate}
                onViewLog={() => handleUpdateLogOpenChange(true)}
                onSkip={() => void skipUpdate(availableUpdate.version)}
                onLater={() => setSnoozedVersion(availableUpdate.version)}
              />
            )}
          {settingsOpen && (
            <LazyPageErrorBoundary
              resetKey={`settings:${settingsSection}`}
              secondaryActionLabel="关闭设置"
              onSecondaryAction={() => setSettingsOpen(false)}
            >
              <Suspense fallback={lazyPageFallback}>
                <SettingsPage
                  server={server}
                  open={settingsOpen}
                  section={settingsSection}
                  onOpenChange={setSettingsOpen}
                  onSectionChange={setSettingsSection}
                  onNavigationLockChange={handleSettingsNavigationLockChange}
                  onProjectsImported={handleProjectsImported}
                  onBattleStartPanelChange={setBattleStartPanel}
                  onSkillEditorLayoutChange={setSkillEditorLayout}
                  showWorkshopCompanion={showWorkshopCompanion}
                  onShowWorkshopCompanionChange={onShowWorkshopCompanionChange}
                  colorTheme={colorTheme}
                  colorThemeError={colorThemeError}
                  onColorThemeReload={onColorThemeReload}
                  onColorThemeChange={onColorThemeChange}
                  mysticCodeGender={mysticCodeGender}
                  onMysticCodeGenderChange={onMysticCodeGenderChange}
                  autoCheckOnStartup={preferences?.autoCheckOnStartup}
                  onUpdatePreferencesChange={setPreferences}
                  availableUpdate={availableUpdate}
                  updateChecking={updateCheckMode === "manual"}
                  updateInstalling={updateInstalling}
                  updateProgressText={updateProgressText}
                  updateInstallError={updateInstallError}
                  updateCheckNotice={updateCheckNotice}
                  onCheckForUpdates={() => void checkForUpdates(true)}
                  onInstallUpdate={updateChecking ? undefined : handleInstallUpdate}
                />
              </Suspense>
            </LazyPageErrorBoundary>
          )}
          {/* Keep task pages subscribed to runtime events while settings cover them. */}
          <Box style={{ display: settingsOpen ? "none" : "contents" }}>
            <LazyPageErrorBoundary
              resetKey={`view:${view}`}
              secondaryActionLabel="返回主页"
              onSecondaryAction={() => setView("home")}
            >
              <Suspense fallback={lazyPageFallback}>
            {view === "packetCapture" ? (
              <PacketCapturePage server={server} onBack={() => { void refreshAccountSnapshot(); handleOpenHome(); }} onNavigationLockChange={handlePacketCaptureNavigationLockChange} />
            ) : view === "chaldea" ? (
              <ChaldeaSyncPage
                initialCalculator={openCalculator}
                activeProjectId={activeProjectId}
                onCommand={projectWrites.command}
                onBack={() => {
                  void refreshAccountSnapshot();
                  handleOpenHome();
                }}
                onNavigationLockChange={handlePacketCaptureNavigationLockChange}
              />
            ) : !setupReady ? (
              !settingsOpen && <SetupPage onReady={handleSetupReady} onExitBlockedChange={handleSetupNavigationLockChange} onOpenChaldea={() => { setOpenCalculator(false); setView("chaldea"); }} />
            ) : view === "home" ? (
              <HomePage
                server={server}
                teamName={activeProject?.name}
                battleRunStatus={battleRunStatus}
                battleDailyStatistics={battleDailyStatistics}
                showWorkshopCompanion={showWorkshopCompanion}
                onOpenChapterClear={server === "CN" ? openChapterClear : undefined}
                mysticCodes={mysticCodes}
                figureId={homeMasterFigureId}
                gender={mysticCodeGender}
                showSummon={featureToggles.friendPointSummon}
                showEnhancement={featureToggles.craftEssenceEnhancement}
                showRankUpQuest={featureToggles.rankUpQuest}
                onSelectFigure={handleSelectHomeFigure}
                onOpenTeam={handleBackToConfig}
                onOpenSummon={handleOpenFriendPointSummon}
                onOpenPacketCapture={handleOpenPacketCapture}
                onOpenLotteryDraw={() => setView("lotteryDraw")}
                onOpenCraftEssenceEnhancement={handleOpenCraftEssenceEnhancement}
                onOpenRankUpQuest={handleOpenRankUpQuest}
                onNavigateBond={server === "CN" ? () => invoke<void>("open_cn_bond_limit") : undefined}
                onNavigateEnhancement={server === "CN" ? () => invoke<void>("open_cn_servant_enhancement") : undefined}
                onContinueEmber={server === "CN" ? (draft, questClass) => openQuestSearch(questClass, draft) : undefined}
                onOpenEmberQuests={server === "CN" ? questClass => openQuestSearch(questClass) : undefined}
                onOpenQuestGuide={server === "CN" ? () => openQuestSearch() : undefined}
                onOpenScheduler={server === "CN" ? () => setView("scheduler") : undefined}
                onOpenInterlude={() => setView("interlude")}
                onOpenChaldea={() => { setOpenCalculator(false); setView("chaldea"); }}
                onOpenBondCalculator={() => { setOpenCalculator(true); setView("chaldea"); }}
                accountSnapshot={accountSnapshot}
              />
            ) : view === "scheduler" && server === "CN" ? (
              <SchedulerPage
                onBack={handleOpenHome}
                projects={projects}
                onEditTeam={handleBackToTeam}
              />
            ) : view === "questGuide" && server === "CN" ? (
              <QuestGuide
                chapterClearRequest={chapterClearRequest}
                storyPushDraft={storyPushDraft}
                onStoryPushDraftChange={setStoryPushDraft}
                onBack={handleOpenHome}
                emberQuery={emberQuery}
                accountSnapshot={accountSnapshot}
                onOpenChaldea={() => { setOpenCalculator(false); setView("chaldea"); }}
                onEditTeam={handleBackToTeam}
                projectBar={sharedProjectBarProps}
                chapterClear={activeProject ? {
                  apRecoveryItems: activeProject.apRecoveryItems,
                  teamName: activeProject.name,
                  supportPinned: activeProject.supportServantId != null,
                  bondRotationSummary: activeProject.bondRotation,
                  start: async (chapterId, options) => invoke<ChapterClearWorkflow>("start_cn_chapter_clear_workflow", { projectId: await savedTeamId(), chapterId, ...options }),
                  startQueue: async (options) => invoke<ChapterClearWorkflow>("start_cn_chapter_clear_queue_workflow", {
                    projectId: await savedTeamId(),
                    chapterIds: options.chapterIds,
                    ignoreLedger: options.ignoreLedger ?? false,
                    allowNaturalAp: options.allowNaturalAp,
                    allowAppleRecovery: options.allowAppleRecovery,
                    useTeapot: options.useTeapot,
                  }),
                  startStoryPush: async (options) => invoke<ChapterClearWorkflow>("start_cn_main_story_push_workflow", {
                    projectId: await savedTeamId(),
                    chapterId: options.chapterId,
                    startFromQuestId: options.startFromQuestId ?? null,
                    questTeamOverrides: options.questTeamOverrides ?? {},
                    pauseOnSpecialQuests: options.pauseOnSpecialQuests,
                    storyUniversalAuto: options.storyUniversalAuto,
                    allowAppleRecovery: options.allowAppleRecovery === true,
                  }),
                  startStoryList: async (options) => invoke<ChapterClearWorkflow>("start_cn_story_list_workflow", {
                    projectId: await savedTeamId(),
                    chapterId: options?.chapterId ?? null,
                    chapterName: options?.chapterName ?? null,
                    pauseOnSpecialQuests: options?.pauseOnSpecialQuests ?? false,
                    allowNaturalAp: options?.allowNaturalAp === true,
                    allowAppleRecovery: options?.allowAppleRecovery === true,
                  }),
                  startStoryChapter: async (options) => invoke<ChapterClearWorkflow>("start_cn_story_chapter_workflow", {
                    projectId: await savedTeamId(),
                    chapterId: options.chapterId,
                    queuedChapterIds: options.queuedChapterIds,
                    pauseOnSpecialQuests: options.pauseOnSpecialQuests,
                    startFromQuestId: options.startFromQuestId ?? null,
                    questTeamOverrides: options.questTeamOverrides ?? null,
                    allowNaturalAp: options.allowNaturalAp === true,
                    allowAppleRecovery: options.allowAppleRecovery === true,
                  }),
                } : undefined}
                farm={activeProject && !activeProject.advancedMode ? {
                  team: activeProject.name,
                  continuation: emberContinuation,
                  clearContinuation: () => setEmberContinuation(undefined),
                  start: async (questId, expectedAp, runs, budget) => {
                    const projectId = await savedTeamId();
                    if (emberContinuation) {
                      handleBattleAutomationStart(runs);
                      try {
                        await invoke("start_cn_ember_workflow", { projectId, questId, expectedAp, runs, ...emberContinuation, budget: budget ?? null });
                        setEmberContinuation(undefined);
                        setView("battle");
                      } catch (error) { handleBattleAutomationStartFailed(); throw error; }
                      return;
                    }
                    await invoke("enter_cn_ember_quest", { questId, expectedAp });
                    const route = await invoke<PendingBattleRoute | null>("get_pending_bond_route");
                    if (!route || route.questId !== questId) throw new Error("刚定位的种火关卡已变化，请重新开始");
                    handleBattleAutomationStart(runs);
                    try {
                      const request: RunRequest = { projectId, farmRuns: runs };
                      await invoke("start_automation", { request, routeToken: route.token });
                      setView("battle");
                    } catch (error) { handleBattleAutomationStartFailed(); throw error; }
                  },
                } : undefined}
              />
            ) : view === "battle" ? (
              <BattlePage
                {...sharedProjectBarProps}
                server={server ?? "JP"}
                servants={servants}
                waitForProject={waitForProject}
                onUpdateProject={handleUpdateProject}
                onCommand={projectWrites.command}
                onBack={handleGotoCommand}
                onAutomationStart={handleBattleAutomationStart}
                onAutomationStartFailed={handleBattleAutomationStartFailed}
                onLogEntry={appendOperationLog}
                battleRunStatus={battleRunStatus}
              />
            ) : (view === "rankUpQuest" && featureToggles.rankUpQuest) || view === "interlude" ? (
              <RankUpQuestPage
                waitForProject={waitForProject}
                onNavigationLockChange={setTaskBusy}
                {...sharedProjectBarProps}
                key={view}
                interlude={view === "interlude"}
                server={server}
                onBack={handleOpenHome}
                onAutomationStart={() => handleBattleAutomationStart(null)}
                onAutomationStartFailed={handleBattleAutomationStartFailed}
                onLogEntry={appendOperationLog}
              />
            ) : view === "enhancement" && featureToggles.servantEnhancement ? (
              <EnhancementPage
                onNavigationLockChange={setTaskBusy}
                servants={servants}
                onBack={handleBackToConfig}
                onAutomationStart={handleAutomationStart}
                onLogEntry={appendOperationLog}
              />
            ) : view === "craftEssenceEnhancement" &&
              featureToggles.craftEssenceEnhancement ? (
              <CraftEssenceEnhancementPage
                onNavigationLockChange={setTaskBusy}
                onBack={handleOpenHome}
                onAutomationStart={handleStandaloneAutomationStart}
                onLogEntry={appendOperationLog}
              />
            ) : view === "friendPointSummon" &&
              featureToggles.friendPointSummon ? (
              <FriendPointSummonPage
                onNavigationLockChange={setTaskBusy}
                onBack={handleOpenHome}
                onAutomationStart={handleStandaloneAutomationStart}
                onLogEntry={appendOperationLog}
              />
            ) : view === "lotteryDraw" ? (
              <LotteryDrawPage onBack={handleOpenHome} onNavigationLockChange={setTaskBusy} />
            ) : view === "debug" && featureToggles.cvDebug ? (
              <DebugPage
                onBack={handleBackToConfig}
                server={server}
                assetRevision={assetsRefreshKey}
                servants={servants}
                craftEssences={craftEssences}
                defaultCardServantIds={partyServantIds}
              />
            ) : (
              <Box className={`main-content-inner workspace-page ${view === "command" ? "command-stage" : "formation-stage"}`}>
                <PageHeader
                  title={view === "command" ? "指令" : "编队"}
                  english={view === "command" ? "COMMAND" : "FORMATION"}
                  onBack={view === "command" ? handleBackToTeam : handleOpenHome}
                  backLabel={view === "command" ? "返回队伍" : "主页"}
                  backDisabled={view === "command" && commandBusy}
                  leadingTitle={view === "team" && <FormationNavigationWheel destinations={[
                    { label: "主页", enter: handleOpenHome },
                    { label: "编队", enter: handleBackToTeam },
                    { label: "出击", enter: handleGotoRunSettings, disabled: !activeProject || commandBusy },
                    ...(server === "CN" ? [
                      { label: "自动调度台", enter: () => setView("scheduler") },
                      { label: "国服关卡资料", enter: () => openQuestSearch() },
                    ] : []),
                    { label: "同步迦勒底", enter: () => { setOpenCalculator(false); setView("chaldea"); } },
                    { label: "奖池抽取", enter: () => setView("lotteryDraw") },
                    ...(featureToggles.craftEssenceEnhancement ? [{ label: "礼装强化", enter: handleOpenCraftEssenceEnhancement }] : []),
                    ...(featureToggles.friendPointSummon ? [{ label: "友情点召唤", enter: handleOpenFriendPointSummon }] : []),
                  ]} />}
                >
                  {view === "team" && server === "CN" && <ApNoticePopover />}
                  <ProjectBar
                    {...sharedProjectBarProps}
                    autofill={view === "team" && server ? {
                      server,
                      assetRevision: assetsRefreshKey,
                      servants,
                      craftEssences,
                      openCapture: handleOpenPacketCapture,
                      command: projectWrites.command,
                    } : undefined}
                    headerStyle
                    disabled={view === "command" && commandBusy}
                  />
                </PageHeader>
                {loading ? (
                  <Flex align="center" justify="center" style={{ flex: 1 }}>
                    <Spinner size="3" />
                  </Flex>
                ) : error ? (
                  <Flex
                    align="center"
                    justify="center"
                    direction="column"
                    gap="2"
                    style={{ flex: 1 }}
                  >
                    <Text size="3" color="red" weight="medium">
                      加载从者数据失败
                    </Text>
                    <Text size="2" color="gray">
                      {error}
                    </Text>
                  </Flex>
                ) : view === "command" ? (
                  <>
                    <CommandEditor
                      skillEditorLayout={skillEditorLayout}
                      homeMasterCode={mysticCodes.find(code => code.id === homeMasterFigureId) ?? null}
                      mysticCodeGender={mysticCodeGender}
                      onBusyChange={setCommandBusy}
                      key={activeProjectId ?? "no-project"}
                      projectId={activeProjectId}
                      partyLineup={partyLineup}
                      partyMembers={partyMembers}
                      advancedMode={activeProject?.advancedMode === true}
                      disableAutoSkillTargetRecognition={
                        activeProject?.disableAutoSkillTargetRecognition === true
                      }
                      mysticCode={mysticCodes.find((code) => code.id === activeProject?.mysticCodeId) ?? null}
                      grandServants={activeProject?.grandServants ?? []}
                      grandClass={activeProject?.grandClass ?? "saber"}
                      grandClassDefinition={grandClassDefinitions.find(
                        (definition) => definition.id === (activeProject?.grandClass ?? "saber"),
                      )}
                      grandCardStrategy={activeProject?.grandCardStrategy}
                      grandCardPriorityEnabled
                      turnAttackModesEnabled={featureToggles.turnAttackModes}
                      onGrandServantsChange={(grandServants) => {
                        if (!activeProject) return;
                        return handleUpdateProject(activeProject.id, "grandServants", () => ({ grandServants }));
                      }}
                    />
                    <Flex justify="between" align="center" className="page-footer">
                      <MysticCodeSelector
                        expanded
                        disabled={commandBusy}
                        codes={mysticCodes}
                        selectedId={activeProject?.mysticCodeId ?? null}
                        gender={mysticCodeGender}
                        onSelect={handleSelectMysticCode}
                      />
                      <TaskActionButton label="运行设置" eyebrow="NEXT" onClick={handleGotoRunSettings} disabled={!activeProject || commandBusy} />
                    </Flex>
                  </>
                ) : (
                  <>
                    <Box className="team-stage">
                      {activeProject && (projectError || unsavedEdit) && (
                        <Text as="p" size="1" color="red" role="alert" align="center" className="team-stage-alert">
                          {projectError && <span>{projectError}</span>}
                          {unsavedEdit && <span>刚才的编队改动没有全部保存，请重新改一次：{unsavedEdit}</span>}
                        </Text>
                      )}
                      <Box className="team-stage-body">
                        {activeProject ? <ContentGrid
                          key={activeProject.id}
                          servants={servants}
                          craftEssences={craftEssences}
                          slots={slots}
                          onFormationChange={handleFormationChange}
                          onDeleteSlotServant={handleDeleteSlotServant}
                          activeProject={activeProject}
                          grandClassDefinitions={grandClassDefinitions}
                          onUpdateActiveProject={handleUpdateProject}
                          onUpdateOwnedGrandSlot={handleUpdateOwnedGrandSlot}
                          onClearSupportServant={handleClearSupportServant}
                          accountSnapshot={accountSnapshot}
                        /> : <NoTeam error={projectError} loaded={projectsLoaded} onRetry={loadProjects}
                          onCreate={() => handleCreateProject("默认队伍")} />}
                      </Box>
                    </Box>
                    <Flex justify="between" align="center" className="page-footer" gap="3">
                      <Flex align="center" gap="3">
                        <MysticCodeSelector
                          expanded
                          codes={mysticCodes}
                          selectedId={activeProject?.mysticCodeId ?? null}
                          gender={mysticCodeGender}
                          onSelect={handleSelectMysticCode}
                        />
                      </Flex>
                      <Flex align="center" className="formation-footer-actions">
                        {server === "CN" && activeProject && <StormPodPopover project={activeProject} disabled={isBattleRunActive(battleRunStatus)} onUpdate={handleUpdateProject} />}
                        <button
                          type="button"
                          role="switch"
                          className="formation-teapot"
                          aria-label="自动使用茶壶"
                          aria-checked={activeProject?.useTeapot ?? false}
                          disabled={!activeProject || isBattleRunActive(battleRunStatus)}
                          title="出击时同步游戏中的茶壶开关"
                          onClick={() => { if (activeProject) void handleUpdateProject(activeProject.id, "useTeapot", latest => ({ useTeapot: !latest.useTeapot })).catch(console.error); }}
                        >
                          <span className="formation-teapot-caption">出击时自动使用</span>
                          <span className="formation-teapot-row"><img src={teapotIcon} alt="" width="28" height="28" /><span>茶壶</span>
                            <span className="formation-teapot-state">{activeProject?.useTeapot ? "开" : "关"}</span></span>
                        </button>
                        <TaskActionButton label="指令设置" eyebrow="NEXT" onClick={handleGotoCommand} disabled={!activeProject} />
                      </Flex>
                    </Flex>
                  </>
                )}
              </Box>
            )}
              </Suspense>
            </LazyPageErrorBoundary>
          </Box>
        </Box>
      </Flex>
      <Box className="app-status-dock">
        {server === "CN" && setupReady && (
          <WorkflowDock
            onOpenChapterClear={openChapterClear}
            onOpenScheduler={() => setView("scheduler")}
            hideSchedulerCard={view === "scheduler"}
          />
        )}
        <SettingsLockedReasonContext.Provider value={settingsLockedReason}>
        <StatusBar
          onServerChange={handleServerChange}
          navigationDisabled={navigationLocked}
          onOpenSettings={handleOpenSettings}
          onOpenDebug={featureToggles.cvDebug ? handleOpenDebug : undefined}
          theme={theme}
          themePreference={themePreference}
          onThemeChange={onThemeChange}
          operationLogs={operationLogs}
          servants={servants}
          operationLogOpen={bottomPanel === "operationLog"}
          onOperationLogOpenChange={handleOperationLogOpenChange}
          battleRunStatus={battleRunStatus}
          battleDailyStatistics={battleDailyStatistics}
          battleRunStatusOpen={bottomPanel === "runStatus"}
          onBattleRunStatusOpenChange={handleBattleRunStatusOpenChange}
          onStopBattle={handleStopBattle}
          availableUpdate={availableUpdate}
          updateLogOpen={bottomPanel === "updateLog"}
          onUpdateLogOpenChange={handleUpdateLogOpenChange}
          updateInstallError={updateInstallError}
          updateChecking={updateChecking}
          updateInstalling={updateInstalling}
          updateProgressText={updateProgressText}
          onInstallUpdate={handleInstallUpdate}
          onLogEntry={appendOperationLog}
        />
        </SettingsLockedReasonContext.Provider>
      </Box>
      <TeamVerificationDialog />
      <StartupWelcomeGuide
        ready={startupReady && setupReady && !topNavigationLocked && !settingsOpen && view === "home"}
        server={server}
      />
      <ProjectSettingsDialog
        onSaveThreshold={handleSaveProjectThreshold}
        open={projectSettingsOpen}
        project={activeProject}
        onOpenChange={setProjectSettingsOpen}
        onUpdateProject={handleUpdateProject}
      />
      <SelfCheckDialog
        open={selfCheckOpen}
        loading={selfCheckLoading}
        status={selfCheckStatus}
        error={selfCheckError}
        onOpenChange={setSelfCheckOpen}
      />
      {deviceResolutionDialog}
    </Flex>
  );
}

export default App;
