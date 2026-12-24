import { useCallback, useEffect, useRef, useState } from "react";
import { Badge, Box, Button, Flex, Text } from "@radix-ui/themes";
import { InlineError } from "../../components/common/InlineError";
import { invoke, listen } from "../../tauri";
import { dismissibleItems, schedulerToken, type CnActiveWorkflows as ActiveWorkflows } from "../../types/activeWorkflows";
import type { DreamfireReceipt } from "../../types/battleMaintenance";
import { chapterCanDiscard, chapterCanResume, chapterPauseActions, type ChapterClearStage } from "../../types/chapterClear";
import { StoryPushSafety, StoryPushStatus } from "../quests/StoryPushStatus";
import { formatInvokeError } from "../../utils/formatInvokeError";

type CnActiveWorkflows = ActiveWorkflows & {
  bond: (NonNullable<ActiveWorkflows["bond"]> & DreamfireReceipt & { config?: { chapterClear?: boolean } }) | null;
};

const EMPTY: CnActiveWorkflows = {
  ember: null,
  bond: null,
  maintenance: null,
  chapterClear: null,
  scheduler: null,
};

const CHAPTER_STAGE_LABELS: Record<ChapterClearStage, string> = {
  waitingAp: "等待自然回体",
  scanning: "核对首通状态",
  entering: "进入关卡",
  battling: "战斗中",
  verifying: "核对首通奖励",
  completed: "清理完成",
  paused: "已暂停",
  stopped: "已停止",
  interrupted: "等待恢复",
};
const STORY_CHAPTER_STAGE_LABELS: Record<ChapterClearStage, string> = {
  waitingAp: "等待自然回体",
  scanning: "自动寻路核对",
  entering: "推进剧情",
  battling: "战斗中",
  verifying: "核对阶段进度",
  completed: "章节推进完成",
  paused: "已暂停",
  stopped: "已停止",
  interrupted: "等待恢复",
};

interface WorkflowDockProps {
  onOpenChapterClear?: () => void;
  onOpenScheduler?: () => void;
  hideSchedulerCard?: boolean;
}

