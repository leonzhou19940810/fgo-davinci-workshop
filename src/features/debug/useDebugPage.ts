import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "../../tauri";
import type { CvConfig } from "../../types/cv";
import type { SupportGrandBondCeMode } from "../../types/project";
import type { Servant } from "../../types/servant";
import { type DebugCanvasState } from "./DebugCanvas";
import {
  asGrandCeIds,
  asGrandMlbRequired,
  asNumberOrNull,
  timestamp,
  type DebugPagePrefs
} from "./debugPageHelpers";
import type { DebugPageProps, DebugServantPickerTarget, LogEntry, ServantMetadataDto } from "./debugPageModel";
import type {
  AttackButtonResultDto,
  BattleSceneResultDto,
  BondLevelUpReadResultDto,
  CommandCardCheck,
  CommandCardCheckResult,
  CommandCardMatchDto,
  CommandCodeCatalog,
  DebugCommandCardResult,
  DebugCaptureResult,
  DebugStreamFrameResultDto,
  DebugStreamStatusDto,
  EnhancementServantMatchResultDto,
  FindSupportsResultDto,
  NoblePhantasmMatchDto,
  ProbeResult,
  RunnerCoordinatesDto
} from "./debugTypes";
import { useDebugBattleRecognition } from "./useDebugBattleRecognition";
import { useDebugCanvasPopout } from "./useDebugCanvasPopout";
import { useDebugCaptureSession } from "./useDebugCaptureSession";
import { useDebugSupportRecognition } from "./useDebugSupportRecognition";
import { useDebugTemplateProbes } from "./useDebugTemplateProbes";

