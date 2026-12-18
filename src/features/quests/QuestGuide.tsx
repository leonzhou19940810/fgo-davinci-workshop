import { useEffect, useMemo, useRef, useState, type ComponentProps } from "react";
import { Badge, Box, Button, Checkbox, Dialog, Flex, Select, Tabs, Text, TextField } from "@radix-ui/themes";
import { ChevronDownIcon, MagnifyingGlassIcon, Pencil1Icon, ReloadIcon } from "@radix-ui/react-icons";
import { FooterNote } from "../../components/common/FooterNote";
import { InlineError } from "../../components/common/InlineError";
import { PageHeader } from "../../components/common/PageHeader";
import { invoke } from "../../tauri";
import type { ChaldeaAccountSnapshot } from "../../types/chaldeaAccount";
import type { ChapterClearStart } from "../../types/chapterClear";
import type { EmberBudget, EmberContinuationDraft } from "../../types/emberWorkflow";
import type { QuestBattleIntel, QuestGuidePage, QuestLocationResult, QuestRow } from "../../types/questGuide";
import { formatInvokeError } from "../../utils/formatInvokeError";
import { SnapshotFreshnessBadge } from "../chaldea/SnapshotFreshnessBadge";
import { ownedCatalogSummary } from "../chaldea/useChaldeaAccountSnapshot";
import { ProjectBar } from "../projects/ProjectBar";
import { ActivityQuestEntry } from "./ActivityQuestEntry";
import { ChapterClearPanel, type StoryPushDraftProps } from "./ChapterClearPanel";
import { QuestBattleIntelSummary } from "./QuestBattleIntelSummary";
import { QuestMapDialog } from "./QuestMapDialog";
import { SourceButton } from "./SourceButton";

const kinds: Record<string, string> = {
  all: "全部类型", ember: "种火本", grand: "戴冠战", raid: "柱子战", main: "主线", free: "自由关卡", event: "活动与日常",
  friendship: "幕间物语", warBoard: "战棋", autoExecute: "自动剧情",
};
const pageSize = 40;

export interface EmberFarm {
  team: string;
  continuation?: EmberContinuationDraft;
  clearContinuation?: () => void;
  start: (questId: number, ap: number, runs: number, budget?: EmberBudget) => Promise<void>;
}

