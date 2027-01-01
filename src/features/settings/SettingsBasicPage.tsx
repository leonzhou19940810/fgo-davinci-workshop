import { useCallback, useEffect, useRef, useState } from "react";
import {
  Box,
  Button,
  Flex,
  Heading,
  Select,
  Spinner,
  Text,
  TextField,
  Tooltip,
} from "@radix-ui/themes";
import type { ApplicationUpdateInfo, UpdateCheckPreferences } from "../../types/applicationUpdate";
import { DiamondSwitch } from "../../components/common/DiamondSwitch";
import { forkAttribution } from "../../config/forkAttribution";
import { GuideLinks, WelcomeGuideDialog } from "../home/WelcomeGuideDialog";
import type { SchedulerState } from "../../types/scheduler";
import { formatInvokeError } from "../../utils/formatInvokeError";
import { SettingsRow } from "./SettingsRow";
import { TouchControlSetting } from "./TouchControlSetting";
import { invoke, listen, openExternalUrl } from "../../tauri";
import { SERVERS, SERVER_LABELS, type Server, type DevicePodStatus } from "../../types/server";
import type { UpdateCheckNotice } from "../app/useAppTools";
import {
  DEFAULT_BATTLE_START_PANEL,
  normalizeBattleStartPanel,
  type BattleStartPanel,
  type SkillEditorLayout,
  type MysticCodeGender,
} from "../../types/appUiSettings";
import type { RecognitionSettings } from "../../types/recognition";
import { isAppColorTheme, type AppColorTheme } from "../../types/theme";
import type { WindowChrome } from "../../types/windowChrome";
import { normalizeRecognitionSettings } from "./recognitionSettingsModel";

export interface WorkshopCompanionSettings {
  showWorkshopCompanion?: boolean;
  onShowWorkshopCompanionChange?: (value: boolean) => Promise<void>;
}

const podSources = {
  terminalHud: "终端识别",
  teamConfirm: "编队页识别",
  teamConfirmNonRotating: "编队页茶壶未轮换",
  manualConfirmed: "手动确认",
};
const podStates = { unknown: "尚未确认", locked: "未解锁", unlocked: "已解锁" };

