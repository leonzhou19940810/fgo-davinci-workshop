import { useState } from "react";
import { Button, Flex, Text } from "@radix-ui/themes";
import { invoke } from "../../tauri";
import type { ActivityQuestQuote } from "../../types/activityQuest";

export function ActivityQuestEntry({ questId }: { questId: number }) {
  const [quote, setQuote] = useState<ActivityQuestQuote | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  async function prepare() {
    setBusy(true); setQuote(null); setMessage(""); setError("");
    try {
      const value = await invoke<ActivityQuestQuote>("prepare_cn_activity_quest", { questId });
      setQuote(value); setMessage(value.message);
    } catch (error) { setError(String(error)); }
    finally { setBusy(false); }
  }
  async function enter() {
    if (!quote) return;
    setBusy(true); setError("");
    try {
      setMessage(await invoke<string>("enter_cn_activity_quest", {
        questId, expectedAp: quote.ap, expectedStormPods: quote.stormPods,
      }));
    } catch (error) { setError(String(error)); }
    finally { setBusy(false); setQuote(null); }
  }
  return <Flex direction="column" align="start" gap="2" style={{ width: "100%" }}>
    <Flex gap="3" align="center" wrap="wrap">
      <Button size="1" variant="soft" disabled={busy} onClick={() => void prepare()}>
        {busy ? "正在核对关卡…" : "在蓝叠定位活动关卡"}
      </Button>
      {quote && <>
        <Text size="2">本关消耗 {quote.ap} AP · {quote.stormPods} 个风暴罐</Text>
        <Button size="1" disabled={busy} onClick={() => void enter()}>进入该活动关卡助战</Button>
      </>}
    </Flex>
    {message && <Text size="1" role="status">{message}</Text>}
    {error && <Text size="1" color="red" role="alert">{error}</Text>}
  </Flex>;
}
