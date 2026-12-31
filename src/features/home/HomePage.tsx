import { useEffect, useRef, useState } from "react";
import { Avatar, Button, Dialog, Flex, IconButton, Text } from "@radix-ui/themes";
import {
  ArrowRightIcon, BarChartIcon, BookmarkIcon, CalendarIcon, CheckIcon, ChevronDownIcon,
  ChevronRightIcon, Cross1Icon, CubeIcon, FileTextIcon, GlobeIcon, LayersIcon,
  LightningBoltIcon, LockClosedIcon, MagicWandIcon, MixIcon, PersonIcon, PlusCircledIcon,
  ReaderIcon, RocketIcon, StarFilledIcon, StarIcon, TokensIcon, UpdateIcon,
} from "@radix-ui/react-icons";
import companionImage from "../../assets/davinci-companion.webp";
import goldFruitImage from "../../../src-tauri/resources/images/item_fruit_golden.png";
import saintQuartzImage from "../../../src-tauri/resources/images/item_saint_quartz.png";
import { InlineError } from "../../components/common/InlineError";
import { convertFileSrc, invoke, listen } from "../../tauri";
import { formatInvokeError } from "../../utils/formatInvokeError";
import { masterFacePath, masterFigurePath, type MysticCode } from "../../types/mysticCode";
import type { MysticCodeGender } from "../../types/appUiSettings";
import type { CnActiveWorkflows } from "../../types/activeWorkflows";
import type { AutomationStatusPayload } from "../../types/automation";
import { isBattleRunActive, type BattleDailyStatistics, type BattleRunStatus } from "../../types/battleRunStatus";
import type { ZeroApQueuePreset } from "../../types/chapterClear";
import type { ChaldeaAccountSnapshot } from "../../types/chaldeaAccount";
import type { EmberContinuationDraft } from "../../types/emberWorkflow";
import type { LotteryDrawStatus } from "../../types/lotteryDraw";
import type { Server } from "../../types/server";
import { useAccountResourceCounts } from "../battle/useAccountResourceCounts";
import { YearReviewDialog } from "../chaldea/YearReviewDialog";
import { EmberPlanDialog } from "../quests/EmberPlanDialog";
import { ServantFeedDialog } from "./ServantFeedDialog";
import { useServantFeed } from "./useServantFeed";
import { POLL_INTERVAL_MS, type AdbStatus } from "../status/statusBarTypes";

interface HomePageProps {
  server?: Server | null;
  teamName?: string;
  battleRunStatus?: BattleRunStatus | null;
  battleDailyStatistics?: BattleDailyStatistics | null;
  showWorkshopCompanion?: boolean;
  onOpenChapterClear?: () => void;
  mysticCodes: MysticCode[];
  figureId: number;
  gender: MysticCodeGender;
  showSummon: boolean;
  showEnhancement: boolean;
  showRankUpQuest: boolean;
  onSelectFigure: (id: number) => Promise<void>;
  onOpenTeam: () => void;
  onOpenSummon: () => void;
  onOpenPacketCapture: () => void;
  onOpenLotteryDraw: () => void;
  onOpenCraftEssenceEnhancement: () => void;
  onOpenRankUpQuest: () => void;
  onNavigateBond?: () => Promise<void>;
  onNavigateEnhancement?: () => Promise<void>;
  onContinueEmber?: (draft: EmberContinuationDraft, questClass: string) => void;
  onOpenEmberQuests?: (questClass: string) => void;
  onOpenQuestGuide?: () => void;
  onOpenScheduler?: () => void;
  onOpenInterlude?: () => void;
  onOpenChaldea?: () => void;
  onOpenBondCalculator?: () => void;
  accountSnapshot?: ChaldeaAccountSnapshot | null;
}