function EmberFarmDialog({
  open,
  onOpenChange,
  quest,
  ap,
  farm,
  onEditTeam,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  quest: QuestRow;
  ap: number;
  farm: EmberFarm;
  onEditTeam?: () => void;
}) {
  const [runs, setRuns] = useState("1");
  const [autoFeed, setAutoFeed] = useState(false);
  const [cardsBudget, setCardsBudget] = useState("20");
  const [qpBudget, setQpBudget] = useState("");
  const [starting, setStarting] = useState(false);
  const [farmError, setFarmError] = useState("");

  const invalidRuns = !Number.isInteger(Number(runs)) || Number(runs) < 1 || Number(runs) > 4294967295;
  const invalidBudget = Boolean(
    farm.continuation &&
      autoFeed &&
      (!Number.isSafeInteger(Number(cardsBudget)) ||
        Number(cardsBudget) < 1 ||
        !Number.isSafeInteger(Number(qpBudget)) ||
        Number(qpBudget) < 1),
  );

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Content maxWidth="460px">
        <Dialog.Title>{farm.continuation ? "安排补刷并强化" : "安排补刷种火本"}</Dialog.Title>
        <Dialog.Description size="2" color="gray">
          {quest.name || quest.spot} · 画面显示 {ap} AP · 队伍「{farm.team}」
          {onEditTeam && (
            <>
              {" "}
              <Button
                type="button"
                size="1"
                variant="ghost"
                onClick={() => {
                  onOpenChange(false);
                  onEditTeam();
                }}
              >
                <Pencil1Icon />编辑编队
              </Button>
            </>
          )}
        </Dialog.Description>
        <Flex direction="column" gap="3" mt="3">
          {farm.continuation && (
            <Flex direction="column" gap="2" className="quest-farm-continuation">
              <Flex align="center" justify="between" gap="2" wrap="wrap">
                <Text size="2" weight="bold">
                  补刷后返回{farm.continuation.target.servant}，目标 Lv. {farm.continuation.goal}
                </Text>
                {farm.clearContinuation && (
                  <Button variant="ghost" size="1" onClick={farm.clearContinuation}>
                    取消返回强化
                  </Button>
                )}
              </Flex>
              <Text as="label" size="2">
                <Flex as="span" align="center" gap="2">
                  <Checkbox size="2" checked={autoFeed} onCheckedChange={value => setAutoFeed(value === true)} />
                  按总预算持续强化到目标等级
                </Flex>
              </Text>
              {autoFeed && (
                <Flex gap="3" wrap="wrap">
                  <Flex asChild direction="column" gap="1" className="quest-dialog-field">
                    <label>
                      <Text size="1" color="gray">累计种火上限</Text>
                      <TextField.Root
                        size="2"
                        type="number"
                        aria-label="强化种火预算"
                        min="1"
                        value={cardsBudget}
                        onChange={e => setCardsBudget(e.target.value)}
                      />
                    </label>
                  </Flex>
                  <Flex asChild direction="column" gap="1" className="quest-dialog-field">
                    <label>
                      <Text size="1" color="gray">累计 QP 上限</Text>
                      <TextField.Root
                        size="2"
                        type="number"
                        aria-label="强化QP预算"
                        min="1"
                        value={qpBudget}
                        onChange={e => setQpBudget(e.target.value)}
                      />
                    </label>
                  </Flex>
                </Flex>
              )}
              <Text size="1" color="gray">
                {autoFeed
                  ? "预算为全流程累计上限，每批最多 20 张；种火不足按原场数补刷，达到目标即停止。"
                  : "每批选好种火后等待确认；库存不足会按所填场数补刷，再继续原从者。"}
              </Text>
            </Flex>
          )}
          <Flex asChild direction="column" gap="1" className="quest-dialog-field">
            <label>
              <Text size="2">{farm.continuation ? "每轮补刷场数" : "补刷场数"}</Text>
              <TextField.Root
                size="2"
                type="number"
                aria-label="补刷场数"
                min="1"
                step="1"
                max="4294967295"
                value={runs}
                onChange={e => setRuns(e.target.value)}
              />
            </label>
          </Flex>
          <Text size="1" color="gray">仅用自然 AP，关闭茶壶和风暴罐。</Text>
          <InlineError message={farmError} />
          <Flex justify="end" gap="2" mt="1">
            <Dialog.Close>
              <Button variant="soft" color="gray" disabled={starting}>关闭</Button>
            </Dialog.Close>
            <Button
              size="2"
              disabled={starting || invalidRuns || invalidBudget}
              onClick={async () => {
                setStarting(true);
                setFarmError("");
                try {
                  if (farm.continuation) {
                    await farm.start(
                      quest.id,
                      ap,
                      Number(runs),
                      autoFeed ? { maxCards: Number(cardsBudget), maxQp: Number(qpBudget) } : undefined,
                    );
                  } else {
                    await farm.start(quest.id, ap, Number(runs));
                  }
                  onOpenChange(false);
                } catch (error) {
                  setFarmError(formatInvokeError(error));
                } finally {
                  setStarting(false);
                }
              }}
            >
              {farm.continuation
                ? `用「${farm.team}」补刷后${autoFeed ? "自动强化" : "准备强化"}`
                : `用「${farm.team}」开始补刷`}
            </Button>
          </Flex>
        </Flex>
      </Dialog.Content>
    </Dialog.Root>
  );
}