function StopNoticeSetting() {
  const [enabled, setEnabled] = useState<boolean>();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    let active = true;
    void invoke<boolean>("get_notify_on_stop")
      .then(value => { if (active) setEnabled(value); })
      .catch(err => { if (active) setError(formatInvokeError(err)); });
    return () => { active = false; };
  }, []);

  async function save(value: boolean) {
    setSaving(true);
    setError("");
    try {
      setEnabled(await invoke<boolean>("set_notify_on_stop", { value }));
    } catch (err) {
      setError(formatInvokeError(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <SettingsRow label="电脑通知和提示音" description="推图、编队连战和自动排程停下或刷完时，弹出系统通知并响一声。新版 macOS 可能不放行通知，那时只响声音、跳图标"
      help={error && <Text size="1" color="red" role="alert">{error}</Text>}>
      <DiamondSwitch aria-label="电脑通知和提示音" checked={enabled === true}
        disabled={saving || enabled === undefined} onCheckedChange={value => void save(value)} />
    </SettingsRow>
  );
}

function WebhookSetting() {
  const [savedUrl, setSavedUrl] = useState<string>();
  const [draft, setDraft] = useState<string>();
  const [pending, setPending] = useState<"save" | "test" | null>(null);
  const [error, setError] = useState("");
  const [feedback, setFeedback] = useState("");
  // A defined draft (including an explicitly cleared field) always wins
  // over an in-flight read. Never submit the initial placeholder.
  const url = draft ?? savedUrl ?? "";
  const [webhookLoaded, setWebhookLoaded] = useState(false);
  const loadVersion = useRef(0);
  const canSave = webhookLoaded && (savedUrl !== undefined || !!url.trim());

  useEffect(() => {
    let active = true;
    const version = ++loadVersion.current;
    const subscription = listen<SchedulerState>("cn-scheduler-state", ({ payload }) => {
      if (!active) return;
      ++loadVersion.current;
      setSavedUrl(payload.policy.webhookUrl ?? "");
      setWebhookLoaded(true);
      setFeedback("");
    });
    void invoke<string | null>("get_webhook_url").then(value => {
      if (!active || version !== loadVersion.current) return;
      setSavedUrl(value ?? "");
      setWebhookLoaded(true);
    }).catch(err => {
      if (!active || version !== loadVersion.current) return;
      setError(formatInvokeError(err));
      setWebhookLoaded(true);
    });
    return () => {
      active = false;
      void subscription.then(stop => stop()).catch(() => {});
    };
  }, []);

  async function submit(action: "save" | "test") {
    if (pending || (action === "save" && !canSave)) return;
    const version = action === "save" ? ++loadVersion.current : loadVersion.current;
    setPending(action);
    setError("");
    setFeedback("");
    try {
      const webhookUrl = url.trim();
      if (action === "test") {
        setFeedback(await invoke<string>("test_webhook_notification", { webhookUrl }));
      } else {
        const saved = await invoke<string | null>("set_webhook_url", { webhookUrl });
        // An event can arrive before the save response, including a newer
        // change made in the scheduler.
        if (version === loadVersion.current) setSavedUrl(saved ?? "");
        setDraft(undefined);
        setFeedback(saved ? "Webhook 地址已保存" : "运行状态通知已关闭");
      }
    } catch (err) {
      setError(formatInvokeError(err));
    } finally {
      setPending(null);
    }
  }

  return (
    <section className="settings-basic-group" aria-label="运行状态通知">
      <Heading as="h3" size="3" className="settings-basic-group-title">运行状态通知</Heading>
      <StopNoticeSetting />
      <SettingsRow label="Webhook 地址" description="接收自动调度、推图和编队连战的异常暂停与完成通知。支持飞书、钉钉、企业微信和通用 JSON。"
        help={<>
          <TextField.Root aria-label="Webhook 地址" value={url} placeholder="留空并保存即可关闭通知"
            disabled={!!pending} onChange={e => { setDraft(e.target.value); setError(""); setFeedback(""); }} />
          {feedback && <Text size="1" color="green" role="status">{feedback}</Text>}
          {error && <Text size="1" color="red" role="alert">{error}</Text>}
        </>}>
        <Button size="2" variant="soft" disabled={!!pending || !url.trim()}
          onClick={() => void submit("test")}>{pending === "test" ? "推送中…" : "测试推送"}</Button>
        <Button size="2" disabled={!!pending || !canSave} onClick={() => void submit("save")}>保存</Button>
      </SettingsRow>
    </section>
  );
}

function StormPodSetting() {
  const [status, setStatus] = useState<DevicePodStatus | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    let revision = 0;
    const refresh = () => {
      const current = ++revision;
      void invoke<DevicePodStatus | null>("get_storm_pod_status").then(result => {
        if (revision === current) {
          setStatus(result);
          setError("");
        }
      }).catch(err => { if (revision === current) setError(String(err)); });
    };
    const subscriptions = ["storm-pod-status-changed", "packet-capture-context-changed"]
      .map(event => listen(event, refresh));
    refresh();
    return () => {
      revision++;
      subscriptions.forEach(sub => { void sub.then(stop => stop()); });
    };
  }, []);
  const save = async (locked: boolean) => {
    if (!status) return;
    setPending(true);
    setError("");
    try {
      const result = await invoke<DevicePodStatus>("confirm_storm_pod_locked", { serial: status.serial, locked });
      setStatus(current => current?.serial === result.serial ? result : current);
    } catch (err) {
      setError(String(err));
    } finally {
      setPending(false);
    }
  };
  const label = "本账号尚未解锁白纸化风暴罐";
  const details = status
    ? [status.serial, podStates[status.state], status.source && podSources[status.source]].filter(Boolean).join(" · ")
    : "请先选择 ADB 设备";
  return (
    <SettingsRow label={label} description={error || (status
      ? `${details}。在游戏中识别到风暴罐图标后，本设备的状态会自动改为「已解锁」。`
      : details)}>
      {status && status.state !== "unknown" && (
        <Button size="1" variant="ghost" disabled={pending} onClick={() => void save(false)}>重置</Button>
      )}
      <DiamondSwitch aria-label={label} checked={status?.state === "locked"} disabled={!status || pending}
        onCheckedChange={locked => void save(locked)} />
    </SettingsRow>
  );
}