export function WorkflowDock({ onOpenChapterClear, onOpenScheduler, hideSchedulerCard = false }: WorkflowDockProps) {
  const [workflows, setWorkflows] = useState<CnActiveWorkflows>(EMPTY);
  const [dismissed, setDismissed] = useState<Partial<Record<keyof CnActiveWorkflows, string>>>({});
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [exportingKeys, setExportingKeys] = useState<Partial<Record<keyof CnActiveWorkflows, string>>>({});
  const [errors, setErrors] = useState<Partial<Record<keyof CnActiveWorkflows, string>>>({});
  const [exportErrors, setExportErrors] = useState<Partial<Record<keyof CnActiveWorkflows, { id: string; text: string }>>>({});
  const [notices, setNotices] = useState<Partial<Record<keyof CnActiveWorkflows, { id: string; text: string }>>>({});
  const exportRequestSeq = useRef<Partial<Record<keyof CnActiveWorkflows, number>>>({});
  const preparedBondIds = useRef(new Set<string>());
  const suspectBondIds = useRef(new Set<string>());
  const alive = useRef(true);
  const snapshotRequest = useRef(0);
  const appliedRequest = useRef(0);

  const refresh = useCallback(async () => {
    const request = ++snapshotRequest.current;
    try {
      const value = (await invoke<CnActiveWorkflows | null>("get_cn_active_workflows")) ?? EMPTY;
      if (!alive.current || request < appliedRequest.current) return;
      appliedRequest.current = request;
      if (value.bond?.legacyChapterSuspect) {
        suspectBondIds.current.add(value.bond.id);
      }
      const bondIsLegacySuspect = Boolean(
        value.bond && (value.bond.legacyChapterSuspect || suspectBondIds.current.has(value.bond.id)),
      );
      if (
        value.bond?.phase === "awaitingPreview"
        && !value.bond.config?.chapterClear
        && value.bond.origin !== "chapterClear"
        && !bondIsLegacySuspect
        && !value.bond.autoPolicy
        && !preparedBondIds.current.has(value.bond.id)
      ) {
        const bondId = value.bond.id;
        preparedBondIds.current.add(bondId);
        setWorkflows(value);
        setBusyKey("bond");
        try {
          const prepared = await invoke<CnActiveWorkflows["bond"]>("prepare_cn_bond_workflow", { id: bondId });
          if (alive.current) {
            setWorkflows((current) => ({ ...current, bond: prepared }));
          }
        } catch (error) {
          if (alive.current) {
            setErrors((current) => ({ ...current, bond: formatInvokeError(error) }));
          }
        } finally {
          if (alive.current) setBusyKey((current) => (current === "bond" ? null : current));
        }
        return;
      }
      setWorkflows(value);
    } catch {
      /* Individual actions report actionable errors in their own card. */
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    void refresh();
    const timer = window.setInterval(() => { void refresh(); }, 1500);
    const unlistenChapter = listen("cn-chapter-clear-workflow", () => { void refresh(); });
    const unlistenScheduler = listen("cn-scheduler-updated", () => { void refresh(); });
    const unlistenDock = listen("cn-workflow-dock-updated", () => { void refresh(); });
    const unlistenProfile = listen("profile-changed", () => {
      appliedRequest.current = ++snapshotRequest.current;
      setWorkflows(EMPTY);
      preparedBondIds.current.clear();
      suspectBondIds.current.clear();
      setDismissed({});
      setExportingKeys({});
      setErrors({});
      setExportErrors({});
      setNotices({});
      void refresh();
    });
    return () => {
      alive.current = false;
      window.clearInterval(timer);
      void unlistenChapter.then((stop) => stop()).catch(() => {});
      void unlistenScheduler.then((stop) => stop()).catch(() => {});
      void unlistenDock.then((stop) => stop()).catch(() => {});
      void unlistenProfile.then((stop) => stop()).catch(() => {});
    };
  }, [refresh]);

  const visible = { ...workflows };
  if (hideSchedulerCard) visible.scheduler = null;
  if (visible.bond?.phase === "cancelled" && (visible.bond.config?.chapterClear || visible.bond.origin === "chapterClear")) {
    visible.bond = null;
  }
  // A legacy bridge can return no snapshot. Never apply its local fallback to
  // a card that has since moved to a protected stage, even with the same ID.
  const dismissible = dismissibleItems(visible).filter(({ kind, token }) => {
    if (dismissed[kind] !== token) return true;
    visible[kind] = null;
    return false;
  });
  const { ember, bond, maintenance, chapterClear, scheduler } = visible;
  if (!ember && !bond && !maintenance && !chapterClear && !scheduler) return null;

  const canDismiss = (kind: keyof CnActiveWorkflows) => dismissible.some(item => item.kind === kind);
  const dismiss = async (kind?: keyof CnActiveWorkflows) => {
    const items = kind ? dismissible.filter(item => item.kind === kind) : dismissible;
    if (!items.length) return;
    const request = ++snapshotRequest.current;
    const errorKey = items[0].kind;
    setErrors(current => ({ ...current, [errorKey]: "" }));
    try {
      const next = await invoke<CnActiveWorkflows | null>("dismiss_cn_workflow_dock_items", { items });
      if (!alive.current || request < appliedRequest.current) return;
      appliedRequest.current = request;
      if (next) {
        setWorkflows(next);
      } else {
        setDismissed(current => ({ ...current, ...Object.fromEntries(items.map(item => [item.kind, item.token])) }));
      }
    } catch (error) {
      if (alive.current) setErrors(current => ({ ...current, [errorKey]: formatInvokeError(error) }));
    }
  };

  async function runAction(
    key: keyof CnActiveWorkflows,
    action: () => Promise<void>,
  ) {
    setBusyKey(key);
    setErrors((current) => ({ ...current, [key]: "" }));
    try {
      await action();
    } catch (error) {
      if (alive.current) setErrors((current) => ({ ...current, [key]: formatInvokeError(error) }));
    } finally {
      if (alive.current) setBusyKey((current) => (current === key ? null : current));
    }
  }

  async function exportDiagnostic(
    key: keyof CnActiveWorkflows,
    workflowId: string,
    workflowKind: string,
    reason: string,
  ) {
    const seq = (exportRequestSeq.current[key] ?? 0) + 1;
    exportRequestSeq.current[key] = seq;
    setExportingKeys((current) => ({ ...current, [key]: workflowId }));
    setNotices((current) => ({ ...current, [key]: undefined }));
    setExportErrors((current) => ({ ...current, [key]: undefined }));
    try {
      const savedPath = await invoke<string | null>("export_workflow_diagnostic_bundle", {
        workflowKind,
        reason,
      });
      if (alive.current && exportRequestSeq.current[key] === seq) {
        setNotices((current) => ({
          ...current,
          [key]: {
            id: workflowId,
            text: savedPath ? `已保存脱敏诊断包：${savedPath}` : "已取消导出",
          },
        }));
      }
    } catch (error) {
      if (alive.current && exportRequestSeq.current[key] === seq) {
        setExportErrors((current) => ({
          ...current,
          [key]: { id: workflowId, text: formatInvokeError(error) },
        }));
      }
    } finally {
      if (alive.current && exportRequestSeq.current[key] === seq) {
        setExportingKeys((current) =>
          current[key] === workflowId ? { ...current, [key]: undefined } : current,
        );
      }
    }
  }

  const emberAttention = ember?.stage === "awaitingApproval";

  const bondTerminal = canDismiss("bond");
  const bondLegacySuspect = Boolean(bond && (bond.legacyChapterSuspect || suspectBondIds.current.has(bond.id)));
  const interruptedReturn = bond?.phase === "resuming" && !bond.executing && busyKey !== "bond";
  const bondAttention = bond != null && (
    (bond.autoPolicy && bond.phase === "awaitingPreview")
    || (bondLegacySuspect && bond.phase === "awaitingPreview")
    || bond.phase === "awaitingApproval"
    || bond.phase === "submitted"
    || bond.phase === "opened"
    || interruptedReturn
  );

  const maintenanceAttention = maintenance?.canRetry === true || maintenance?.needsVerification === true;

  const storyPush = chapterClear?.mode === "storyPush";
  const chapterTerminal = chapterClear != null && (chapterClear.stage === "completed" || chapterClear.stage === "stopped");
  const chapterResumable = chapterClear != null && chapterCanResume(chapterClear);
  const schedulerId = scheduler ? schedulerToken(scheduler) : "";
  const schedulerAttention = canDismiss("scheduler");
  const schedulerActive = scheduler?.phase === "running" || scheduler?.phase === "sleeping";

  return (
    <Box className="workflow-dock" role="region" aria-label="后台任务进度">
      {dismissible.length >= 2 && (
        <Flex className="workflow-dock-toolbar" justify="end">
          <Button size="1" variant="soft" color="gray" onClick={() => void dismiss()}>全部收起</Button>
        </Flex>
      )}
      {ember && (
        <Box
          className={`workflow-dock-card${emberAttention ? " workflow-dock-card--attention" : ""}`}
          role="region"
          aria-label="种火补刷与强化进度"
        >
          <Flex align="center" justify="between" gap="3" wrap="wrap">
            <Box className="workflow-dock-main">
              <Flex align="center" gap="2" wrap="wrap">
                {emberAttention && <Badge color="amber" variant="soft">待你确认</Badge>}
                <Text size="2" weight="bold">{ember.target.servant} · Lv. {ember.target.current} → {ember.goal}</Text>
                <Text size="2" role="status">{ember.message}</Text>
              </Flex>
              <Text as="p" size="1" color="gray" mt="1" mb="0">
                已完成 {ember.batches ?? 0} 批 · 累计 {ember.spentCards ?? 0} 张 / {(ember.spentQp ?? 0).toLocaleString()} QP
                {ember.budget && ` · 总预算 ${ember.budget.maxCards} 张 / ${ember.budget.maxQp.toLocaleString()} QP`}
              </Text>
              {emberAttention && ember.batch && (
                <Text as="p" size="2" weight="medium" color="amber" mt="1" mb="0">
                  本批 {ember.batch.stars.length} 张 · +{ember.batch.experience.toLocaleString()} EXP · {ember.batch.qp.toLocaleString()} QP
                </Text>
              )}
            </Box>
            <Flex align="center" gap="2" wrap="wrap" className="workflow-dock-actions">
              {emberAttention && ember.batch && (
                <Button
                  size="2"
                  disabled={busyKey === "ember"}
                  onClick={() => void runAction("ember", async () => {
                    const updated = await invoke<CnActiveWorkflows["ember"]>("approve_cn_ember_workflow", { id: ember.id });
                    if (alive.current) setWorkflows((current) => ({ ...current, ember: updated }));
                  })}
                >
                  确认本批强化
                </Button>
              )}
              {canDismiss("ember") ? (
                <Button size="1" variant="ghost" color="gray" onClick={() => void dismiss("ember")}>收起</Button>
              ) : (
                <Button
                  size="1"
                  variant="soft"
                  color="gray"
                  disabled={busyKey === "ember"}
                  onClick={() => void runAction("ember", async () => {
                    const updated = await invoke<CnActiveWorkflows["ember"]>("stop_cn_ember_workflow", { id: ember.id });
                    if (alive.current) setWorkflows((current) => ({ ...current, ember: updated }));
                  })}
                >
                  停止补刷与强化
                </Button>
              )}
            </Flex>
          </Flex>
          <InlineError message={errors.ember} />
        </Box>
      )}

      {bond && (
        <Box
          className={`workflow-dock-card${bondAttention ? " workflow-dock-card--attention" : ""}`}
          role="region"
          aria-label="梦火与续刷进度"
        >
          <Flex align="center" justify="between" gap="4" wrap="wrap">
            <Box className="workflow-dock-main">
              <Flex align="center" gap="2" wrap="wrap">
                {bondAttention && <Badge color="amber" variant="soft">待你确认</Badge>}
                <Text size="2" weight="bold">{bond.servant} · 牵绊 Lv. {bond.level}</Text>
                {bond.route && !bondTerminal && (
                  <Text size="1" color="gray">
                    {bond.route.title} · {bond.remainingRuns == null ? "继续原任务" : `剩余 ${bond.remainingRuns} 场`}
                  </Text>
                )}
              </Flex>
              {bond.autoPolicy && (
                <Text as="p" size="1" color="gray" mt="1" mb="0">
                  自动梦火 · 从者 #{bond.servantId}
                  {bond.autoSubmitted && bond.quote && ["opened", "resuming", "finished", "cancelled"].includes(bond.phase)
                    ? ` · 已开放 ${bond.quote.previousCap} → ${bond.quote.nextCap} 绊 · 消耗 ${bond.quote.lanterns} 个梦火、${bond.quote.qp.toLocaleString()} QP · 任务累计 ${(bond.priorUsedInTask ?? 0) + 1}/${bond.autoPolicy.maxPerTask} 次`
                    : ` · 本次前已用 ${bond.priorUsedForServant ?? 0}/${bond.autoPolicy.maxPerServant} 次 · 任务 ${bond.priorUsedInTask ?? 0}/${bond.autoPolicy.maxPerTask} 次`}
                </Text>
              )}
              {bond.phase === "awaitingApproval" && bond.quote && (
                <Text as="p" size="2" weight="medium" color="purple" mt="1" mb="0">
                  牵绊上限 {bond.quote.previousCap} → {bond.quote.nextCap} · 梦火 {bond.quote.lanterns} 个 · {bond.quote.qp.toLocaleString()} QP
                </Text>
              )}
              {(bond.autoPolicy || bond.phase !== "awaitingApproval" || !bond.quote) && (
                <Text as="p" size="2" color="gray" role="status" mt="1" mb="0">{bond.message}</Text>
              )}
              {bondLegacySuspect && !bondTerminal && (
                <Text as="p" size="1" color="amber" mt="1" mb="0">
                  检测到旧版 0 AP 首通留下的疑似满绊提示，已暂停自动预览；若正在清理 0 AP 首通请点「取消梦火续刷」，如确为普通刷本再点「重新读取梦火预览」。
                </Text>
              )}
              {!bond.route && !bondTerminal && (
                <Text as="p" size="1" color="gray" mt="1" mb="0">
                  原任务没有关卡目录记录。开放后请手动返回原关卡的助战页，{bond.remainingRuns == null ? "再继续原任务" : `继续剩余 ${bond.remainingRuns} 场`}。
                </Text>
              )}
            </Box>
            <Flex align="center" gap="2" wrap="wrap" className="workflow-dock-actions">
              {(bond.phase === "awaitingPreview" || (bond.autoPolicy && bond.phase === "awaitingApproval")) && (
                <Button
                  size="2"
                  variant="soft"
                  disabled={busyKey === "bond"}
                  onClick={() => void runAction("bond", async () => {
                    await invoke("prepare_cn_bond_workflow", { id: bond.id });
                    await refresh();
                  })}
                >
                  {busyKey === "bond" ? "正在核对梦火对象…" : "重新读取梦火预览"}
                </Button>
              )}
              {bond.phase === "awaitingApproval" && bond.quote && (
                <Button
                  size="2"
                  disabled={busyKey === "bond"}
                  onClick={() => void runAction("bond", async () => {
                    await invoke("apply_cn_bond_workflow", { id: bond.id, verify: false });
                    await refresh();
                  })}
                >
                  {bond.route ? "确认使用梦火并续刷" : "确认使用梦火"}
                </Button>
              )}
              {bond.phase === "submitted" && (
                <Button
                  size="2"
                  disabled={busyKey === "bond"}
                  onClick={() => void runAction("bond", async () => {
                    await invoke("apply_cn_bond_workflow", { id: bond.id, verify: true });
                    await refresh();
                  })}
                >
                  {bond.route && !bond.autoSubmitted ? "核对开放结果并续刷" : "核对开放结果"}
                </Button>
              )}
              {bond.phase === "opened" && (
                <Button
                  size="2"
                  disabled={busyKey === "bond"}
                  onClick={() => void runAction("bond", async () => {
                    await invoke("resume_cn_bond_workflow", {
                      id: bond.id,
                      ...(!bond.route ? { manualReturned: true } : {}),
                    });
                    await refresh();
                  })}
                >
                  {bond.route ? "返回原关卡续刷" : "已返回原关助战，继续"}
                </Button>
              )}
              {interruptedReturn && <>
                {bond.route && <Button size="2" onClick={() => void runAction("bond", async () => {
                  await invoke("resume_cn_bond_workflow", { id: bond.id });
                  await refresh();
                })}>重新返回原关卡续刷</Button>}
                <Button size="2" variant="soft" onClick={() => void runAction("bond", async () => {
                  await invoke("resume_cn_bond_workflow", { id: bond.id, manualReturned: true });
                  await refresh();
                })}>已手动返回，继续</Button>
              </>}
              {bondTerminal ? (
                <Button size="2" variant="ghost" color="gray" onClick={() => void dismiss("bond")}>收起</Button>
              ) : bond.phase !== "submitted" && (bond.phase !== "resuming" || interruptedReturn) && (
                <Button
                  size="2"
                  variant="soft"
                  color="gray"
                  disabled={busyKey === "bond"}
                  onClick={() => void runAction("bond", async () => {
                    await invoke("cancel_cn_bond_workflow", { id: bond.id });
                    await refresh();
                  })}
                >
                  {interruptedReturn ? "关闭续刷提示（保留已开放记录）" : "取消梦火续刷"}
                </Button>
              )}
            </Flex>
          </Flex>
          <InlineError message={errors.bond} />
        </Box>
      )}

      {maintenance && (
        <Box
          className={`workflow-dock-card${maintenanceAttention ? " workflow-dock-card--attention" : ""}`}
          role="region"
          aria-label="自动续刷进度"
        >
          <Flex align="center" justify="between" gap="3" wrap="wrap">
            <Box className="workflow-dock-main">
              <Flex align="center" gap="2" wrap="wrap">
                {maintenanceAttention && <Badge color="amber" variant="soft">待你确认</Badge>}
                <Text size="2" weight="medium">
                  自动续刷 · 已完成 {maintenance.completedRuns} 场{maintenance.remainingRuns != null ? ` · 剩余 ${maintenance.remainingRuns} 场` : ""}
                </Text>
                <Badge size="1" color="teal" variant="soft">
                  绿方块上限 {maintenance.manaPrismLimit}
                </Badge>
              </Flex>
              <Text as="p" size="2" role="status" mt="1" mb="0">{maintenance.message}</Text>
              {Object.entries(maintenance.rotationAdvice ?? {}).map(([slot, advice]) =>
                <Text key={slot} as="p" size="1" color="amber" mt="1" mb="0">{advice}</Text>)}
              <Text as="p" size="1" color="gray" mt="1" mb="0">
                已补购 {maintenance.purchased}/{maintenance.purchaseLimit} 罐 · 魔力棱镜 {maintenance.manaPrismsSpent}/{maintenance.manaPrismLimit} · 已换人 {maintenance.rotations} 次
                {(maintenance.dreamfireLimit > 0 || maintenance.dreamfiresUsed > 0) &&
                  ` · 已自动喂梦火 ${maintenance.dreamfiresUsed}/${maintenance.dreamfireLimit} 次`}
              </Text>
              {(maintenance.enhanceTriggers ?? 0) > 0 && <Text as="p" size="1" color="gray" mt="1" mb="0">
                满仓强化 {maintenance.enhanceTriggers} 次 · 已核对 {maintenance.enhancedBatches ?? 0} 批 · 种火 {maintenance.enhancedCards ?? 0} 张 · QP {(maintenance.enhancedQp ?? 0).toLocaleString("zh-CN")}
              </Text>}
              {maintenance.pendingEnhancement && <Text as="p" size="1" color="amber" mt="1" mb="0">
                本批结果未确认，请核对游戏中的从者等级和素材。结束任务不会再次投喂。
              </Text>}
            </Box>
            <Flex gap="2" wrap="wrap" className="workflow-dock-actions">
              {maintenance.pendingEnhancement && (
                <Button size="2" variant="soft" color="amber" disabled={busyKey === "maintenance"}
                  onClick={() => void runAction("maintenance", async () => {
                    await invoke("acknowledge_cn_inventory_batch", { id: maintenance.id });
                    await refresh();
                  })}>
                  我已核对强化结果，结束本次任务
                </Button>
              )}
              {maintenance.canRetry && !maintenance.pendingEnhancement && (
                <Button
                  size="2"
                  disabled={busyKey === "maintenance"}
                  onClick={() => void runAction("maintenance", async () => {
                    await invoke("retry_cn_battle_maintenance", { id: maintenance.id });
                    await refresh();
                  })}
                >
                  {maintenance.needsVerification ? "核对操作结果" : "重新核对并继续"}
                </Button>
              )}
              {maintenanceAttention && (
                <Button
                  size="2"
                  variant="soft"
                  color="gray"
                  disabled={exportingKeys.maintenance === maintenance.id}
                  onClick={() => void exportDiagnostic("maintenance", maintenance.id, "maintenance", maintenance.message)}
                >
                  {exportingKeys.maintenance === maintenance.id ? "导出中…" : "导出脱敏诊断包"}
                </Button>
              )}
              {maintenance.pendingEnhancement ? null : canDismiss("maintenance") ? (
                <Button size="2" variant="ghost" color="gray" onClick={() => void dismiss("maintenance")}>收起</Button>
              ) : (
                <Button
                  size="2"
                  variant="soft"
                  color="gray"
                  disabled={busyKey === "maintenance"}
                  onClick={() => void runAction("maintenance", async () => {
                    await invoke("cancel_cn_battle_maintenance", { id: maintenance.id });
                    await refresh();
                  })}
                >
                  停止任务
                </Button>
              )}
            </Flex>
          </Flex>
          {notices.maintenance?.id === maintenance.id && (
            <Text as="p" size="1" color="gray" role="status" mt="1" mb="0">{notices.maintenance.text}</Text>
          )}
          <InlineError message={errors.maintenance || (exportErrors.maintenance?.id === maintenance.id ? exportErrors.maintenance.text : "")} />
        </Box>
      )}

      {chapterClear && (
        <Box
          className={`workflow-dock-card${chapterResumable ? " workflow-dock-card--attention" : ""}`}
          role="region"
          aria-label="推图进度"
        >
          <Flex align="center" justify="between" gap="3" wrap="wrap">
            <Box className="workflow-dock-main">
              <Flex align="center" gap="2" wrap="wrap">
                {storyPush ? <StoryPushStatus workflow={chapterClear} /> : (
                  <Badge color={chapterResumable ? "amber" : "gray"} variant="soft">
                    {chapterResumable
                      ? "待你确认"
                      : chapterClear.mode === "storyChapter"
                        ? STORY_CHAPTER_STAGE_LABELS[chapterClear.stage]
                        : CHAPTER_STAGE_LABELS[chapterClear.stage]}
                  </Badge>
                )}
                <Text size="2" weight="bold">
                  {storyPush ? "主线推进"
                    : chapterClear.mode === "storyChapter" ? "主线物语自动推进"
                    : chapterClear.mode === "storyList" ? "主线物语 0 AP"
                    : chapterClear.mode === "freeQueue"
                      ? `多章 ${chapterClear.allowNaturalAp ? "自然体" : "0 AP"} 首通 · 第 ${(chapterClear.currentChapterIndex ?? 0) + 1}/${chapterClear.chapters?.length || chapterClear.queuedChapterIds?.length || 1} 章`
                      : "自由关首通"} · {chapterClear.chapterName}
                </Text>
                <Text size="1" color="gray">
                  {chapterClear.mode === "storyChapter" || (storyPush && chapterClear.chapterId > 0)
                    ? `已完成 ${chapterClear.completedQuests} 节 · 跳过 ${chapterClear.skippedQuests} 节 · 共 ${chapterClear.totalQuests} 节`
                    : chapterClear.mode === "storyList" || storyPush
                      ? `已完成 ${chapterClear.completedQuests} 节 · 累计 ${chapterClear.battleRuns} 场战斗`
                      : chapterClear.mode === "freeQueue"
                        ? (() => {
                            const chs = chapterClear.chapters ?? [];
                            const claimed = chs.reduce((s, c) => s + c.skippedClaimed, 0);
                            const nonZero = chs.reduce((s, c) => s + c.skippedNotZeroAp, 0);
                            const missing = chs.reduce((s, c) => s + c.skippedLocked + c.skippedNotFound, 0);
                            return `首通 ${chapterClear.completedQuests} · 已领 ${claimed}${nonZero > 0 ? ` · 非0AP ${nonZero}` : ""}${missing > 0 ? ` · 缺/锁 ${missing}` : ""} · 共 ${chapterClear.totalQuests} 关`;
                          })()
                        : `首通 ${chapterClear.completedQuests} 关 · 跳过 ${chapterClear.skippedQuests} 关 · 共 ${chapterClear.totalQuests} 关`}
                </Text>
                {storyPush ? <StoryPushSafety allowAppleRecovery={chapterClear.allowAppleRecovery} /> : (
                  <Badge size="1" color="teal" variant="soft">
                    {chapterClear.mode === "storyList" || chapterClear.mode === "storyChapter"
                      ? "0 AP · 禁石 · 禁令咒 · 禁苹果"
                      : chapterClear.allowNaturalAp ? "自然体 · 禁苹果/石/令咒" : "0 AP · 禁石 · 禁令咒 · 禁苹果/茶壶/风暴罐"}
                  </Badge>
                )}
              </Flex>
              <Text as="p" size="2" color="gray" role="status" mt="1" mb="0">{chapterClear.message}</Text>
              {chapterClear.bondRotation && (chapterClear.bondRotation.enabled || chapterClear.bondRotation.rotations > 0) && (
                <Text as="p" size="1" color="gray" mt="1" mb="0">已换人 {chapterClear.bondRotation.rotations} 次</Text>
              )}
              {Object.entries(chapterClear.bondRotation?.advice ?? {}).map(([slot, advice]) =>
                <Text key={slot} as="p" size="1" color="amber" mt="1" mb="0">{advice}</Text>)}
            </Box>
            <Flex gap="2" wrap="wrap" className="workflow-dock-actions">
              {chapterResumable && (
                <Button
                  size="2"
                  disabled={busyKey === "chapterClear"}
                  onClick={() => void runAction("chapterClear", async () => {
                    const updated = await invoke<CnActiveWorkflows["chapterClear"]>("resume_cn_chapter_clear_workflow", { workflowId: chapterClear.id });
                    if (alive.current) setWorkflows((current) => ({ ...current, chapterClear: updated }));
                  })}
                >
                  重新核对并继续
                </Button>
              )}
              {chapterPauseActions(chapterClear).map(({ command, label, title, pauseId }) => (
                <Button
                  key={pauseId ?? command}
                  title={title}
                  size="2"
                  variant="soft"
                  color="gray"
                  disabled={busyKey === "chapterClear"}
                  onClick={() => void runAction("chapterClear", async () => {
                    const updated = await invoke<CnActiveWorkflows["chapterClear"]>(command, {
                      workflowId: chapterClear.id, ...(pauseId && { pauseId }),
                    });
                    if (alive.current) setWorkflows(current => ({ ...current, chapterClear: updated }));
                  })}
                >
                  {label}
                </Button>
              ))}
              {chapterResumable && (
                <Button
                  size="2"
                  variant="soft"
                  color="gray"
                  disabled={exportingKeys.chapterClear === chapterClear.id}
                  onClick={() => void exportDiagnostic("chapterClear", chapterClear.id, "chapterClear", chapterClear.message)}
                >
                  {exportingKeys.chapterClear === chapterClear.id ? "导出中…" : "导出脱敏诊断包"}
                </Button>
              )}
              {onOpenChapterClear && (
                <Button size="2" variant="soft" onClick={onOpenChapterClear}>查看清单</Button>
              )}
              {chapterCanDiscard(chapterClear) && (
                <Button size="2" variant="soft" color="red" disabled={busyKey === "chapterClear"}
                  onClick={() => void runAction("chapterClear", async () => {
                    await invoke("cancel_cn_chapter_clear_workflow", { workflowId: chapterClear.id });
                    if (alive.current) setWorkflows(current =>
                      current.chapterClear?.id === chapterClear.id ? { ...current, chapterClear: null } : current);
                  })}>取消并清除任务</Button>
              )}
              {canDismiss("chapterClear") && (
                <Button size="2" variant="ghost" color="gray" onClick={() => void dismiss("chapterClear")}>收起</Button>
              )}
              {!chapterTerminal && (
                <Button
                  size="2"
                  variant="soft"
                  color="gray"
                  disabled={busyKey === "chapterClear"}
                  onClick={() => void runAction("chapterClear", async () => {
                    const updated = await invoke<CnActiveWorkflows["chapterClear"]>("stop_cn_chapter_clear_workflow", { workflowId: chapterClear.id });
                    if (alive.current) setWorkflows((current) => ({ ...current, chapterClear: updated }));
                  })}
                >
                  {storyPush ? "停止" : "停止清理"}
                </Button>
              )}
            </Flex>
          </Flex>
          {notices.chapterClear?.id === chapterClear.id && (
            <Text as="p" size="1" color="gray" role="status" mt="1" mb="0">{notices.chapterClear.text}</Text>
          )}
          <InlineError message={errors.chapterClear || (exportErrors.chapterClear?.id === chapterClear.id ? exportErrors.chapterClear.text : "")} />
        </Box>
      )}

      {scheduler && (
        <Box
          className={`workflow-dock-card${schedulerAttention ? " workflow-dock-card--attention" : ""}`}
          role="region"
          aria-label="自动调度器进度"
        >
          <Flex align="center" justify="between" gap="3" wrap="wrap">
            <Box className="workflow-dock-main">
              <Flex align="center" gap="2" wrap="wrap">
                <Badge
                  color={scheduler.phase === "circuitBroken" ? "red" : scheduler.phase === "paused" ? "amber" : scheduler.phase === "sleeping" ? "blue" : "green"}
                  variant="soft"
                >
                  {scheduler.phase === "circuitBroken"
                    ? "熔断待确认"
                    : scheduler.phase === "paused"
                      ? "调度已暂停"
                      : scheduler.phase === "sleeping"
                        ? "休眠回体中"
                        : "自动调度中"}
                </Badge>
                <Text size="2" weight="bold">
                  自动调度台{scheduler.activeTaskTitle ? ` · ${scheduler.activeTaskTitle}` : ""}
                </Text>
                {scheduler.apCurrent != null && scheduler.apMax != null && (
                  <Text size="1" color="gray">
                    AP {scheduler.apCurrent}/{scheduler.apMax}
                    {scheduler.stormPods != null && scheduler.stormPodsMax != null
                      ? ` · 风暴罐 ${scheduler.stormPods}/${scheduler.stormPodsMax}`
                      : ""}
                  </Text>
                )}
              </Flex>
              <Text as="p" size="2" color="gray" role="status" mt="1" mb="0">{scheduler.message}</Text>
            </Box>
            <Flex gap="2" wrap="wrap" className="workflow-dock-actions">
              {schedulerAttention && (
                <Button
                  size="2"
                  variant="soft"
                  color="gray"
                  disabled={exportingKeys.scheduler === schedulerId}
                  onClick={() => void exportDiagnostic("scheduler", schedulerId, "scheduler", scheduler.message)}
                >
                  {exportingKeys.scheduler === schedulerId ? "导出中…" : "导出脱敏诊断包"}
                </Button>
              )}
              {onOpenScheduler && (
                <Button size="2" variant="soft" onClick={onOpenScheduler}>打开调度台</Button>
              )}
              {schedulerActive ? (
                <Button
                  size="2"
                  variant="soft"
                  color="gray"
                  disabled={busyKey === "scheduler"}
                  onClick={() => void runAction("scheduler", async () => {
                    await invoke("stop_cn_scheduler");
                    await refresh();
                  })}
                >
                  停止调度
                </Button>
              ) : canDismiss("scheduler") && (
                <Button
                  size="2"
                  variant="ghost"
                  color="gray"
                  onClick={() => void dismiss("scheduler")}
                >
                  收起
                </Button>
              )}
            </Flex>
          </Flex>
          {notices.scheduler?.id === schedulerId && (
            <Text as="p" size="1" color="gray" role="status" mt="1" mb="0">{notices.scheduler.text}</Text>
          )}
          <InlineError message={errors.scheduler || (exportErrors.scheduler?.id === schedulerId ? exportErrors.scheduler.text : "")} />
        </Box>
      )}
    </Box>
  );
}