function QuestResult({ quest, item, expanded, onToggle, onPick, farm, onEditTeam }: {
  farm?: EmberFarm;
  quest: QuestRow;
  item: string;
  expanded: boolean;
  onToggle: () => void;
  onPick: (id: number) => void;
  onEditTeam?: () => void;
}) {
  const rate = quest.rates[Number(item)];
  const [locating, setLocating] = useState(false);
  const [location, setLocation] = useState("");
  const [locateError, setLocateError] = useState("");
  const [chapterAp, setChapterAp] = useState<number | null>(null);
  const [emberAp, setEmberAp] = useState<number | null>(null);
  const [starting, setStarting] = useState(false);
  const [farmDialogOpen, setFarmDialogOpen] = useState(false);
  const [liveIntel, setLiveIntel] = useState<QuestBattleIntel | null>(quest.battleIntel ?? null);
  const [intelLoading, setIntelLoading] = useState(false);
  const [intelEmpty, setIntelEmpty] = useState(false);
  const [intelError, setIntelError] = useState("");
  const emberQuoteAp = quest.war === "每日任务" ? emberAp : null;
  const [now, setNow] = useState(0);

  useEffect(() => {
    setLiveIntel(quest.battleIntel ?? null);
    setIntelEmpty(false);
    setIntelError("");
  }, [quest.id, quest.battleIntel]);

  return (
    <Box py="2" className="quest-list-row">
      <button type="button" className="quest-result-name" aria-expanded={expanded}
        aria-label={quest.name || quest.spot} onClick={() => { setNow(Date.now() / 1000); onToggle(); }}>
        <span className="quest-result-description">
          <Flex as="span" align="center" gap="2" wrap="wrap">
            <span>{quest.name || quest.spot}</span>
            {liveIntel && liveIntel.specialReasons.length > 0 && (
              <Badge size="1" color="amber" variant="soft">
                {liveIntel.maxBreakBars >= 2
                  ? `特殊 · Break ${liveIntel.maxBreakBars}管`
                  : liveIntel.specialReasons[0]}
              </Badge>
            )}
          </Flex>
          <Text as="span" size="1" color="gray" weight="regular">
            {quest.war} · {quest.spot} · {quest.ap == null ? "特殊消耗" : `基础 ${quest.ap} AP`}
            {rate > 0 && ` · 平均每场 ${(rate / 100).toFixed(2)} 份`}
          </Text>
        </span>
        {rate > 0 && quest.ap != null && (
          <Text size="2" weight="medium" className="quest-efficiency">{(quest.ap * 100 / rate).toFixed(1)} AP/份</Text>
        )}
        <ChevronDownIcon aria-hidden="true" />
      </button>
      {expanded && (
        <Flex direction="column" gap="2" mt="1">
          <Text as="div" size="1" color="gray">
            {kinds[quest.kind] ?? quest.kind} · ID {quest.id}
            {quest.closedAt <= now && " · 已过开放期"}
            {quest.openedAt > now && " · 尚未开放"}
            {quest.runs > 0 && ` · 掉落样本 ${quest.runs.toLocaleString()} 场`}
          </Text>
          <Flex gap="3" align="center" wrap="wrap">
            {quest.estimate && <Text size="2">预计 {quest.estimate.runs} 场{quest.estimate.ap != null && ` · 基础 ${quest.estimate.ap} AP`}</Text>}
            {(quest.kind === "main" || quest.kind === "free") && <>
              <QuestMapDialog id={quest.id} onPick={onPick} />
              <Button size="1" variant="soft" disabled={locating || starting} onClick={async () => {
                setLocating(true); setLocation(""); setLocateError(""); setChapterAp(null);
                try {
                  const result = await invoke<QuestLocationResult>("locate_cn_chapter_quest", { questId: quest.id });
                  setLocation(result.message);
                  setChapterAp(result.displayedAp);
                }
                catch (error) { setLocateError(formatInvokeError(error)); }
                finally { setLocating(false); }
              }}>{locating ? "定位中…" : "在蓝叠定位关卡"}</Button>
              {chapterAp !== null && <Button size="1" disabled={locating || starting} onClick={async () => {
                setStarting(true); setLocateError("");
                try {
                  setLocation(await invoke<string>("enter_cn_chapter_quest", { questId: quest.id, expectedAp: chapterAp }));
                }
                catch (error) { setLocateError(formatInvokeError(error)); }
                finally { setStarting(false); setChapterAp(null); }
              }}>{starting ? "正在进入助战…" : "进入该关卡助战"}</Button>}
            </>}
            {quest.war === "每日任务" && quest.name.includes("搜集种火") && (
              <Button size="1" variant="soft" disabled={locating} onClick={async () => {
                setLocating(true); setLocation(""); setLocateError(""); setEmberAp(null);
                try {
                  const result = await invoke<QuestLocationResult>("locate_cn_ember_quest", { questId: quest.id });
                  setLocation(result.message);
                  setEmberAp(result.displayedAp);
                }
                catch (error) { setLocateError(formatInvokeError(error)); }
                finally { setLocating(false); }
              }}>{locating ? "定位中…" : "在蓝叠定位种火本"}</Button>
            )}
            {farm && emberQuoteAp !== null && (
              <Button size="1" onClick={() => setFarmDialogOpen(true)}>
                {farm.continuation ? `安排补刷并强化（${farm.continuation.target.servant}）` : `安排补刷（${farm.team}）`}
              </Button>
            )}
            <SourceButton url={`https://cn.chaldea.center/quest/${quest.id}`} label="Chaldea 关卡" />
            {!liveIntel && (
              <Button
                size="1"
                variant="soft"
                color="gray"
                disabled={intelLoading}
                onClick={async () => {
                  setIntelLoading(true);
                  setIntelError("");
                  setIntelEmpty(false);
                  try {
                    const result = await invoke<QuestBattleIntel | null>("get_cn_quest_battle_intel", { questId: quest.id });
                    if (result) {
                      setLiveIntel(result);
                    } else {
                      setIntelEmpty(true);
                    }
                  } catch (err) {
                    setIntelError(formatInvokeError(err));
                  } finally {
                    setIntelLoading(false);
                  }
                }}
              >
                {intelLoading ? "正在读取敌方情报…" : "查看敌方/机制情报"}
              </Button>
            )}
            {(quest.kind === "grand" || quest.kind === "raid") && <ActivityQuestEntry questId={quest.id} />}
          </Flex>
          {liveIntel && <QuestBattleIntelSummary intel={liveIntel} />}
          {intelEmpty && <Text size="1" color="gray">暂无敌方配置数据（可能为纯剧情或早期未收录关卡）。</Text>}
          <InlineError message={intelError} />
          {!farm && emberQuoteAp !== null && (
            <Flex align="center" gap="2" wrap="wrap">
              <Text size="1" color="gray">选择普通队伍后可补刷这个种火本。</Text>
              {onEditTeam && (
                <Button type="button" size="1" variant="ghost" onClick={onEditTeam}>
                  <Pencil1Icon />前往编队
                </Button>
              )}
            </Flex>
          )}
          {farm && emberQuoteAp !== null && (
            <EmberFarmDialog
              open={farmDialogOpen}
              onOpenChange={setFarmDialogOpen}
              quest={quest}
              ap={emberQuoteAp}
              farm={farm}
              onEditTeam={onEditTeam}
            />
          )}
          {location && <Text role="status" size="1">{location}</Text>}
          <InlineError message={locateError} />
        </Flex>
      )}
    </Box>
  );
}