export function HomePage({
  server = "JP",
  teamName,
  battleRunStatus = null,
  battleDailyStatistics = null,
  showWorkshopCompanion = true,
  onOpenChapterClear,
  mysticCodes,
  figureId,
  gender,
  showSummon,
  showEnhancement,
  showRankUpQuest,
  onSelectFigure,
  onOpenTeam,
  onOpenSummon,
  onOpenPacketCapture,
  onOpenLotteryDraw,
  onOpenCraftEssenceEnhancement,
  onOpenRankUpQuest,
  onNavigateBond,
  onNavigateEnhancement,
  onOpenEmberQuests,
  onContinueEmber,
  onOpenQuestGuide,
  onOpenScheduler,
  onOpenInterlude,
  onOpenChaldea,
  onOpenBondCalculator,
  accountSnapshot = null,
}: HomePageProps) {
  const [emberPlanOpen, setEmberPlanOpen] = useState(false);
  const [feedOpen, setFeedOpen] = useState(false);
  const servantFeed = useServantFeed(!!onNavigateEnhancement);
  const [navigating, setNavigating] = useState(false);
  const [navigationError, setNavigationError] = useState(false);
  const [navigationMessage, setNavigationMessage] = useState("");
  const [pickerOpen, setPickerOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [figureClip, setFigureClip] = useState<string>();
  const figurePixels = useRef<ImageData | null>(null);
  const selected = mysticCodes.find((code) => code.id === figureId);
  const imagePath = selected ? masterFigurePath(selected, gender) : null;
  const available = mysticCodes.filter((code) => code.masterFigureFemalePath && code.masterFigureMalePath);

  async function navigate(action: () => Promise<void>, message: string) {
    setNavigating(true);
    setNavigationError(false);
    setNavigationMessage("正在打开游戏菜单…");
    try {
      await action();
      setNavigationMessage(message);
    } catch (error) {
      setNavigationError(true);
      setNavigationMessage(formatInvokeError(error));
    } finally {
      setNavigating(false);
    }
  }

  useEffect(() => {
    figurePixels.current = null;
    setFigureClip(undefined);
  }, [imagePath]);

  // 缓存立绘透明像素，用于将右键更换区域限制在人物轮廓内。
  const rememberFigurePixels = (image: HTMLImageElement) => {
    figurePixels.current = null;
    try {
      const canvas = document.createElement("canvas");
      canvas.width = image.naturalWidth;
      canvas.height = image.naturalHeight;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      if (!context) return;
      context.drawImage(image, 0, 0);
      const pixels = context.getImageData(0, 0, canvas.width, canvas.height);
      figurePixels.current = pixels;
      let left = pixels.width;
      let top = pixels.height;
      let right = -1;
      let bottom = -1;
      for (let y = 0; y < pixels.height; y += 1) {
        for (let x = 0; x < pixels.width; x += 1) {
          if (pixels.data[(y * pixels.width + x) * 4 + 3] < 16) continue;
          left = Math.min(left, x);
          top = Math.min(top, y);
          right = Math.max(right, x);
          bottom = Math.max(bottom, y);
        }
      }
      if (right >= left) {
        setFigureClip(`inset(${top / pixels.height * 100}% ${(pixels.width - right - 1) / pixels.width * 100}% ${(pixels.height - bottom - 1) / pixels.height * 100}% ${left / pixels.width * 100}%)`);
      }
    } catch {
      // Some asset protocols do not allow reading image pixels; the image bounds remain usable.
    }
  };

  const openFigurePicker = (event: React.MouseEvent<HTMLImageElement>) => {
    const pixels = figurePixels.current;
    if (pixels) {
      const bounds = event.currentTarget.getBoundingClientRect();
      if (bounds.width > 0 && bounds.height > 0) {
        const x = Math.floor((event.clientX - bounds.left) * pixels.width / bounds.width);
        const y = Math.floor((event.clientY - bounds.top) * pixels.height / bounds.height);
        if (x < 0 || y < 0 || x >= pixels.width || y >= pixels.height) return;
        if (pixels.data[(y * pixels.width + x) * 4 + 3] < 16) return;
      }
    }
    event.preventDefault();
    setPickerOpen(true);
  };

  const chooseFigure = async (id: number) => {
    setSaving(true);
    setSaveError(null);
    try {
      await onSelectFigure(id);
      setPickerOpen(false);
    } catch (error) {
      setSaveError(`保存立绘失败：${formatInvokeError(error)}`);
    } finally {
      setSaving(false);
    }
  };

  const [guideCollapsed, setGuideCollapsed] = useState<boolean | null>(null);
  const [guideSaving, setGuideSaving] = useState(false);
  const [guideError, setGuideError] = useState("");
  useEffect(() => {
    let live = true;
    void invoke<boolean>("get_home_onboarding_dismissed").then(dismissed => {
      if (live) setGuideCollapsed(current => current ?? dismissed);
    }).catch(() => {});
    return () => { live = false; };
  }, []);

  const cn = server === "CN";
  const { connected, preset, workflows } = useWorkshopProgress(cn);
  const account = accountSnapshot?.server === server ? accountSnapshot : null;
  const { snapshot: resources } = useAccountResourceCounts(
    [server, account?.accountId, account?.revision].join(":"), server != null,
  );
  const counts = resources?.status === "available" && resources.server === server ? resources.counts : null;
  // A partial sync can leave contradictory quartz totals. Rust marks those balances unknown.
  const qp = resources && !counts ? null : account?.master.qp;
  const team = teamName ?? "尚未选择队伍";
  const total = preset?.totalQuests;
  const claimed = preset?.claimedQuests;
  const complete = total != null && total > 0 && claimed === total;
  const toggleGuide = async () => {
    setGuideSaving(true);
    setGuideError("");
    try {
      const saved = await invoke<boolean>("set_home_onboarding_dismissed", { value: !guideCollapsed });
      setGuideCollapsed(saved);
    } catch {
      setGuideError("保存新手引导设置失败，请重试。");
    } finally {
      setGuideSaving(false);
    }
  };

  return (
    <main className="home-page" aria-label="工坊总览">
      {!guideCollapsed && (
        <section className="workshop-glass home-guide" aria-label="新手引导">
          <strong><MagicWandIcon />新手引导</strong>
          <ol>
            <GuideStep number={1} done={connected}>连接模拟器</GuideStep>
            <GuideStep number={2} done={!!teamName}>选择周回队伍</GuideStep>
            <GuideStep number={3} done={cn ? complete : isBattleRunActive(battleRunStatus)}>
              {cn ? "选择推图模式" : "确认出击设置"}
            </GuideStep>
          </ol>
          <IconButton aria-label="收起新手引导" title="收起新手引导" color="gray" variant="ghost" disabled={guideSaving} onClick={toggleGuide}>
            <Cross1Icon />
          </IconButton>
        </section>
      )}

      <div className="workshop-grid">
        <div className="workshop-main">
          <section className="workshop-glass home-mission">
            <Astrolabe />
            <div className="mission-heading">
              <h1>{cn ? "推图" : "当前编队 · 自动出击"}</h1>
              {cn && <span className="mission-safety"><LockClosedIcon />禁石 · 禁令咒</span>}
            </div>
            {cn ? (
              <>
                <p>第 2 部第 1 章 → 奏章Ⅳ{total != null && <> · {total} 关</>}</p>
                <div className="mission-progress">
                  <div>自由关首通进度 <strong>{claimed ?? "--"} / {total ?? "--"}</strong></div>
                  {total != null && total > 0 && claimed != null && (
                    <progress aria-label="首通进度" value={claimed} max={total} />
                  )}
                </div>
              </>
            ) : (
              <p>选择周回队伍，配置指令与出击条件。</p>
            )}
            <div className="mission-team"><PersonIcon /><span title={team}>当前队伍 · {team}</span></div>
            <div className="mission-actions">
              <Button size="3" onClick={cn ? onOpenChapterClear : onOpenTeam}>
                {cn ? "前往推图" : "前往编队"}<ArrowRightIcon />
              </Button>
              {cn && <Button variant="outline" size="3" onClick={onOpenTeam}>切换编队</Button>}
            </div>
          </section>

          <nav className="home-launches" aria-label="快捷启动">
            <QuickLaunch icon={<RocketIcon />} title="编队出击" detail={team} onClick={onOpenTeam} />
            {cn && onOpenScheduler
              ? <QuickLaunch icon={<CalendarIcon />} title="自动排程" detail="回体与任务调度" onClick={onOpenScheduler} />
              : showRankUpQuest && <QuickLaunch icon={<LightningBoltIcon />} title="强化任务" detail="从者强化关卡" onClick={onOpenRankUpQuest} />}
            {cn && onOpenQuestGuide
              ? <QuickLaunch icon={<ReaderIcon />} title="国服关卡资料与种火" detail="查询掉落与选关" onClick={onOpenQuestGuide} />
              : onOpenChaldea && <QuickLaunch icon={<UpdateIcon />} title="迦勒底同步" detail="更新账号与道具" onClick={onOpenChaldea} />}
            <YearReviewDialog onOpenSync={onOpenChaldea} trigger={
              <button type="button" className="workshop-glass home-quick home-almanac" aria-label="星之年鉴">
                <StarFilledIcon /><ChevronRightIcon /><strong>星之年鉴</strong><span title="年度召唤与战绩">年度召唤与战绩</span>
              </button>
            } />
          </nav>

          <section className="workshop-glass home-tools" aria-label="更多工坊工具">
            <div className="tools-heading">
              <h2>更多工坊工具</h2>
              {guideCollapsed && (
                <button type="button" className="home-link" disabled={guideSaving} onClick={toggleGuide}>展开新手引导<ChevronDownIcon /></button>
              )}
            </div>
            <div className="tool-pills">
              {onOpenEmberQuests && <button type="button" onClick={() => setEmberPlanOpen(true)}><CubeIcon />种火规划</button>}
              {showEnhancement && <button type="button" onClick={onOpenCraftEssenceEnhancement}><LayersIcon />礼装强化</button>}
              {showSummon && <button type="button" onClick={onOpenSummon}><StarIcon />友情点召唤</button>}
              <button type="button" onClick={onOpenLotteryDraw}><MixIcon />奖池抽取</button>
              {cn && showRankUpQuest && <button type="button" onClick={onOpenRankUpQuest}><LightningBoltIcon />强化任务</button>}
              {onOpenInterlude && <button type="button" onClick={onOpenInterlude}><BookmarkIcon />幕间物语</button>}
              {onNavigateEnhancement && (
                <button type="button" onClick={() => setFeedOpen(true)}>
                  <PlusCircledIcon />{servantFeed.feed?.stage === "running" ? "从者强化中…" : "从者强化"}
                </button>
              )}
              {onNavigateBond && (
                <button type="button" disabled={navigating}
                  onClick={() => void navigate(onNavigateBond, "已到达牵绊等级上限开放的从者选择页")}>
                  <MagicWandIcon />梦火
                </button>
              )}
              {onOpenBondCalculator && <button type="button" onClick={onOpenBondCalculator}><BarChartIcon />羁绊计算</button>}
              <button type="button" onClick={onOpenPacketCapture}><GlobeIcon />数据抓取</button>
            </div>
            {guideError && <InlineError message={guideError} />}
            {(servantFeed.feed?.stage === "running" || servantFeed.feed?.stage === "needsCheck") && !feedOpen && (
              <Text as="div" size="2" role="status">{servantFeed.feed.message}</Text>
            )}
            {navigationMessage && (navigationError
              ? <InlineError message={navigationMessage} />
              : <Text as="div" size="2" role="status">{navigationMessage}</Text>
            )}
          </section>
        </div>

        <aside className="workshop-side">
          {showWorkshopCompanion && (
            <WorkshopCompanion workflows={workflows} battle={battleRunStatus} connected={connected} hasTeam={!!teamName} />
          )}
          <section className="workshop-glass home-ledger" aria-label="迦勒底概览">
            <div className="ledger-heading">
              <h2><FileTextIcon />迦勒底概览</h2>
              {onOpenChaldea && (
                <button type="button" className="home-link" onClick={onOpenChaldea}>同步迦勒底账本 →</button>
              )}
            </div>
            <dl>
              <LedgerItem icon={<img src={saintQuartzImage} alt="" />} label="圣晶石" value={counts?.saintQuartz} />
              <LedgerItem icon={<img src={goldFruitImage} alt="" />} label="黄金果实" value={counts?.gold} />
              <LedgerItem icon={<TokensIcon />} label="QP" value={qp} />
              <LedgerItem icon={<BarChartIcon />} label="今日战斗场次" value={battleDailyStatistics?.completedRuns} />
            </dl>
            <div className="home-figure-trigger">
              {imagePath ? (
                <img
                  src={convertFileSrc(imagePath)}
                  crossOrigin="anonymous"
                  alt={selected?.name ?? "御主立绘"}
                  title="右键更换御主立绘"
                  tabIndex={0}
                  style={figureClip ? { clipPath: figureClip } : undefined}
                  onLoad={(event) => rememberFigurePixels(event.currentTarget)}
                  onContextMenu={openFigurePicker}
                  onKeyDown={(event) => {
                    if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) {
                      event.preventDefault();
                      setPickerOpen(true);
                    }
                  }}
                />
              ) : (
                <span
                  className="home-figure-placeholder"
                  title="右键更换御主立绘"
                  onContextMenu={(event) => {
                    event.preventDefault();
                    setPickerOpen(true);
                  }}
                >未找到御主立绘，请更新资源包</span>
              )}
              <button type="button" className="home-link" onClick={() => setPickerOpen(true)}
                onContextMenu={event => { event.preventDefault(); setPickerOpen(true); }}>
                更换御主立绘
              </button>
            </div>
          </section>
        </aside>
      </div>

      {onOpenEmberQuests && (
        <EmberPlanDialog
          open={emberPlanOpen}
          onOpenChange={setEmberPlanOpen}
          hideTrigger
          onFind={onOpenEmberQuests}
          onContinue={onContinueEmber}
          accountSnapshot={account}
          onOpenChaldea={onOpenChaldea}
        />
      )}

      {onNavigateEnhancement && (
        <ServantFeedDialog
          open={feedOpen}
          onOpenChange={setFeedOpen}
          feed={servantFeed.feed}
          onFeed={servantFeed.setFeed}
          loadError={servantFeed.error}
          onOpenPage={onNavigateEnhancement}
        />
      )}

      <Dialog.Root open={pickerOpen} onOpenChange={setPickerOpen}>
        <Dialog.Content className="home-figure-dialog">
          <Dialog.Title>更换御主立绘</Dialog.Title>
          <Dialog.Description size="2" color="gray">只更换主页立绘，不影响队伍的御主礼装。</Dialog.Description>
          {available.length === 0 ? (
            <Text size="2" color="gray">未找到可用立绘，请更新资源包。</Text>
          ) : (
            <div className="home-figure-options">
              {available.map((code) => {
                const face = masterFacePath(code, gender);
                return (
                  <button
                    type="button"
                    key={code.id}
                    className="home-figure-option"
                    aria-pressed={code.id === figureId}
                    disabled={saving}
                    onClick={() => void chooseFigure(code.id)}
                  >
                    <Avatar src={face ? convertFileSrc(face) : undefined} fallback={code.name.slice(0, 1)} size="5" radius="small" />
                    <span>{code.name}</span>
                  </button>
                );
              })}
            </div>
          )}
          <InlineError message={saveError} />
          <Flex justify="end" mt="4">
            <Dialog.Close>
              <Button variant="soft" color="gray" disabled={saving}>关闭</Button>
            </Dialog.Close>
          </Flex>
        </Dialog.Content>
      </Dialog.Root>
    </main>
  );
}