export function useDebugPage({
  onBack,
  server,
  assetRevision,
  servants,
  craftEssences,
  defaultCardServantIds,
  initialPrefs,
  savePrefs,
}: DebugPageProps & { initialPrefs: DebugPagePrefs; savePrefs: boolean }) {
  const [capture, setCapture] = useState<DebugCaptureResult | null>(null);
  const [liveFrame, setLiveFrame] = useState<DebugStreamFrameResultDto | null>(
    null
  );
  const [streamStatus, setStreamStatus] = useState<DebugStreamStatusDto | null>(
    null
  );
  const [connectingStream, setConnectingStream] = useState(false);
  const [disconnectingStream, setDisconnectingStream] = useState(false);
  const [cacheBuster, setCacheBuster] = useState(0);

  const [cvConfig, setCvConfig] = useState<CvConfig | null>(null);
  const [templateKeys, setTemplateKeys] = useState<string[]>([]);
  const [selectedScreen, setSelectedScreen] = useState<string>(
    initialPrefs.selectedScreen ?? ""
  );
  const [selectedElement, setSelectedElement] = useState<string>(
    initialPrefs.selectedElement ?? ""
  );
  const [rawTemplateInput, setRawTemplateInput] = useState(
    initialPrefs.rawTemplateInput ?? ""
  );
  const [threshold, setThreshold] = useState(
    typeof initialPrefs.threshold === "number" &&
      Number.isFinite(initialPrefs.threshold)
      ? Math.max(0, Math.min(1, initialPrefs.threshold))
      : 0.8
  );

  const [probes, setProbes] = useState<ProbeResult[]>([]);
  const [capturing, setCapturing] = useState(false);
  const [dynamicCapture, setDynamicCapture] = useState(false);
  const [dynamicCapturePaused, setDynamicCapturePaused] = useState(false);
  const [probing, setProbing] = useState(false);
  const [reloading, setReloading] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);

  const [coordinates, setCoordinates] = useState<RunnerCoordinatesDto | null>(
    null
  );
  const [showDigitRecognitionRegions, setShowDigitRecognitionRegions] = useState(
    initialPrefs.showDigitRecognitionRegions === true
  );
  const [showCoordOverlay, setShowCoordOverlay] = useState(
    initialPrefs.showCoordOverlay === true
  );
  const [visibleCoordGroups, setVisibleCoordGroups] = useState<Set<string>>(
    () => new Set(initialPrefs.visibleCoordGroups ?? [])
  );

  const [availableServantIds, setAvailableServantIds] = useState<number[]>([]);
  // Seed the candidate list with the active project's front-line team.
  // The lazy initializer runs once on mount; users can still add/remove
  // names afterwards, and switching projects remounts the page via the
  // view router so we'll re-seed naturally.
  const [selectedCardServantIds, setSelectedCardServantIds] = useState<
    number[]
  >(() =>
    Array.isArray(initialPrefs.selectedCardServantIds)
      ? initialPrefs.selectedCardServantIds.filter(
        (id): id is number => typeof id === "number" && Number.isFinite(id)
      )
      : defaultCardServantIds
  );
  const [commandCards, setCommandCards] = useState<CommandCardMatchDto[]>([]);
  const [commandCodeCatalog, setCommandCodeCatalog] = useState<CommandCodeCatalog | null>(null);
  const [catalogRetry, setCatalogRetry] = useState(0);
  const [commandCardScreen, setCommandCardScreen] = useState<DebugCommandCardResult["screen"] | null>(null);
  const [commandCardConditions, setCommandCardConditions] = useState<CommandCardCheck[]>([]);
  const [commandCardChecks, setCommandCardChecks] = useState<CommandCardCheckResult[]>([]);
  const [checkServantId, setCheckServantId] = useState<number | null>(null);
  const [findingCards, setFindingCards] = useState(false);
  const commandCardRequest = useRef(0);
  const clearCommandCardResults = useCallback(() => {
    commandCardRequest.current += 1;
    setFindingCards(false);
    setCommandCardScreen(null);
    setCommandCards([]);
    setCommandCardChecks([]);
  }, []);
  useEffect(() => {
    clearCommandCardResults();
  }, [assetRevision, server, clearCommandCardResults]);
  useEffect(() => {
    let active = true;
    setCommandCodeCatalog(null);
    void invoke<CommandCodeCatalog>("get_command_codes")
      .then((catalog) => { if (active) setCommandCodeCatalog(catalog ?? { status: "ipcError" }); })
      .catch(() => { if (active) setCommandCodeCatalog({ status: "ipcError" }); });
    return () => { active = false; };
  }, [assetRevision, server, catalogRetry]);
  const [npGaugeSlots, setNpGaugeSlots] = useState<NoblePhantasmMatchDto[]>([]);
  const [debuggingNpGauges, setDebuggingNpGauges] = useState(false);
  const [recognizingDigitRegions, setRecognizingDigitRegions] = useState(false);
  const [dynamicNpGaugeDebug, setDynamicNpGaugeDebug] = useState(false);
  const [battleScene, setBattleScene] =
    useState<BattleSceneResultDto | null>(null);
  const [readingBattleScene, setReadingBattleScene] = useState(false);
  const [bondLevelUpResult, setBondLevelUpResult] =
    useState<BondLevelUpReadResultDto | null>(null);
  const [readingBondLevelUp, setReadingBondLevelUp] = useState(false);
  const [attackButton, setAttackButton] =
    useState<AttackButtonResultDto | null>(null);
  const [findingAttackButton, setFindingAttackButton] = useState(false);
  const [supportServantId, setSupportServantId] = useState<number | null>(
    asNumberOrNull(initialPrefs.supportServantId)
  );
  const [supportServantVariantKey, setSupportServantVariantKey] = useState<
    string | null
  >(() => {
    const stored = initialPrefs.supportServantVariantKey;
    if (typeof stored === "string" && stored.trim()) return stored;
    const servantId = asNumberOrNull(initialPrefs.supportServantId);
    return (
      servants.find((servant) => servant.id === servantId)?.variantKey ?? null
    );
  });
  const [supportCraftEssenceId, setSupportCraftEssenceId] =
    useState<number | null>(asNumberOrNull(initialPrefs.supportCraftEssenceId));
  const [supportCraftEssenceMlbRequired, setSupportCraftEssenceMlbRequired] =
    useState(initialPrefs.supportCraftEssenceMlbRequired !== false);
  const [supportGrandCraftEssenceIds, setSupportGrandCraftEssenceIds] =
    useState<[number | null, number | null, number | null]>(() =>
      asGrandCeIds(initialPrefs.supportGrandCraftEssenceIds)
    );
  const [
    supportGrandCraftEssenceMlbRequired,
    setSupportGrandCraftEssenceMlbRequired,
  ] = useState<[boolean, boolean, boolean]>(() =>
    asGrandMlbRequired(initialPrefs.supportGrandCraftEssenceMlbRequired)
  );
  const [supportGrandBondCeMode, setSupportGrandBondCeMode] =
    useState<SupportGrandBondCeMode>(initialPrefs.supportGrandBondCeMode ?? "any");
  const [supportScoreGrandMode, setSupportScoreGrandMode] = useState(
    initialPrefs.supportScoreGrandMode === true
  );
  const [supportStarMapScoreMin, setSupportStarMapScoreMin] =
    useState<number | null>(asNumberOrNull(initialPrefs.supportStarMapScoreMin));
  const [supportGrandStarMapScoreMin, setSupportGrandStarMapScoreMin] =
    useState<number | null>(
      asNumberOrNull(initialPrefs.supportGrandStarMapScoreMin)
    );
  const [supportMetadata, setSupportMetadata] =
    useState<ServantMetadataDto | null>(null);
  const [supportResult, setSupportResult] =
    useState<FindSupportsResultDto | null>(null);
  const [findingSupports, setFindingSupports] = useState(false);
  const [enhancementServantId, setEnhancementServantId] =
    useState<number | null>(asNumberOrNull(initialPrefs.enhancementServantId));
  const [enhancementServantThreshold, setEnhancementServantThreshold] =
    useState(initialPrefs.enhancementServantThreshold ?? "0.85");
  const [enhancementServantResult, setEnhancementServantResult] =
    useState<EnhancementServantMatchResultDto | null>(null);
  const [findingEnhancementServant, setFindingEnhancementServant] =
    useState(false);
  const [servantPickerTarget, setServantPickerTarget] =
    useState<DebugServantPickerTarget | null>(null);
  const [craftEssencePickerOpen, setCraftEssencePickerOpen] = useState(false);
  const [craftEssencePickerTarget, setCraftEssencePickerTarget] = useState<
    "single" | 0 | 1 | 2 | null
  >(null);
  const logEndRef = useRef<HTMLDivElement>(null);
  const didShutdown = useRef(false);
  const npGaugePollingInFlight = useRef(false);
  const capturePollingInFlight = useRef(false);

  const log = useCallback(
    (message: string, level: LogEntry["level"] = "info") => {
      setLogs((prev) => [...prev, { time: timestamp(), level, message }]);
      const tag = `[DebugPage ${level}]`;
      if (level === "error") console.error(tag, message);
      else if (level === "warn") console.warn(tag, message);
      else console.log(tag, message);
    },
    []
  );

  const loadConfig = useCallback(async () => {
    try {
      const cfg = await invoke<CvConfig>("debug_get_cv_config");
      setCvConfig(cfg);
      const screenNames = Object.keys(cfg.screens || {});
      log(`已加载 cv.json，screens: ${screenNames.join(", ") || "(空)"}`);
      setSelectedScreen((current) =>
        screenNames.length > 0 && !screenNames.includes(current)
          ? screenNames[0]
          : current
      );
    } catch (err) {
      log(`读取 cv.json 失败: ${err}`, "error");
    }
  }, [log]);

  const loadTemplateList = useCallback(async () => {
    try {
      const keys = await invoke<string[]>("debug_list_templates");
      if (!Array.isArray(keys)) {
        throw new Error("debug_list_templates 未返回数组");
      }
      setTemplateKeys(keys);
      log(
        `已加载 ${keys.length} 个模板${keys.length > 0 ? ": " + keys.slice(0, 8).join(", ") + (keys.length > 8 ? " …" : "") : ""}`
      );
    } catch (err) {
      log(`读取模板列表失败: ${err}`, "error");
    }
  }, [log]);

  const loadAvailableServantIds = useCallback(async () => {
    try {
      const ids = await invoke<number[]>("debug_list_servant_assets");
      if (!Array.isArray(ids)) {
        throw new Error("debug_list_servant_assets 未返回数组");
      }
      setAvailableServantIds(ids);
      log(
        `已加载 ${ids.length} 个从者素材${ids.length > 0 ? ": " + ids.slice(0, 8).join(", ") + (ids.length > 8 ? " …" : "") : ""}`
      );
    } catch (err) {
      log(`读取从者素材失败: ${err}`, "error");
    }
  }, [log]);

  const loadCoordinates = useCallback(async () => {
    try {
      const coords = await invoke<RunnerCoordinatesDto>(
        "debug_get_runner_coordinates"
      );
      setCoordinates(coords);
      log(
        `已加载坐标分组: ${coords.groups.map((g) => g.label).join(", ") || "(空)"}`
      );
    } catch (err) {
      log(`读取坐标配置失败: ${err}`, "error");
    }
  }, [log]);

  useEffect(() => {
    log("初始化 CV 调试页面");
    loadConfig();
    loadTemplateList();
    loadCoordinates();
    loadAvailableServantIds();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const visibleCoordGroupIds = useMemo(
    () => Array.from(visibleCoordGroups),
    [visibleCoordGroups]
  );

  useEffect(() => {
    if (!savePrefs) return;
    const preferences: DebugPagePrefs = {
      selectedScreen,
      selectedElement,
      rawTemplateInput,
      threshold,
      selectedCardServantIds,
      supportServantId,
      supportServantVariantKey,
      supportCraftEssenceId,
      supportCraftEssenceMlbRequired,
      supportGrandCraftEssenceIds,
      supportGrandCraftEssenceMlbRequired,
      supportGrandBondCeMode,
      supportScoreGrandMode,
      supportStarMapScoreMin,
      supportGrandStarMapScoreMin,
      enhancementServantId,
      enhancementServantThreshold,
      showDigitRecognitionRegions,
      showCoordOverlay,
      visibleCoordGroups: visibleCoordGroupIds,
    };
    void invoke("save_debug_page_preferences", { preferences }).catch(console.error);
  }, [
    savePrefs,
    selectedScreen,
    selectedElement,
    rawTemplateInput,
    threshold,
    selectedCardServantIds,
    supportServantId,
    supportServantVariantKey,
    supportCraftEssenceId,
    supportCraftEssenceMlbRequired,
    supportGrandCraftEssenceIds,
    supportGrandCraftEssenceMlbRequired,
    supportGrandBondCeMode,
    supportScoreGrandMode,
    supportStarMapScoreMin,
    supportGrandStarMapScoreMin,
    enhancementServantId,
    enhancementServantThreshold,
    showDigitRecognitionRegions,
    showCoordOverlay,
    visibleCoordGroupIds,
  ]);

  useEffect(() => {
    logEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [logs]);

  useEffect(() => {
    return () => {
      if (didShutdown.current) return;
      didShutdown.current = true;
      invoke("debug_shutdown").catch(() => { });
    };
  }, []);

  const collectElementNames = useCallback((screenName: string) => {
    if (!cvConfig) return [];
    const screen = cvConfig.screens[screenName];
    if (!screen) return [];

    const names: string[] = [];
    if (screen.detect) {
      names.push("detect");
    }
    if (screen.elements) {
      names.push(...Object.keys(screen.elements));
    }
    for (const [variantName, variant] of Object.entries(screen.variants || {})) {
      const prefix = `variants.${variantName}`;
      if (variant.detect) {
        names.push(`${prefix}.detect`);
      }
      if (variant.elements) {
        names.push(
          ...Object.keys(variant.elements).map((element) => `${prefix}.elements.${element}`)
        );
      }
    }
    return names;
  }, [cvConfig]);

  const resolveElementSpec = useCallback((screenName: string, elementName: string) => {
    if (!cvConfig) return null;
    const screen = cvConfig.screens[screenName];
    if (!screen) return null;
    if (elementName === "detect") return screen.detect ?? null;
    if (screen.elements?.[elementName]) return screen.elements[elementName];

    const match = /^variants\.([^.]+)\.(.+)$/.exec(elementName);
    if (!match) return null;
    const [, variantName, variantElement] = match;
    const variant = screen.variants?.[variantName];
    if (!variant) return null;
    if (variantElement === "detect") return variant.detect ?? null;
    if (variantElement.startsWith("elements.")) {
      return variant.elements?.[variantElement.slice("elements.".length)] ?? null;
    }
    return variant.elements?.[variantElement] ?? null;
  }, [cvConfig]);

  // Auto-select the first element when screen changes
  const elementNames = useMemo(() => {
    if (!selectedScreen) return [];
    return collectElementNames(selectedScreen);
  }, [collectElementNames, selectedScreen]);

  useEffect(() => {
    if (elementNames.length > 0 && !elementNames.includes(selectedElement)) {
      setSelectedElement(elementNames[0]);
    } else if (elementNames.length === 0) {
      setSelectedElement("");
    }
  }, [elementNames, selectedElement]);

  const screenNames = useMemo(
    () => (cvConfig ? Object.keys(cvConfig.screens) : []),
    [cvConfig]
  );

  const selectedElementSpec = useMemo(() => {
    if (!cvConfig || !selectedScreen || !selectedElement) return null;
    return resolveElementSpec(selectedScreen, selectedElement);
  }, [cvConfig, resolveElementSpec, selectedScreen, selectedElement]);

  const { handleCapture, handleConnectStream, handleDisconnectStream, handleToggleDynamicCapture, handleToggleDynamicCapturePaused } = useDebugCaptureSession({
    capturePollingInFlight,
    clearCommandCardResults,
    dynamicCapture,
    dynamicCapturePaused,
    log,
    screenNames,
    setAttackButton,
    setBattleScene,
    setCacheBuster,
    setCapture,
    setCapturing,
    setConnectingStream,
    setDisconnectingStream,
    setDynamicCapture,
    setDynamicCapturePaused,
    setDynamicNpGaugeDebug,
    setEnhancementServantResult,
    setLiveFrame,
    setNpGaugeSlots,
    setProbes,
    setSelectedScreen,
    setStreamStatus,
    setSupportResult,
  });

  const { handleClearOverlays, handleProbeByName, handleProbeRaw } = useDebugTemplateProbes({
    clearCommandCardResults,
    log,
    rawTemplateInput,
    selectedElement,
    selectedElementSpec,
    selectedScreen,
    setAttackButton,
    setBattleScene,
    setBondLevelUpResult,
    setEnhancementServantResult,
    setNpGaugeSlots,
    setProbes,
    setProbing,
    setSupportResult,
    threshold,
  });

  const servantById = useMemo(() => {
    const map = new Map<number, Servant>();
    for (const servant of servants) {
      if (!map.has(servant.id)) {
        map.set(servant.id, servant);
      }
    }
    return map;
  }, [servants]);

  const availableServantIdSet = useMemo(
    () => new Set(availableServantIds),
    [availableServantIds]
  );

  const availableServants = useMemo(() => {
    if (availableServantIdSet.size === 0) return servants;
    return servants.filter((servant) => availableServantIdSet.has(servant.id));
  }, [availableServantIdSet, servants]);

  const selectedSupportServant =
    supportServantId === null
      ? null
      : servants.find(
        (servant) =>
          servant.id === supportServantId &&
          servant.variantKey === supportServantVariantKey
      ) ??
      servantById.get(supportServantId) ??
      null;
  const selectedEnhancementServant = enhancementServantId
    ? servantById.get(enhancementServantId) ?? null
    : null;
  const selectedSupportCraftEssence = supportCraftEssenceId
    ? craftEssences.find((ce) => ce.id === supportCraftEssenceId) ?? null
    : null;
  const selectedSupportGrandCraftEssences = supportGrandCraftEssenceIds.map((id) =>
    id == null ? null : craftEssences.find((ce) => ce.id === id) ?? null
  );

  const displayServantName = useCallback(
    (id: number) => {
      const servant = servantById.get(id);
      if (!servant) return `#${id}`;
      return servant.name_cn_server?.trim() || servant.name_cn;
    },
    [servantById]
  );

  const handleSelectDebugServant = useCallback(
    (servant: Servant) => {
      if (servantPickerTarget === "card") {
        setSelectedCardServantIds((prev) =>
          prev.includes(servant.id) ? prev : [...prev, servant.id]
        );
      } else if (servantPickerTarget === "commandCode") {
        setCheckServantId(servant.id);
      } else if (servantPickerTarget === "support") {
        if (servant.id !== supportServantId) {
          setSupportGrandCraftEssenceIds((previous) => [previous[0], null, previous[2]]);
          setSupportGrandBondCeMode("any");
        }
        setSupportServantId(servant.id);
        setSupportServantVariantKey(servant.variantKey);
        setSupportMetadata(null);
        setSupportResult(null);
      } else if (servantPickerTarget === "enhancement") {
        setEnhancementServantId(servant.id);
        setEnhancementServantResult(null);
      }
      setServantPickerTarget(null);
    },
    [servantPickerTarget, supportServantId]
  );

  const handleRemoveCardServant = useCallback((id: number) => {
    setSelectedCardServantIds((prev) => prev.filter((item) => item !== id));
  }, []);

  const {
    handleFindCommandCards,
    handleRecognizeDigitRegions,
    handleDebugNpGauges,
    handleToggleDynamicNpGaugeDebug,
    handleReadBattleScene,
    handleReadBondLevelUp,
    handleFindAttackButton,
    handleUseAllAvailableIds,
    handleFindEnhancementServant
  } = useDebugBattleRecognition({
    availableServantIds,
    capture,
    commandCardConditions,
    commandCardRequest,
    commandCodeCatalog,
    displayServantName,
    dynamicNpGaugeDebug,
    enhancementServantId,
    enhancementServantThreshold,
    log,
    npGaugePollingInFlight,
    selectedCardServantIds,
    setAttackButton,
    setBattleScene,
    setBondLevelUpResult,
    setCommandCardChecks,
    setCommandCardScreen,
    setCommandCards,
    setDebuggingNpGauges,
    setDynamicNpGaugeDebug,
    setEnhancementServantResult,
    setFindingAttackButton,
    setFindingCards,
    setFindingEnhancementServant,
    setNpGaugeSlots,
    setReadingBattleScene,
    setReadingBondLevelUp,
    setRecognizingDigitRegions,
    setSelectedCardServantIds,
  });

  const { handleFindSupports } = useDebugSupportRecognition({
    capture,
    displayServantName,
    log,
    selectedSupportServant,
    setFindingSupports,
    setSupportMetadata,
    setSupportResult,
    supportCraftEssenceId,
    supportCraftEssenceMlbRequired,
    supportGrandBondCeMode,
    supportGrandCraftEssenceIds,
    supportGrandCraftEssenceMlbRequired,
    supportGrandStarMapScoreMin,
    supportMetadata,
    supportScoreGrandMode,
    supportServantId,
    supportServantVariantKey,
    supportStarMapScoreMin,
  });

  const handleClearLogs = useCallback(() => setLogs([]), []);

  const handleReloadSidecar = useCallback(async () => {
    setReloading(true);
    log("重启 sidecar 并重新加载模板/配置…");
    try {
      await invoke("debug_reload_sidecar");
      setStreamStatus(null);
      setDynamicCapture(false);
      setDynamicNpGaugeDebug(false);
      setLiveFrame(null);
      log("sidecar 已重启，模板、cv.json 与 CV 代码已重新读取");
      await loadConfig();
      await loadTemplateList();
    } catch (err) {
      log(`重新加载失败: ${err}`, "error");
    } finally {
      setReloading(false);
    }
  }, [log, loadConfig, loadTemplateList]);

  const imageSrc = liveFrame
    ? `data:image/jpeg;base64,${liveFrame.jpegBase64}`
    : capture
      ? `${convertFileSrc(capture.imagePath)}?t=${cacheBuster}`
      : null;

  const canvasState: DebugCanvasState = useMemo(
    () => ({
      imageSrc,
      probes,
      commandCards,
      npGaugeSlots,
      battleScene,
      attackButton,
      enhancementServantResult,
      supportResult,
      coordinates,
      showDigitRecognitionRegions,
      showCoordOverlay,
      visibleCoordGroups: Array.from(visibleCoordGroups),
    }),
    [
      imageSrc,
      probes,
      commandCards,
      npGaugeSlots,
      battleScene,
      attackButton,
      enhancementServantResult,
      supportResult,
      coordinates,
      showDigitRecognitionRegions,
      showCoordOverlay,
      visibleCoordGroups,
    ]
  );
  const { popoutOpen, openPopout: handleOpenPopout } =
    useDebugCanvasPopout(canvasState, log);

  return {
    attackButton,
    availableServantIds,
    availableServants,
    battleScene,
    bondLevelUpResult,
    canvasState,
    capture,
    capturing,
    checkServantId,
    clearCommandCardResults,
    commandCardChecks,
    commandCardConditions,
    commandCardScreen,
    commandCards,
    commandCodeCatalog,
    connectingStream,
    coordinates,
    craftEssencePickerOpen,
    craftEssencePickerTarget,
    craftEssences,
    debuggingNpGauges,
    disconnectingStream,
    displayServantName,
    dynamicCapture,
    dynamicCapturePaused,
    dynamicNpGaugeDebug,
    elementNames,
    enhancementServantId,
    enhancementServantResult,
    enhancementServantThreshold,
    findingAttackButton,
    findingCards,
    findingEnhancementServant,
    findingSupports,
    handleCapture,
    handleClearLogs,
    handleClearOverlays,
    handleConnectStream,
    handleDebugNpGauges,
    handleDisconnectStream,
    handleFindAttackButton,
    handleFindCommandCards,
    handleFindEnhancementServant,
    handleFindSupports,
    handleOpenPopout,
    handleProbeByName,
    handleProbeRaw,
    handleReadBattleScene,
    handleReadBondLevelUp,
    handleRecognizeDigitRegions,
    handleReloadSidecar,
    handleRemoveCardServant,
    handleSelectDebugServant,
    handleToggleDynamicCapture,
    handleToggleDynamicCapturePaused,
    handleToggleDynamicNpGaugeDebug,
    handleUseAllAvailableIds,
    liveFrame,
    logEndRef,
    logs,
    npGaugeSlots,
    onBack,
    popoutOpen,
    probes,
    probing,
    rawTemplateInput,
    readingBattleScene,
    readingBondLevelUp,
    recognizingDigitRegions,
    reloading,
    screenNames,
    selectedCardServantIds,
    selectedElement,
    selectedElementSpec,
    selectedEnhancementServant,
    selectedScreen,
    selectedSupportCraftEssence,
    selectedSupportGrandCraftEssences,
    selectedSupportServant,
    servantPickerTarget,
    setCatalogRetry,
    setCommandCardConditions,
    setCraftEssencePickerOpen,
    setCraftEssencePickerTarget,
    setEnhancementServantThreshold,
    setRawTemplateInput,
    setSelectedElement,
    setSelectedScreen,
    setServantPickerTarget,
    setShowCoordOverlay,
    setShowDigitRecognitionRegions,
    setSupportCraftEssenceId,
    setSupportCraftEssenceMlbRequired,
    setSupportGrandBondCeMode,
    setSupportGrandCraftEssenceIds,
    setSupportGrandCraftEssenceMlbRequired,
    setSupportGrandStarMapScoreMin,
    setSupportResult,
    setSupportScoreGrandMode,
    setSupportStarMapScoreMin,
    setThreshold,
    setVisibleCoordGroups,
    showCoordOverlay,
    showDigitRecognitionRegions,
    streamStatus,
    supportCraftEssenceId,
    supportCraftEssenceMlbRequired,
    supportGrandBondCeMode,
    supportGrandCraftEssenceIds,
    supportGrandCraftEssenceMlbRequired,
    supportGrandStarMapScoreMin,
    supportMetadata,
    supportResult,
    supportScoreGrandMode,
    supportServantId,
    supportStarMapScoreMin,
    templateKeys,
    threshold,
    visibleCoordGroups
  };
}
