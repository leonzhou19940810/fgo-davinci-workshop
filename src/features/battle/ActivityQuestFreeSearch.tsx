import { useEffect, useState } from "react";
import { Button, Flex, Text, TextField } from "@radix-ui/themes";
import { MagnifyingGlassIcon } from "@radix-ui/react-icons";
import { invoke } from "../../tauri";
import type { ActivityQuest, FreeQuestSearchResult } from "../../types/activityQuest";

const SEARCH_DELAY_MS = 160;

/** The backend already filters to open, priced, auto-navigable free quests. */
export function ActivityQuestFreeSearch({ disabled, onPick }: {
  disabled: boolean;
  onPick: (quest: ActivityQuest) => boolean;
}) {
  const [query, setQuery] = useState("");
  const [reload, setReload] = useState(0);
  const [result, setResult] = useState<FreeQuestSearchResult & { query: string } | null>(null);
  const [error, setError] = useState<{ query: string; message: string } | null>(null);
  const term = query.trim();
  useEffect(() => {
    if (!term) return;
    let live = true;
    const timer = window.setTimeout(() => {
      invoke<FreeQuestSearchResult>("search_cn_free_quests", { query: term })
        .then(value => {
          if (!live) return;
          setResult({ query: term, total: value?.total ?? 0, podQuests: value?.podQuests ?? 0, quests: value?.quests ?? [] });
          setError(null);
        })
        .catch(reason => { if (live) setError({ query: term, message: String(reason) }); });
    }, SEARCH_DELAY_MS);
    return () => { live = false; window.clearTimeout(timer); };
  }, [term, reload]);

  const current = result?.query === term ? result : null;
  const failure = error?.query === term ? error.message : "";
  return <Flex direction="column" gap="2">
    <TextField.Root aria-label="搜索自由本" placeholder="搜索章节、地点、关卡名或 ID" value={query} disabled={disabled}
      style={{ minWidth: 0 }} onChange={event => setQuery(event.target.value)}>
      <TextField.Slot><MagnifyingGlassIcon /></TextField.Slot>
    </TextField.Root>
    {term && (failure ? <Flex gap="3" align="center" wrap="wrap">
      <Text size="1" color="red" role="alert" style={{ overflowWrap: "anywhere" }}>自由本读取失败：{failure}</Text>
      <Button size="1" variant="soft" disabled={disabled}
        onClick={() => { setError(null); setReload(value => value + 1); }}>重试搜索</Button>
    </Flex> : !current ? <Text size="1" color="gray">正在搜索…</Text>
      : current.quests.length === 0 ? <Text size="1" color="gray">没有找到自由本</Text>
      : <>
        <div className="free-quest-results" role="group" aria-label="自由本搜索结果">
          {current.quests.map(quest => <button key={quest.questId} type="button" className="free-quest-result" disabled={disabled}
            onClick={() => { if (onPick(quest)) setQuery(""); }}>
            <span className="free-quest-result-copy">
              <span className="free-quest-result-title">{quest.title}</span>
              <span className="free-quest-result-meta">{[quest.war, quest.spot].filter(Boolean).join(" · ")}</span>
            </span>
            <span className="free-quest-result-ap">{quest.ap} AP</span>
          </button>)}
        </div>
        {current.total > current.quests.length
          && <Text size="1" color="gray">共 {current.total} 个，继续输入可缩小范围</Text>}
      </>)}
    {term && !failure && Boolean(current?.podQuests)
      && <Text size="1" color="gray">另有 {current!.podQuests} 个每场要消耗风暴罐，请在自动排程里刷</Text>}
  </Flex>;
}