function GuideStep({ number, done, children }: { number: number; done: boolean; children: string }) {
  return (
    <li className="guide-step" data-done={done}>
      <span className="guide-index" role={done ? "img" : undefined} aria-label={done ? "已完成" : undefined}>
        {done ? <CheckIcon /> : number}
      </span>
      {children}
    </li>
  );
}

function Astrolabe() {
  return (
    <svg className="workshop-astrolabe" viewBox="-120 -120 240 240" fill="none" aria-hidden="true">
      <g stroke="currentColor" strokeWidth=".8">
        <circle r="109" /><circle r="96" /><circle r="90" /><circle r="62" />
        <ellipse rx="108" ry="45" transform="rotate(-32)" />
        <ellipse rx="108" ry="45" transform="rotate(58)" />
        <path d="M-110 0H110M0 -110V110M-78 -78L78 78M-78 78L78 -78" />
        <path d="M0 -90L78 45H-78ZM0 90L78 -45H-78Z" />
        <circle r="102" strokeDasharray="1 5.6759" strokeWidth="5" />
      </g>
      <g fill="var(--workshop-gold)">
        <path d="M0 -45L6 -6L36 0L6 6L0 45L-6 6L-36 0L-6 -6Z" />
        <circle cx="-78" cy="45" r="3.5" /><circle cx="78" cy="-45" r="3.5" />
        <path d="M-91 -66l3 9 9 3-9 3-3 9-3-9-9-3 9-3Z" />
      </g>
    </svg>
  );
}