export type QuestGuideProjectBarProps = Omit<ComponentProps<typeof ProjectBar>, "headerStyle" | "disabled">;

export function QuestGuide({
  onBack,
  emberQuery,
  chapterClearRequest = 0,
  farm,
  chapterClear,
  storyPushDraft,
  onStoryPushDraftChange,
  accountSnapshot = null,
  onOpenChaldea,
  onEditTeam,
  projectBar,
}: StoryPushDraftProps & {
  onBack: () => void;
  emberQuery?: string;
  chapterClearRequest?: number;
  farm?: EmberFarm;
  chapterClear?: ChapterClearStart;
  accountSnapshot?: ChaldeaAccountSnapshot | null;
  onOpenChaldea?: () => void;
  onEditTeam?: () => void;
  projectBar?: QuestGuideProjectBarProps;
}) {
  const [activeTab, setActiveTab] = useState<"search" | "chapterClear">(
    chapterClearRequest > 0 ? "chapterClear" : "search",
  );
  const [chapterClearOpened, setChapterClearOpened] = useState(chapterClearRequest > 0);

  function selectTab(tab: string) {
    if (tab === "chapterClear") {
      setChapterClearOpened(true);
      setActiveTab("chapterClear");
    } else {
      setActiveTab("search");
    }
  }

  useEffect(() => {
    if (chapterClearRequest > 0) selectTab("chapterClear");
  }, [chapterClearRequest]);

  const [chapterClearLocked, setChapterClearLocked] = useState(false);
  const [query, setQuery] = useState(emberQuery ?? "");
  const [kind, setKind] = useState(emberQuery === undefined ? "all" : "ember");
  const [needed, setNeeded] = useState("");
  const [targetTotal, setTargetTotal] = useState("");
  const [item, setItem] = useState("all");
  const [page, setPage] = useState<QuestGuidePage>();
  const [offset, setOffset] = useState(0);
  const [selected, setSelected] = useState<number>();
  const [reload, setReload] = useState(0);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState("");
  const lastRefresh = useRef(0);
  const catalogSummary = useMemo(() => ownedCatalogSummary(accountSnapshot), [accountSnapshot]);
  const selectedItemId = item === "all" ? null : Number(item);
  const ownedItemQuantity = selectedItemId != null
    ? (catalogSummary?.itemQuantities.get(selectedItemId) ?? null)
    : null;

  useEffect(() => {
    let live = true;
    setBusy(true);
    setError("");
    setSelected(undefined);
    const timer = window.setTimeout(async () => {
      const refresh = reload > lastRefresh.current;
      lastRefresh.current = reload;
      try {
        const data = await invoke<QuestGuidePage>("search_cn_quests", {
          query, kind: kind === "all" ? "" : kind,
          item: item === "all" ? null : Number(item), offset, refresh,
          needed: item !== "all" && /^\d+$/.test(needed) && Number(needed) <= 4294967295 ? Number(needed) : null,
        });
        if (live) {
          setPage(data);
          if (data.quests.length === 1 && query.trim() === String(data.quests[0].id)) setSelected(data.quests[0].id);
        }
      } catch {
        if (live) setError("读取关卡资料失败，请点击「更新资料」重试");
      } finally {
        if (live) setBusy(false);
      }
    }, 160);
    return () => { live = false; clearTimeout(timer); };
  }, [query, kind, item, offset, reload, needed]);

  return (
    <main className="main-content-inner workspace-page quest-guide">
      <PageHeader title="国服关卡资料" english="QUEST GUIDE" onBack={onBack}>
        {projectBar && <ProjectBar {...projectBar} headerStyle disabled={activeTab === "chapterClear" && chapterClearLocked} />}
      </PageHeader>
      <section className="quest-guide-body">
        <Tabs.Root
          value={activeTab}
          onValueChange={selectTab}
          className="quest-guide-tabs"
        >
          <Tabs.List aria-label="国服关卡模式">
            <Tabs.Trigger value="search" aria-label="关卡查询">关卡查询</Tabs.Trigger>
            <Tabs.Trigger value="chapterClear" aria-label="推图">推图</Tabs.Trigger>
          </Tabs.List>
          <Tabs.Content value="search" className="quest-guide-tab-panel">
            <Flex gap="2" align="center" wrap="wrap">
              <TextField.Root
                aria-label="搜索关卡" placeholder="搜索章节、地点、关卡或 ID" value={query}
                className="quest-search-field"
                onChange={e => { setQuery(e.target.value); setOffset(0); }}
              >
                <TextField.Slot><MagnifyingGlassIcon /></TextField.Slot>
              </TextField.Root>
              <Select.Root value={kind} onValueChange={v => { setKind(v); setOffset(0); }}>
                <Select.Trigger aria-label="关卡类型" />
                <Select.Content>
                  {Object.entries(kinds).map(([key, name]) => <Select.Item key={key} value={key}>{name}</Select.Item>)}
                </Select.Content>
              </Select.Root>
              <Select.Root value={item} onValueChange={v => { setItem(v); setOffset(0); setTargetTotal(""); }}>
                <Select.Trigger aria-label="目标素材" />
                <Select.Content>
                  <Select.Item value="all">全部素材</Select.Item>
                  {Object.entries(page?.items ?? {}).map(([key, name]) => <Select.Item key={key} value={key}>{name}</Select.Item>)}
                </Select.Content>
              </Select.Root>
              <Button variant="ghost" color="gray" disabled={busy} onClick={() => setReload(n => n + 1)}>
                <ReloadIcon /> 更新资料
              </Button>
            </Flex>
            {selectedItemId != null && page?.items[selectedItemId] && (
              <Flex gap="3" align="center" wrap="wrap" className="quest-material-bar">
                {catalogSummary && (
                  <Badge variant="soft" color="gray">
                    当前持有：{ownedItemQuantity == null ? "未知" : `${ownedItemQuantity.toLocaleString("zh-CN")} 份`}
                  </Badge>
                )}
                {ownedItemQuantity != null && (
                  <Flex asChild align="center" gap="2">
                    <label>
                      <Text size="2">目标总量</Text>
                      <TextField.Root
                        size="1"
                        type="number"
                        aria-label="目标素材总量"
                        min="0"
                        step="1"
                        className="quest-quantity-field"
                        value={targetTotal}
                        onChange={e => {
                          const next = e.target.value;
                          setTargetTotal(next);
                          if (next === "") {
                            setNeeded("");
                          } else if (/^\d+$/.test(next)) {
                            setNeeded(String(Math.max(0, Number(next) - ownedItemQuantity)));
                          }
                        }}
                      />
                      <Text size="2">份</Text>
                    </label>
                  </Flex>
                )}
                <Flex asChild align="center" gap="2">
                  <label>
                    <Text size="2">还缺</Text>
                    <TextField.Root
                      size="1"
                      type="number"
                      aria-label="还缺素材数量"
                      min="0"
                      step="1"
                      className="quest-quantity-field"
                      value={needed}
                      onChange={e => { setTargetTotal(""); setNeeded(e.target.value); }}
                    />
                    <Text size="2">份</Text>
                  </label>
                </Flex>
                <SnapshotFreshnessBadge capturedAt={catalogSummary?.capturedAt ?? null} onOpenChaldea={onOpenChaldea} />
                <SourceButton url={`https://fgo.wiki/w/${encodeURIComponent(page.items[selectedItemId])}`} label="Mooncell 掉落表" />
              </Flex>
            )}
            {error ? (
              <InlineError message={error} onRetry={() => setReload(n => n + 1)} retryLabel="更新资料" />
            ) : (
              <Text size="1" color="gray" role="status">
                {busy ? "正在读取国服关卡资料…" : `共 ${page?.total ?? 0} 个关卡`}
                {!busy && item !== "all" && " · 按每份素材的基础 AP 排序，场数按样本均值估算"}
              </Text>
            )}
            <Box className="quest-scroll-list">
              {!busy && !error && page?.quests.map(quest => (
                <QuestResult key={quest.id} farm={farm} quest={quest} item={item} expanded={selected === quest.id}
                  onEditTeam={onEditTeam}
                  onPick={id => { setQuery(String(id)); setKind("all"); setItem("all"); setOffset(0); setSelected(id); }}
                  onToggle={() => setSelected(selected === quest.id ? undefined : quest.id)} />
              ))}
            </Box>
          </Tabs.Content>
          <Tabs.Content
            value="chapterClear"
            forceMount={chapterClearOpened || undefined}
            hidden={activeTab !== "chapterClear"}
            className="quest-guide-tab-panel quest-guide-tab-panel--chapter-clear"
          >
            <ChapterClearPanel
              start={chapterClear}
              storyPushDraft={storyPushDraft}
              onStoryPushDraftChange={onStoryPushDraftChange}
              onEditTeam={onEditTeam}
              onLockedChange={setChapterClearLocked}
            />
          </Tabs.Content>
        </Tabs.Root>
      </section>
      <footer className="page-footer">
        <FooterNote>
          Atlas Academy 国服目录 · Chaldea 掉落统计
          {page && " · " + new Date(page.updated * 1000).toLocaleDateString("zh-CN")}
        </FooterNote>
        {activeTab === "search" && <Flex gap="2">
          <Button size="1" variant="soft" disabled={busy || offset === 0} onClick={() => setOffset(n => n - pageSize)}>上一页</Button>
          <Button size="1" variant="soft" disabled={busy || !!error || !page || offset + pageSize >= page.total} onClick={() => setOffset(n => n + pageSize)}>下一页</Button>
        </Flex>}
      </footer>
    </main>
  );
}