export function SettingsBasicPage({
  server,
  showWorkshopCompanion = true,
  onShowWorkshopCompanionChange,
  active,
  onBattleStartPanelChange,
  onSkillEditorLayoutChange,
  mysticCodeGender = "female",
  onMysticCodeGenderChange,
  colorTheme,
  colorThemeError,
  onColorThemeReload,
  onColorThemeChange,
  autoCheckOnStartup,
  onUpdatePreferencesChange,
  availableUpdate,
  updateChecking = false,
  updateInstalling = false,
  updateProgressText,
  updateInstallError,
  updateCheckNotice,
  onCheckForUpdates,
  onInstallUpdate,
}: WorkshopCompanionSettings & {
  server?: Server | null;
  active: boolean;
  onSkillEditorLayoutChange?: (value: SkillEditorLayout) => void;
  onBattleStartPanelChange?: (value: BattleStartPanel) => void;
  mysticCodeGender?: MysticCodeGender;
  onMysticCodeGenderChange?: (value: MysticCodeGender) => void;
  colorTheme?: AppColorTheme;
  colorThemeError?: string;
  onColorThemeReload?: () => Promise<void>;
  onColorThemeChange?: (value: AppColorTheme) => Promise<void>;
  autoCheckOnStartup?: boolean;
  onUpdatePreferencesChange?: (preferences: UpdateCheckPreferences) => void;
  availableUpdate?: ApplicationUpdateInfo | null;
  updateChecking?: boolean;
  updateInstalling?: boolean;
  updateProgressText?: string | null;
  updateInstallError?: string | null;
  updateCheckNotice?: UpdateCheckNotice;
  onCheckForUpdates?: () => void;
  onInstallUpdate?: () => void;
}) {
  const [appVersion, setAppVersion] = useState<string | null>(null);
  const [skillEditorLayout, setSkillEditorLayout] = useState<SkillEditorLayout>("guided");
  const [battleStartPanel, setBattleStartPanel] = useState<BattleStartPanel>(
    DEFAULT_BATTLE_START_PANEL
  );
  const [stopOnBondLevelUp, setStopOnBondLevelUp] = useState(false);
  const [stopOnBondMaxLevel, setStopOnBondMaxLevel] = useState(false);
  const [autoCaptureBondLevelUp, setAutoCaptureBondLevelUp] = useState(false);
  const [autoFriendRequest, setAutoFriendRequest] = useState(false);
  const [enableExtraClassFilter, setEnableExtraClassFilter] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [savedMessage, setSavedMessage] = useState<string | null>(null);
  const [savingGender, setSavingGender] = useState(false);
  const [savingAutoCheck, setSavingAutoCheck] = useState(false);
  const [savingCompanion, setSavingCompanion] = useState(false);
  const [savingColorTheme, setSavingColorTheme] = useState(false);
  const [feedbackError, setFeedbackError] = useState<string | null>(null);
  const [guideOpen, setGuideOpen] = useState(false);

  const openFeedbackLink = useCallback((url: string) => {
    setFeedbackError(null);
    void openExternalUrl(url).catch((err) => {
      setFeedbackError(`打开反馈页面失败：${String(err)}`);
    });
  }, []);

  const saveAutoCheck = async (value: boolean) => {
    setSavingAutoCheck(true);
    setError(null);
    setSavedMessage(null);
    try {
      const saved = await invoke<UpdateCheckPreferences>("set_auto_check_updates", { value });
      onUpdatePreferencesChange?.(saved);
      setSavedMessage("已保存");
    } catch (err) {
      setError(String(err));
    } finally {
      setSavingAutoCheck(false);
    }
  };

  const saveCompanion = async (value: boolean) => {
    if (!onShowWorkshopCompanionChange) return;
    setSavingCompanion(true);
    setError(null);
    setSavedMessage(null);
    try {
      await onShowWorkshopCompanionChange(value);
      setSavedMessage("已保存");
    } catch (err) {
      setError(String(err));
    } finally {
      setSavingCompanion(false);
    }
  };

  const saveColorTheme = async (value: string) => {
    if (!isAppColorTheme(value) || !onColorThemeChange) return;
    setSavingColorTheme(true);
    setError(null);
    setSavedMessage(null);
    try {
      await onColorThemeChange(value);
      setSavedMessage("已保存");
    } catch (err) {
      setError(String(err));
    } finally {
      setSavingColorTheme(false);
    }
  };

  const applySettings = useCallback((settings: RecognitionSettings) => {
    setStopOnBondLevelUp(settings.stopOnBondLevelUp);
    setStopOnBondMaxLevel(settings.stopOnBondMaxLevel);
    setAutoCaptureBondLevelUp(settings.autoCaptureBondLevelUp);
    setAutoFriendRequest(settings.autoFriendRequest);
    setEnableExtraClassFilter(settings.enableExtraClassFilter);
  }, []);

  const loadSettings = useCallback(async () => {
    setError(null);
    setSavedMessage(null);
    try {
      const [rawSettings, rawBattleStartPanel, rawGender, rawLayout] = await Promise.all([
        invoke<RecognitionSettings>("get_recognition_settings"),
        invoke<BattleStartPanel>("get_battle_start_panel"),
        invoke<MysticCodeGender>("get_mystic_code_gender"),
        invoke<SkillEditorLayout>("get_skill_editor_layout"),
      ]);
      const settings = normalizeRecognitionSettings(rawSettings);
      applySettings(settings);
      setBattleStartPanel(normalizeBattleStartPanel(rawBattleStartPanel));
      if (rawLayout === "guided" || rawLayout === "simple") setSkillEditorLayout(rawLayout);
      onMysticCodeGenderChange?.(rawGender === "male" ? "male" : "female");
    } catch (err) {
      setError(String(err));
    }
  }, [applySettings, onMysticCodeGenderChange]);

  const saveSkillEditorLayout = async (value: SkillEditorLayout) => {
    setSaving(true); setError(null); setSavedMessage(null);
    try {
      const saved = await invoke<SkillEditorLayout>("set_skill_editor_layout", { value });
      setSkillEditorLayout(saved);
      onSkillEditorLayoutChange?.(saved);
      setSavedMessage("已保存");
    } catch (reason) { setError(String(reason)); }
    finally { setSaving(false); }
  };

  const saveMysticCodeGender = useCallback(async (value: MysticCodeGender) => {
    setSavingGender(true);
    setError(null);
    try {
      const saved = await invoke<MysticCodeGender>("set_mystic_code_gender", { value });
      onMysticCodeGenderChange?.(saved === "male" ? "male" : "female");
      setSavedMessage("已保存");
    } catch (err) {
      setError(String(err));
    } finally {
      setSavingGender(false);
    }
  }, [onMysticCodeGenderChange]);

  const saveBattleStartPanel = useCallback(
    async (value: BattleStartPanel) => {
      setSaving(true);
      setError(null);
      setSavedMessage(null);
      try {
        const saved = normalizeBattleStartPanel(
          await invoke<BattleStartPanel>("set_battle_start_panel", { value })
        );
        setBattleStartPanel(saved);
        onBattleStartPanelChange?.(saved);
        setSavedMessage("已保存");
      } catch (err) {
        setError(String(err));
      } finally {
        setSaving(false);
      }
    },
    [onBattleStartPanelChange]
  );

  useEffect(() => {
    if (active) {
      void loadSettings();
    }
  }, [active, loadSettings]);

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    void invoke<WindowChrome | null>("get_window_chrome")
      .then((chrome) => {
        if (!cancelled && chrome?.version) {
          setAppVersion(chrome.version);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [active]);

  const saveBondStopSetting = useCallback(
    async (command: string, value: boolean) => {
      setSaving(true);
      setError(null);
      setSavedMessage(null);
      try {
        const settings = normalizeRecognitionSettings(
          await invoke<RecognitionSettings>(command, { value })
        );
        applySettings(settings);
        setSavedMessage("已保存");
      } catch (err) {
        setError(String(err));
      } finally {
        setSaving(false);
      }
    },
    [applySettings]
  );

  const openBondLevelUpScreenshotFolder = useCallback(async () => {
    setSaving(true);
    setError(null);
    setSavedMessage(null);
    try {
      await invoke("open_bond_level_up_screenshot_folder");
      setSavedMessage("已打开截图文件夹");
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }, []);

  const saveEnableExtraClassFilter = useCallback(async (value: boolean) => {
    setSaving(true);
    setError(null);
    setSavedMessage(null);
    try {
      const settings = normalizeRecognitionSettings(
        await invoke<RecognitionSettings>("set_enable_extra_class_filter", { value })
      );
      applySettings(settings);
      setSavedMessage("已保存");
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }, [applySettings]);

  const saveAutoFriendRequest = useCallback(async (value: boolean) => {
    setSaving(true);
    setError(null);
    try {
      applySettings(normalizeRecognitionSettings(
        await invoke<RecognitionSettings>("set_auto_friend_request", { value })
      ));
      setSavedMessage("已保存");
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }, [applySettings]);

  const updateHelp = updateInstallError ? (
    <Text size="1" color="red" role="alert">更新失败：{updateInstallError}</Text>
  ) : updateCheckNotice?.kind === "error" ? (
    <Text size="1" color="red" role="alert">{updateCheckNotice.message}</Text>
  ) : availableUpdate ? (
    <Text size="1" color="blue">
      发现新版本 v{availableUpdate.version}
      {updateInstalling && updateProgressText ? `（${updateProgressText}）` : ""}
    </Text>
  ) : updateCheckNotice?.kind === "upToDate" ? (
    <Text size="1" color="green">{updateCheckNotice.message}</Text>
  ) : undefined;

  return (
    <Box className="settings-section-panel settings-basic">
      <Flex direction="column" className="recognition-setting-block">
        <section className="settings-basic-group" aria-label="应用更新与反馈">
          <Heading as="h3" size="3" className="settings-basic-group-title">应用更新与反馈</Heading>
          <SettingsRow
            label="新手教程与功能指南"
            description="查看连接设备、清理关卡、同步账号和自动排程的操作步骤"
          >
            <Flex direction="column" align="end" gap="2">
              <Button type="button" size="1" onClick={() => setGuideOpen(true)}>重新打开引导</Button>
              <GuideLinks compact />
            </Flex>
            {guideOpen && <WelcomeGuideDialog onClose={() => setGuideOpen(false)} />}
          </SettingsRow>
          <SettingsRow
            label="启动时自动联网检查更新"
            description="启动应用及后台每 4 小时自动检查 GitHub 仓库最新版本，发现新版本时提醒更新"
          >
            <DiamondSwitch
              aria-label="启动时自动联网检查更新"
              checked={autoCheckOnStartup ?? true}
              disabled={savingAutoCheck}
              onCheckedChange={(value) => void saveAutoCheck(value)}
            />
          </SettingsRow>
          <SettingsRow
            label="检查应用更新"
            description={`${forkAttribution.forkDisplayName}${appVersion ? ` v${appVersion}` : ""} · 支持签名应用内一键更新；国服关卡目录可在「国服关卡资料」刷新免发版更新`}
            help={updateHelp}
          >
            {availableUpdate ? (
              <Flex gap="2" wrap="wrap" align="center" justify="end">
                <Button
                  type="button"
                  size="1"
                  variant="ghost"
                  color="gray"
                  disabled={updateChecking || updateInstalling || !onCheckForUpdates}
                  onClick={onCheckForUpdates}
                >
                  重检
                </Button>
                {availableUpdate.canInstall && (
                  <Button
                    type="button"
                    size="1"
                    disabled={updateChecking || updateInstalling || !onInstallUpdate}
                    onClick={onInstallUpdate}
                  >
                    {updateInstalling && <Spinner size="1" />}
                    {updateInstalling ? (updateProgressText ?? "更新中…") : `更新 v${availableUpdate.version}`}
                  </Button>
                )}
                <Button
                  type="button"
                  size="1"
                  variant={availableUpdate.canInstall ? "soft" : "solid"}
                  aria-label={availableUpdate.canInstall ? "更新 GitHub ↗" : undefined}
                  onClick={() => void openExternalUrl(availableUpdate.releaseUrl).catch((err) => {
                    setError(`打开更新页面失败：${String(err)}`);
                  })}
                >
                  {availableUpdate.canInstall ? "GitHub ↗" : `前往 GitHub 下载 v${availableUpdate.version}`}
                </Button>
              </Flex>
            ) : (
              <Button
                type="button"
                size="2"
                variant="soft"
                disabled={updateChecking || updateInstalling || !onCheckForUpdates}
                onClick={onCheckForUpdates}
              >
                {updateChecking ? <Spinner size="1" /> : null}
                {updateChecking ? "检测中…" : "检查更新"}
              </Button>
            )}
          </SettingsRow>
          <SettingsRow
            label="意见反馈与许愿池"
            description="提交功能想法、查看高票需求或反馈 Bug（请勿将本分支衍生问题报给原项目 Mash；识别异常建议附带状态栏导出的脱敏诊断包）"
            help={feedbackError ? <Text size="1" color="red" role="alert">{feedbackError}</Text> : undefined}
          >
            <Button
              type="button"
              size="1"
              variant="soft"
              onClick={() => openFeedbackLink(forkAttribution.forkFeedbackFormUrl)}
            >
              免登录反馈
            </Button>
            <Button
              type="button"
              size="1"
              variant="ghost"
              color="gray"
              onClick={() => openFeedbackLink(forkAttribution.forkIssuesUrl)}
            >
              GitHub ↗
            </Button>
          </SettingsRow>
        </section>
        <section className="settings-basic-group" aria-label="外观">
          <Heading as="h3" size="3" className="settings-basic-group-title">外观</Heading>
          <SettingsRow label="主题" description="选择界面主题颜色"
            help={colorThemeError && <Text size="1" color="red" role="alert">{colorThemeError}</Text>}>
            <Select.Root value={colorTheme ?? ""}
              onValueChange={(value) => void saveColorTheme(value)}
              disabled={savingColorTheme || !colorTheme || !onColorThemeChange}>
              <Select.Trigger aria-label="主题" className="recognition-mode-select"
                placeholder={colorThemeError ? "读取失败" : "正在读取…"} />
              <Select.Content position="popper" className="settings-select-menu">
                <Select.Item value="blue">琉璃蓝</Select.Item>
                <Select.Item value="violet">星象紫</Select.Item>
                <Select.Item value="gold">香槟金</Select.Item>
              </Select.Content>
            </Select.Root>
            {colorThemeError && onColorThemeReload && (
              <Button size="1" variant="ghost" onClick={() => void onColorThemeReload()}>重试</Button>
            )}
          </SettingsRow>
          <SettingsRow label="工坊伴侣插画" description="在工坊总览中显示达·芬奇与运行提示">
            <DiamondSwitch
              aria-label="工坊伴侣插画"
              checked={showWorkshopCompanion}
              disabled={savingCompanion || !onShowWorkshopCompanionChange}
              onCheckedChange={(value) => void saveCompanion(value)}
            />
          </SettingsRow>
          <SettingsRow label="技能设置" description="可切换经典模式或简易模式（Chaldea 模式）">
            <Select.Root value={skillEditorLayout} onValueChange={value => void saveSkillEditorLayout(value as SkillEditorLayout)} disabled={saving}>
              <Select.Trigger aria-label="技能设置" className="recognition-mode-select" />
              <Select.Content position="popper" className="settings-select-menu">
                <Select.Item value="guided">经典模式</Select.Item>
                <Select.Item value="simple">简易模式（Chaldea 模式）</Select.Item>
              </Select.Content>
            </Select.Root>
          </SettingsRow>
          <SettingsRow label="御主性别" description={`仅影响 ${forkAttribution.forkDisplayName} 中的御主显示`}>
            <Select.Root value={mysticCodeGender ?? "female"}
              onValueChange={(value) => void saveMysticCodeGender(value as MysticCodeGender)} disabled={saving || savingGender}>
              <Select.Trigger aria-label="御主性别" className="recognition-mode-select" />
              <Select.Content position="popper" className="settings-select-menu">
                <Select.Item value="female">女</Select.Item>
                <Select.Item value="male">男</Select.Item>
              </Select.Content>
            </Select.Root>
          </SettingsRow>
        </section>
        {active && <WebhookSetting />}
        <section className="settings-basic-group" aria-label="运行">
          <Heading as="h3" size="3" className="settings-basic-group-title">运行</Heading>
          {server && (
            <SettingsRow label="游戏区服" description="推图和自动排程仅国服可用">
              <Select.Root value={server} disabled={saving} onValueChange={value => {
                setSaving(true);
                setError(null);
                void invoke("set_server", { value }).catch(err => setError(String(err))).finally(() => setSaving(false));
              }}>
                <Select.Trigger aria-label="游戏区服" className="recognition-mode-select" />
                <Select.Content position="popper" className="settings-select-menu">
                  {SERVERS.map(option => <Select.Item key={option} value={option}>{SERVER_LABELS[option]}</Select.Item>)}
                </Select.Content>
              </Select.Root>
            </SettingsRow>
          )}
          {active && server === "CN" && <StormPodSetting />}
          <TouchControlSetting active={active} />
          <SettingsRow label="自动展开" description="控制开始战斗后自动展开面板">
            <Select.Root value={battleStartPanel}
              onValueChange={(value) => void saveBattleStartPanel(value as BattleStartPanel)} disabled={saving}>
              <Select.Trigger aria-label="自动展开" className="recognition-mode-select" />
              <Select.Content position="popper" className="settings-select-menu">
                <Select.Item value="operationLog">操作日志</Select.Item>
                <Select.Item value="runStatus">运行状态</Select.Item>
                <Select.Item value="none">不弹出</Select.Item>
              </Select.Content>
            </Select.Root>
          </SettingsRow>
          <SettingsRow label="额外职阶筛选" description={<><strong>此为国服特有功能</strong>，助战为额外职阶时，可长按并选择具体职阶</>}>
            <DiamondSwitch checked={enableExtraClassFilter} onCheckedChange={(value) => void saveEnableExtraClassFilter(value)}
              disabled={saving} aria-label="额外职阶筛选" />
          </SettingsRow>
          <SettingsRow label="自动申请好友" description="结算页的申请好友按钮处于激活状态时自动申请好友">
            <DiamondSwitch checked={autoFriendRequest} onCheckedChange={(value) => void saveAutoFriendRequest(value)}
              disabled={saving} aria-label="自动申请好友" />
          </SettingsRow>
        </section>
        <section className="settings-basic-group" aria-label="牵绊">
          <Heading as="h3" size="3" className="settings-basic-group-title">牵绊</Heading>
          <SettingsRow label="自动截图" description="牵绊升级后自动截图并保存">
            <Button size="1" variant="ghost" className="settings-folder-action"
              onClick={() => void openBondLevelUpScreenshotFolder()} disabled={saving}>打开截图文件夹 <span aria-hidden="true">↗</span></Button>
            <DiamondSwitch checked={autoCaptureBondLevelUp} disabled={saving} aria-label="自动截图"
              onCheckedChange={(value) => void saveBondStopSetting("set_auto_capture_bond_level_up", value)} />
          </SettingsRow>
          <SettingsRow label="升级自动停止" description="任意牵绊升级后自动停止">
            {stopOnBondMaxLevel ? (
              <Tooltip content={server === "CN"
                ? "「编队出击 → 运行设置 → 自动续刷」里的「有人满绊时停止」已开启；关闭后可修改此项"
                : "牵绊满级自动停止已开启；关闭满级开关后可修改此项"}>
                <Box tabIndex={0}>
                  <DiamondSwitch checked={stopOnBondLevelUp} disabled aria-label="升级自动停止"
                    onCheckedChange={(value) => void saveBondStopSetting("set_stop_on_bond_level_up", value)} />
                </Box>
              </Tooltip>
            ) : <DiamondSwitch checked={stopOnBondLevelUp} disabled={saving} aria-label="升级自动停止"
              onCheckedChange={(value) => void saveBondStopSetting("set_stop_on_bond_level_up", value)} />}
          </SettingsRow>
          {/* CN keeps this switch beside automatic lanterns in the run settings. */}
          {server !== "CN" && <SettingsRow label="满级自动停止" description="结算识别到牵绊升至 10～15 级时停止连战，保留升级画面供核对">
            <DiamondSwitch checked={stopOnBondMaxLevel} disabled={saving} aria-label="满级自动停止"
              onCheckedChange={(value) => void saveBondStopSetting("set_stop_on_bond_max_level", value)} />
          </SettingsRow>}
        </section>
        <Flex align="center" gap="2">
          {saving && (
            <Text size="1" color="gray">
              保存中…
            </Text>
          )}
          {savedMessage && !saving && (
            <Text size="1" color="green">
              {savedMessage}
            </Text>
          )}
          {error && !saving && (
            <Text size="1" color="red">
              {error}
            </Text>
          )}
        </Flex>

      </Flex>
    </Box>
  );
}