// The dock remains independent. Read the ledger again when the device or a clear changes.
function useWorkshopProgress(cn: boolean) {
  const [device, setDevice] = useState<AdbStatus | null>(null);
  const [workflows, setWorkflows] = useState<CnActiveWorkflows | null>(null);
  const [preset, setPreset] = useState<ZeroApQueuePreset | null>(null);

  useEffect(() => {
    let live = true;
    let timer: number;
    async function poll() {
      const next = await invoke<AdbStatus | null>("check_adb").catch(() => ({ connected: false, deviceName: null }));
      if (!live) return;
      // Null means the poll was skipped, not that the device is gone.
      if (next) setDevice(next);
      timer = window.setTimeout(poll, POLL_INTERVAL_MS);
    }
    void poll();
    return () => { live = false; window.clearTimeout(timer); };
  }, []);

  const serial = device?.deviceName;
  useEffect(() => {
    if (!cn) return;
    let live = true;
    let presetRequest = 0;
    let workflowRequest = 0;
    const refreshPreset = async () => {
      const request = ++presetRequest;
      const next = await invoke<ZeroApQueuePreset>("get_cn_zero_ap_queue_preset").catch(() => null);
      if (live && request === presetRequest) setPreset(next);
    };
    const refreshWorkflows = async () => {
      const request = ++workflowRequest;
      const next = await invoke<CnActiveWorkflows>("get_cn_active_workflows").catch(() => null);
      if (live && request === workflowRequest) setWorkflows(next);
    };
    const refresh = () => { void refreshPreset(); void refreshWorkflows(); };
    const reset = () => {
      setPreset(null);
      setWorkflows(null);
      refresh();
    };
    reset();
    const timer = window.setInterval(refreshWorkflows, POLL_INTERVAL_MS);
    const subscriptions = [
      listen("cn-chapter-clear-workflow", refresh),
      listen("cn-scheduler-updated", refreshWorkflows),
      listen("cn-workflow-dock-updated", refreshWorkflows),
      listen("profile-changed", reset),
    ];
    return () => {
      live = false;
      window.clearInterval(timer);
      for (const sub of subscriptions) void sub.then(stop => stop()).catch(() => {});
    };
  }, [cn, serial]);

  return { connected: device?.connected === true, preset: cn ? preset : null, workflows: cn ? workflows : null };
}

