import type { ProjectPatch } from "../projects/projectSaveQueue";
import { useEffect, useRef, useState } from "react";
import { Box, Button, Flex, SegmentedControl, Select, Text, TextField } from "@radix-ui/themes";
import { MagnifyingGlassIcon } from "@radix-ui/react-icons";
import { SectionHeading } from "../../components/common/SectionHeading";
import { invoke } from "../../tauri";
import { activityGroup, type ActivityQuest, type ActivityQuestRollover, type ActivityQuestTarget } from "../../types/activityQuest";
import { ActivityQuestOptions, RaidCatalogHint } from "./ActivityQuestOptions";
import { ActivityQuestFreeSearch } from "./ActivityQuestFreeSearch";
import type { Project } from "../../types/project";

export interface ActivitySelectionState {
  projectId: string;
  busy: boolean;
  blocked: boolean;
  title: string | null;
}

type QuestMode = "activity" | "free";

// Fold only full-width ASCII and space. General compatibility folding
// would also turn distinct Grand Roman numerals into substrings of each other.
function searchText(text: string) {
  return text.replace(/[\u3000\uff01-\uff5e]/g, char => char.normalize("NFKC")).toLowerCase();
}

/** Catalog filtering is presentation-only; the backend validates every saved/started target. */
export function ActivityQuestSettings({ project, disabled, onUpdate, onStateChange }: {
  project: Project;
  disabled: boolean;
  onUpdate: ProjectPatch;
  onStateChange: (state: ActivitySelectionState) => void;
}) {
  const [mode, setMode] = useState<QuestMode>(project.activityQuest?.freeQuest ? "free" : "activity");
  const [quests, setQuests] = useState<ActivityQuest[]>([]);
  const [loading, setLoading] = useState(true);
  const [catalogError, setCatalogError] = useState("");
  const [reload, setReload] = useState(0);
  const [query, setQuery] = useState("");
  const [war, setWar] = useState("all");
  const [attempt, setAttempt] = useState<{ target: ActivityQuestTarget | null } | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState("");
  const [rollover, setRollover] = useState<ActivityQuestRollover | null>(null);
  const [freeDetail, setFreeDetail] = useState<{ questId: number; quest: ActivityQuest | null; error: string } | null>(null);
  const [freeReload, setFreeReload] = useState(0);
  const knownFree = useRef(new Map<number, ActivityQuest>());
  const busyRef = useRef(false);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  useEffect(() => {
    let live = true;
    setLoading(true); setCatalogError("");
    const request = reload ? invoke<ActivityQuest[]>("get_cn_activity_quests", { refresh: true })
      : invoke<ActivityQuest[]>("get_cn_activity_quests");
    request.then(result => {
      if (live) setQuests(result ?? []);
    }).catch(error => { if (live) setCatalogError(String(error)); })
      .finally(() => { if (live) setLoading(false); });
    return () => { live = false; };
  }, [reload]);

  const target = attempt ? attempt.target : project.activityQuest;
  const isFree = target?.freeQuest === true;
  const freeQuestId = isFree ? target.questId : null;
  useEffect(() => {
    if (freeQuestId == null) return;
    const known = knownFree.current.get(freeQuestId);
    if (known) {
      setFreeDetail({ questId: freeQuestId, quest: known, error: "" });
      return;
    }
    let live = true;
    setFreeDetail({ questId: freeQuestId, quest: null, error: "" });
    invoke<ActivityQuest>("get_cn_free_quest", { questId: freeQuestId })
      .then(quest => {
        if (!live) return;
        if (quest) knownFree.current.set(freeQuestId, quest);
        setFreeDetail({ questId: freeQuestId, quest: quest ?? null, error: quest ? "" : "未读取到自由本" });
      })
      .catch(error => { if (live) setFreeDetail({ questId: freeQuestId, quest: null, error: String(error) }); });
    return () => { live = false; };
  }, [freeQuestId, freeReload]);
  const freeCurrent = freeQuestId != null && freeDetail?.questId === freeQuestId ? freeDetail : null;
  const freeQuest = freeCurrent?.quest ?? null;
  const freeError = freeCurrent?.error ?? "";
  const freeLoading = freeQuestId != null && !freeQuest && !freeError;

  const selected = isFree ? undefined : quests.find(quest => quest.questId === target?.questId);
  const persisted = target?.questId === project.activityQuest?.questId
    && target?.ap === project.activityQuest?.ap && target?.stormPods === project.activityQuest?.stormPods
    && Boolean(target?.freeQuest) === Boolean(project.activityQuest?.freeQuest);
  const awaitingSavedProject = attempt != null && !saveError && !persisted;
  const unavailable = target != null && !isFree && !loading && !catalogError && !selected;
  const unavailableQuestId = unavailable ? target.questId : null;
  // A free target only depends on its own lookup; the Grand catalog only on the catalog.
  const blocked = Boolean(unavailable) || saving || awaitingSavedProject || Boolean(saveError)
    || (isFree ? freeLoading || Boolean(freeError) : target != null && (loading || Boolean(catalogError)));
  const title = isFree ? freeQuest?.title ?? null : selected?.title ?? rollover?.expiredTitle ?? null;
  useEffect(() => {
    if (unavailableQuestId == null) {
      setRollover(null);
      return;
    }
    let live = true;
    setRollover(null);
    invoke<ActivityQuestRollover | null>("resolve_cn_activity_quest_rollover", { questId: unavailableQuestId })
      .then(result => {
        if (!live) return;
        const valid = result != null && typeof result === "object"
          && "successor" in result && result.successor != null
          && typeof result.message === "string";
        setRollover(valid ? result : null);
      })
      .catch(() => { if (live) setRollover(null); });
    return () => { live = false; };
  }, [unavailableQuestId]);
  useEffect(() => {
    onStateChange({ projectId: project.id, busy: saving || awaitingSavedProject, blocked, title });
  }, [awaitingSavedProject, blocked, onStateChange, project.id, saving, title]);
  useEffect(() => {
    if (attempt && persisted && !saving && !saveError) setAttempt(null);
  }, [attempt, persisted, saveError, saving]);

  function titleOf(next: ActivityQuestTarget | null) {
    if (!next) return null;
    return (next.freeQuest ? knownFree.current.get(next.questId)?.title
      : quests.find(quest => quest.questId === next.questId)?.title) ?? null;
  }
  async function save(next: ActivityQuestTarget | null) {
    if (busyRef.current || disabled) return;
    busyRef.current = true;
    setAttempt({ target: next }); setSaveError(""); setSaving(true);
    onStateChange({ projectId: project.id, busy: true, blocked: true, title: titleOf(next) });
    try { await onUpdate(project.id, "activityQuest", () => ({ activityQuest: next })); }
    catch (error) { if (mounted.current) setSaveError(`选关未保存：${String(error)}`); }
    finally { busyRef.current = false; if (mounted.current) setSaving(false); }
  }
  function pickFree(quest: ActivityQuest) {
    if (busyRef.current || disabled) return false;
    knownFree.current.set(quest.questId, quest);
    setFreeDetail({ questId: quest.questId, quest, error: "" });
    void save({ questId: quest.questId, ap: quest.ap, stormPods: 0, freeQuest: true });
    return true;
  }
  const hasRaids = quests.some(q => q.kind === "raid");
  const search = searchText(query.trim());
  const matches = quests.filter(quest => (war === "all" || activityGroup(quest) === war)
    && searchText(`${quest.title} ${activityGroup(quest)}`).includes(search));
  const titleCounts = new Map<string, number>();
  for (const quest of matches) {
    titleCounts.set(quest.title, (titleCounts.get(quest.title) ?? 0) + 1);
  }
  const formatOptionLabel = (quest: ActivityQuest) => (titleCounts.get(quest.title) ?? 0) > 1
    ? `${quest.title}（${quest.ap} AP · ${quest.stormPods} 风暴罐）`
    : quest.title;
  const controlsDisabled = disabled || saving || awaitingSavedProject;
  return <Box className="battle-panel battle-activity-panel" aria-label="选择关卡">
    <SectionHeading rail stacked english="QUEST">选择关卡</SectionHeading>
    <Flex direction="column" gap="3">
      <SegmentedControl.Root className="activity-quest-mode" size="1" value={mode} disabled={disabled}
        onValueChange={value => setMode(value as QuestMode)}>
        <SegmentedControl.Item value="activity">戴冠战 / 柱子战</SegmentedControl.Item>
        <SegmentedControl.Item value="free">自由本</SegmentedControl.Item>
      </SegmentedControl.Root>
      {mode === "free" ? <ActivityQuestFreeSearch disabled={controlsDisabled} onPick={pickFree} /> : <>
        <Flex gap="2" wrap="wrap">
          <TextField.Root aria-label={hasRaids ? "搜索活动关卡" : "搜索戴冠战"} placeholder="搜索关卡或难度" value={query} disabled={controlsDisabled}
            style={{ flex: "1 1 12rem", minWidth: 0 }} onChange={event => setQuery(event.target.value)}>
            <TextField.Slot><MagnifyingGlassIcon /></TextField.Slot>
          </TextField.Root>
          <Select.Root value={war} onValueChange={setWar} disabled={controlsDisabled || loading}>
            <Select.Trigger aria-label="活动地点或戴冠职阶" placeholder="全部地点与职阶" style={{ flex: "1 1 12rem", minWidth: 0 }} />
            <Select.Content><Select.Item value="all">全部地点与职阶</Select.Item>
              {[...new Set(quests.map(activityGroup))].map(value => <Select.Item key={value} value={value}>{value}</Select.Item>)}
            </Select.Content>
          </Select.Root>
        </Flex>
        <Select.Root value={selected && matches.includes(selected) ? String(selected.questId) : ""}
          disabled={controlsDisabled || loading || Boolean(catalogError) || matches.length === 0}
          onValueChange={value => {
            const quest = quests.find(item => String(item.questId) === value);
            if (quest) void save({ questId: quest.questId, ap: quest.ap, stormPods: quest.stormPods });
          }}>
          <Select.Trigger aria-label="关卡难度" placeholder={loading ? "正在读取关卡…" : matches.length ? "选择关卡与难度" : "没有匹配的开放关卡"} style={{ width: "100%", minWidth: 0 }} />
          <Select.Content><ActivityQuestOptions quests={matches} grandLabel={formatOptionLabel} /></Select.Content>
        </Select.Root>
        {!loading && <RaidCatalogHint quests={quests} disabled={controlsDisabled}
          refresh={() => { setWar("all"); setReload(value => value + 1); }} />}
      </>}
      <Flex align="center" justify="between" gap="3" wrap="wrap">
        <Flex direction="column" gap="1" role="status" style={{ flex: "1 1 18rem", minWidth: 0, overflowWrap: "anywhere" }}>
          {target ? isFree ? <>
            <Text size="2" weight="medium">{title ?? "已保存的自由本"}{saving ? " · 保存中…" : ""}</Text>
            <Text size="1" color="gray">
              {[freeQuest?.war, freeQuest?.spot, `每场最多 ${target.ap} AP`, "开始后自动前往助战"].filter(Boolean).join(" · ")}
            </Text>
          </> : <>
            <Text size="2" weight="medium">{title ?? "已保存的活动关卡"}{saving ? " · 保存中…" : ""}</Text>
            <Text size="1" color="gray">{selected?.kind === "raid"
              ? <>每场 {target.ap} AP · 请先打开目标空想树的关卡列表，开始后自动前往助战</>
              : <>每场最多 {target.ap} AP · {target.stormPods} 个风暴罐 · 开始后自动前往助战</>}</Text>
          </> : <Text size="2" color="gray">未选关 · 从助战或战斗画面接手{saving ? " · 保存中…" : ""}</Text>}
        </Flex>
        {(target || project.activityQuest || attempt) && <Button size="1" variant="ghost" color="gray" disabled={controlsDisabled} onClick={() => void save(null)}>清除选关</Button>}
      </Flex>
      {unavailable && <Flex gap="3" align="center" wrap="wrap">
        <Text size="1" color="red" role="alert">
          {rollover ? rollover.message : "已选关卡不在当前开放目录中，请重新选择或清除。"}
        </Text>
        {rollover && <Button size="1" variant="soft" disabled={controlsDisabled}
          onClick={() => void save({ questId: rollover.successor.questId, ap: rollover.successor.ap, stormPods: rollover.successor.stormPods })}>
          切换为当前开放版（{rollover.successor.ap} AP · {rollover.successor.stormPods} 风暴罐）
        </Button>}
      </Flex>}
      {freeError && <Flex gap="3" align="center" wrap="wrap">
        <Text size="1" color="red" role="alert" style={{ overflowWrap: "anywhere" }}>已选自由本读取失败：{freeError}</Text>
        <Button size="1" variant="soft" disabled={controlsDisabled} onClick={() => {
          if (freeQuestId != null) knownFree.current.delete(freeQuestId);
          setFreeReload(value => value + 1);
        }}>重新读取</Button>
      </Flex>}
      {catalogError && (mode === "activity" || (target != null && !isFree)) && <Flex gap="3" align="center" wrap="wrap"><Text size="1" color="red" role="alert">关卡目录读取失败：{catalogError}</Text>
        <Button size="1" variant="soft" disabled={loading || controlsDisabled} onClick={() => setReload(value => value + 1)}>重试读取</Button></Flex>}
      {saveError && <Flex gap="3" align="center" wrap="wrap"><Text size="1" color="red" role="alert">{saveError}</Text>
        <Button size="1" variant="soft" disabled={controlsDisabled} onClick={() => void save(attempt?.target ?? null)}>重试保存</Button></Flex>}
    </Flex>
  </Box>;
}