const runners = [
  ["get_automation_status", "automation-status"],
  ["get_enhancement_automation_status", "enhancement-automation-status"],
  ["get_craft_essence_enhancement_automation_status", "craft-essence-enhancement-automation-status"],
  ["get_friend_point_summon_automation_status", "friend-point-summon-automation-status"],
  ["get_lottery_draw_status", "lottery-draw-status"],
] as const;

function WorkshopCompanion({ workflows, battle, connected, hasTeam }: {
  workflows: CnActiveWorkflows | null;
  battle: BattleRunStatus | null;
  connected: boolean;
  hasTeam: boolean;
}) {
  type Runner = AutomationStatusPayload | LotteryDrawStatus;
  const [states, setStates] = useState<Record<string, Runner["status"]>>({});
  useEffect(() => {
    let live = true;
    const subscriptions = runners.map(([command, event]) => {
      let received = false;
      const update = (value: Runner) => {
        if (live && value) setStates(current => ({ ...current, [event]: value.status }));
      };
      const subscription = listen<Runner>(event, ({ payload }) => { received = true; update(payload); });
      void invoke<Runner>(command).then(value => { if (!received) update(value); }).catch(() => {});
      return subscription;
    });
    return () => {
      live = false;
      for (const sub of subscriptions) void sub.then(stop => stop()).catch(() => {});
    };
  }, []);

  const { chapterClear: chapter, scheduler, ember, bond, maintenance } = workflows ?? {};
  const chapterClear = chapter?.stage === "completed" || chapter?.stage === "stopped" ? null : chapter;
  const phases = Object.values(states);
  const waiting = chapter?.bondRotation?.needsVerification || phases.includes("paused") || battle?.phase === "paused" || chapterClear?.awaitingManualConfirmation
    || chapterClear?.stage === "paused" || chapterClear?.stage === "interrupted"
    || scheduler?.phase === "paused" || scheduler?.phase === "circuitBroken"
    || ember?.stage.startsWith("awaiting") || ember?.stage === "interrupted"
    || bond?.phase === "awaitingApproval" || bond?.phase === "submitted" || bond?.phase === "opened"
    || maintenance?.canRetry || maintenance?.needsVerification || maintenance?.phase === "paused" || maintenance?.phase === "restockPending" || maintenance?.phase === "enhancePending";
  const running = isBattleRunActive(battle) || phases.some(s => s === "starting" || s === "running" || s === "stopping")
    || !!chapterClear
    || scheduler?.phase === "running" || scheduler?.phase === "sleeping"
    || (ember && !["completed", "failed", "stopped"].includes(ember.stage))
    || (bond && !["finished", "cancelled"].includes(bond.phase))
    || (maintenance && !["finished", "cancelled"].includes(maintenance.phase));
  const status = waiting ? "待确认" : running ? "运行中" : phases.length || workflows ? "空闲中" : "--";
  const tip = waiting ? "先看看任务提示，确认后再继续吧。"
    : scheduler?.phase === "sleeping" && !isBattleRunActive(battle) ? "排程正在休眠，下一轮会按计划继续。"
    : running ? "任务正在进行，进度可以在下方查看。"
    : status === "--" ? "暂时无法确认任务状态，请查看下方运行记录。"
    : !connected ? "先在下方连接模拟器，我在这里等你。"
    : !hasTeam ? "选好周回队伍，我们就可以出发了。"
    : "队伍已经选好，出发前再核对一下配置吧。";

  return (
    <section className="workshop-glass companion-card" aria-label="工坊伴侣">
      <div className="companion-frame">
        <img src={companionImage} alt="达·芬奇" />
      </div>
      <div className="companion-caption">
        <h2>工坊伴侣 · 达·芬奇</h2>
        <span className="companion-status" data-state={status} aria-live="polite">{status}</span>
        <p>{tip}</p>
      </div>
    </section>
  );
}

function QuickLaunch({ icon, title, detail, onClick }: {
  icon: React.ReactNode; title: string; detail: string; onClick: () => void;
}) {
  return (
    <button type="button" className="workshop-glass home-quick" aria-label={title} onClick={onClick}>
      {icon}<ChevronRightIcon /><strong>{title}</strong><span title={detail}>{detail}</span>
    </button>
  );
}

function LedgerItem({ icon, label, value }: {
  icon: React.ReactNode; label: string; value: number | null | undefined;
}) {
  return (
    <div>
      <dt>{icon}{label}</dt>
      <dd>{value == null ? "--" : value.toLocaleString("zh-CN")}</dd>
    </div>
  );
}
