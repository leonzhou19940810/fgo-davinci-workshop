import { useMemo, useState } from "react";
import { Badge, Button, Checkbox, Dialog, Flex, Select, Text, TextField } from "@radix-ui/themes";
import { InlineError } from "../../components/common/InlineError";
import { invoke } from "../../tauri";
import type { ChaldeaAccountSnapshot } from "../../types/chaldeaAccount";
import type { EmberBatch, EmberPlan, SelectedServantLevel } from "../../types/emberPlan";
import type { EmberContinuationDraft, EmberTarget } from "../../types/emberWorkflow";
import type { QuestLocationResult } from "../../types/questGuide";
import { formatInvokeError } from "../../utils/formatInvokeError";
import { SnapshotFreshnessBadge } from "../chaldea/SnapshotFreshnessBadge";
import { emberStockFromSnapshot } from "../chaldea/useChaldeaAccountSnapshot";
import { SourceButton } from "./SourceButton";

const classes = ["剑", "弓", "枪", "骑", "术", "暗", "狂", "ALL"];
const emberNames = ["睿智的种火", "睿智的灯火", "睿智的大火", "睿智的猛火", "睿智的业火"];

export function EmberPlanDialog({
  onFind,
  onContinue,
  open: controlledOpen,
  onOpenChange: controlledOnOpenChange,
  hideTrigger = false,
  accountSnapshot = null,
  onOpenChaldea,
}: {
  onFind: (questClass: string) => void;
  onContinue?: (draft: EmberContinuationDraft, questClass: string) => void;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  hideTrigger?: boolean;
  accountSnapshot?: ChaldeaAccountSnapshot | null;
  onOpenChaldea?: () => void;
}) {
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false);
  const open = controlledOpen ?? uncontrolledOpen;
  const setOpen = controlledOnOpenChange ?? setUncontrolledOpen;
  const [current, setCurrent] = useState("");
  const [target, setTarget] = useState("");
  const [remaining, setRemaining] = useState("");
  const [questClass, setQuestClass] = useState("");
  const [rarity, setRarity] = useState("5");
  const [matched, setMatched] = useState("yes");
  const [owned, setOwned] = useState("0");
  const [liveStock, setLiveStock] = useState<(number | null)[][]>();
  const [hideSnapshotStock, setHideSnapshotStock] = useState(false);
  const [useAll, setUseAll] = useState(false);
  const [targetClass, setTargetClass] = useState("");
  const [doubleExp, setDoubleExp] = useState(false);
  const [batch, setBatch] = useState<EmberBatch>();
  const [location, setLocation] = useState("");
  const [completed, setCompleted] = useState("");
  const [sample, setSample] = useState<SelectedServantLevel>();
  const [result, setResult] = useState<EmberPlan>();
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const snapshotStock = useMemo(() => emberStockFromSnapshot(accountSnapshot), [accountSnapshot]);
  const stock = liveStock ?? (hideSnapshotStock ? undefined : snapshotStock?.rows);
  const stockSource = liveStock ? "live" : (!hideSnapshotStock && snapshotStock ? "snapshot" : null);

  async function readLevel() {
    setBusy(true);
    setMessage("");
    setResult(undefined);
    setSample(undefined);
    setBatch(undefined);
    setCompleted("");
    try {
      const value = await invoke<SelectedServantLevel>("read_cn_servant_level");
      setSample(value);
      if (value.remaining == null) setMessage("距升级 EXP 未能识别，可照游戏画面填写；留空按完整一级估算。");
      setQuestClass(value.emberClass === "狂" ? "" : value.emberClass ?? "");
      setTargetClass(value.emberClass == null ? "" : value.emberClass || "其他");
      setCurrent(String(value.current));
      setTarget(String(value.cap));
      setRemaining(value.remaining == null ? "" : String(value.remaining));
    } catch (error) { setMessage(formatInvokeError(error)); }
    finally { setBusy(false); }
  }

  async function readStock() {
    setBusy(true);
    setLiveStock(undefined);
    setHideSnapshotStock(false);
    setUseAll(false);
    setResult(undefined);
    setMessage("");
    try {
      const data = await invoke<{ rows: (number | null)[][] }>("read_cn_ember_stock");
      setLiveStock(data.rows);
    } catch (error) { setMessage(formatInvokeError(error)); }
    finally { setBusy(false); }
  }

  async function calculate() {
    setBusy(true);
    setResult(undefined);
    setLocation("");
    setMessage("");
    try {
      setResult(await invoke<EmberPlan>("plan_cn_embers", {
        current: Number(current), target: Number(target), remaining: remaining === "" ? null : Number(remaining),
        ...(useAll && stock ? { inventory: { targetClass: targetClass === "其他" ? 8 : classes.indexOf(targetClass), rows: stock } } : {}),
        rarity: Number(rarity), matched: matched === "yes", owned: Number(owned), ...(doubleExp ? { doubleExp: true } : {}),
      }));
    } catch (error) { setMessage(formatInvokeError(error)); }
    finally { setBusy(false); }
  }

  async function prepare() {
    setBusy(true);
    setMessage("");
    setCompleted("");
    setBatch(undefined);
    try {
      setBatch(await invoke<EmberBatch>("prepare_cn_ember_batch", { goal: Number(target) }));
    } catch (error) { setMessage(formatInvokeError(error)); }
    finally { setBusy(false); }
  }

  async function apply(selected: EmberBatch) {
    setBusy(true);
    setBatch(undefined);
    setMessage("");
    try {
      setCompleted(await invoke<string>("apply_cn_ember_batch", { batch: selected }));
      setLiveStock(undefined);
      setHideSnapshotStock(true);
      setUseAll(false);
      setSample(undefined);
      setResult(undefined);
      setCurrent(""); setRemaining(""); setOwned("0");
    } catch (error) { setMessage(formatInvokeError(error)); }
    finally { setBusy(false); }
  }

  return <Dialog.Root open={open} onOpenChange={(nextOpen) => {
    if (nextOpen) setHideSnapshotStock(false);
    setOpen(nextOpen);
  }}>
    {!hideTrigger && <Dialog.Trigger><Button variant="surface">种火规划</Button></Dialog.Trigger>}
    <Dialog.Content maxWidth="480px" className="ember-plan">
      <Dialog.Title>种火规划</Dialog.Title>
      <Dialog.Description size="2" color="gray">
        在游戏中选好强化对象，再读取等级和库存。
      </Dialog.Description>
      <Flex align="center" gap="3" my="3" wrap="wrap">
        <Button variant="soft" disabled={busy} onClick={readLevel}>读取游戏等级</Button>
        <Button variant="soft" disabled={busy} onClick={readStock}>读取种火库存</Button>
        {sample && <Text size="2">{sample.name || "所选从者"} · Lv. {sample.current}/{sample.cap}</Text>}
      </Flex>
      {stock && <details open className="ember-inventory">
        <summary>
          <Flex as="span" align="center" gap="2" wrap="wrap">
            <span>所持种火</span>
            {stockSource === "live" && <Badge color="green" variant="soft">游戏实时读取</Badge>}
            {stockSource === "snapshot" && <Badge color="gray" variant="soft">本地账本参考</Badge>}
          </Flex>
        </summary>
        {stockSource === "snapshot" && accountSnapshot && (
          <Flex align="center" justify="between" gap="2" wrap="wrap" my="2">
            <SnapshotFreshnessBadge
              capturedAt={accountSnapshot.source.capturedAt}
              onOpenChaldea={onOpenChaldea ? () => { setOpen(false); onOpenChaldea(); } : undefined}
            />
          </Flex>
        )}
        <table aria-label="所持种火">
          <caption>
            {stockSource === "snapshot" && snapshotStock
              ? `点击数量填入规划 · 来自本地账本（持有栏共 ${snapshotStock.heldTotal} 张${snapshotStock.storageTotal > 0 ? `，灵基保管室 ${snapshotStock.storageTotal} 张` : ""}）；实际强化前请以游戏实时读取为准。`
              : "点击数量填入规划，横线表示未识别。"}
          </caption>
          <thead><tr><th scope="col">职阶</th>{[5, 4, 3, 2, 1].map(n => <th scope="col" key={n}>{n}★</th>)}</tr></thead>
          <tbody>{stock.map((row, i) => <tr key={classes[i]}><th scope="row">{classes[i] === "暗" ? "杀" : classes[i]}</th>
            {row.map((count, j) => <td key={j}>{count === null ? "—" :
              <button type="button" disabled={busy} aria-label={`${classes[i]}阶 ${5-j}星 ${count}张`}
                onClick={() => {
                  setUseAll(false); setRarity(String(5-j)); setOwned(String(count)); setResult(undefined);
                  if (classes[i] === "ALL" || sample?.emberClass != null) setMatched(classes[i] === "ALL" || sample?.emberClass === classes[i] ? "yes" : "no");
                }}>{count}</button>}</td>)}</tr>)}</tbody>
        </table>
      </details>}
      {stock && <Flex gap="2" wrap="wrap" align="center" mb="3">
        <Text as="label" size="2" className="ember-stock-choice">
          <Flex as="span" align="center" gap="2">
            <Checkbox size="2" checked={useAll} disabled={busy}
              onCheckedChange={value => { setUseAll(value === true); setResult(undefined); }} />
            计入全部种火
          </Flex>
        </Text>
        {useAll && <Select.Root value={targetClass || undefined} onValueChange={v => { setTargetClass(v); setResult(undefined); }}>
          <Select.Trigger aria-label="强化对象职阶" placeholder="选择强化对象职阶" />
          <Select.Content>{[...classes.slice(0, 7), "其他"].map(c => <Select.Item key={c} value={c}>{c === "其他" ? "特殊职阶" : c + "阶"}</Select.Item>)}</Select.Content>
        </Select.Root>}
      </Flex>}
      <form onSubmit={e => { e.preventDefault(); void calculate(); }}>
        <fieldset disabled={busy} className="ember-fields">
          <label>当前等级<TextField.Root type="number" min="1" max="120" required value={current}
            onChange={e => { setCurrent(e.target.value); setBatch(undefined); setRemaining(""); setSample(undefined); setTargetClass(""); setResult(undefined); }} /></label>
          <label>目标等级<TextField.Root type="number" min={Number(current) || 1} max="120" required value={target}
            onChange={e => { setTarget(e.target.value); setResult(undefined); setBatch(undefined); }} /></label>
          <label>距下一级 EXP<TextField.Root type="number" min="0" placeholder="留空按整级估算" value={remaining}
            onChange={e => { setRemaining(e.target.value); setResult(undefined); }} /></label>
          <label>{useAll ? "缺口折算种火" : "使用种火"}<Select.Root value={rarity} onValueChange={v => { setRarity(v); setResult(undefined); }}>
            <Select.Trigger aria-label="使用种火" /><Select.Content>{emberNames.map((name, i) =>
              <Select.Item key={name} value={String(i + 1)}>{i + 1}★ {name}</Select.Item>)}</Select.Content>
          </Select.Root></label>
          <label>职阶加成<Select.Root value={matched} onValueChange={v => { setMatched(v); setResult(undefined); }}>
            <Select.Trigger aria-label="职阶加成" /><Select.Content><Select.Item value="yes">同职阶或 ALL</Select.Item>
              <Select.Item value="no">异职阶</Select.Item></Select.Content>
          </Select.Root></label>
          {!useAll && <label>这类种火库存<TextField.Root type="number" required min="0" value={owned}
            onChange={e => { setOwned(e.target.value); setResult(undefined); }} /></label>}
          <Text as="label" size="1" className="ember-event-bonus">
            <Flex as="span" align="center" gap="2">
              <Checkbox size="2" checked={doubleExp}
                onCheckedChange={value => { setDoubleExp(value === true); setResult(undefined); }} />
              游戏显示「获得 EXP 2倍」
            </Flex>
          </Text>
          <Button type="submit" variant="surface" disabled={useAll && !targetClass}>计算需求</Button>
        </fieldset>
      </form>
      {result && <div className="ember-result" role="status">
        <Text weight="bold">{result.experience.toLocaleString()} EXP</Text>
        {result.stockExperience != null
          ? <Text as="div" size="2">库存可提供 {result.stockExperience.toLocaleString()} EXP。{result.missing ? `剩余缺口折合所选种火 ${result.missing.toLocaleString()} 张。` : "已足够达到目标等级。"}</Text>
          : <Text as="div" size="2">普通成功需 {result.cards.toLocaleString()} 张，库存还缺 {result.missing.toLocaleString()} 张。</Text>}
        {sample && Number(target) > sample.cap && <Text as="div" size="2">超过当前上限 {sample.cap} 级，需先在游戏内提升上限。</Text>}
        {result.missing > 0 && <Flex align="center" gap="2" mt="2">
          <Select.Root value={questClass || "all"} onValueChange={v => { setLocation(""); setQuestClass(v === "all" ? "" : v); }}>
            <Select.Trigger aria-label="种火本职阶" /><Select.Content>
              <Select.Item value="all">全部种火本</Select.Item>
              {["剑", "弓", "枪", "骑", "术", "暗"].map(c => <Select.Item key={c} value={c}>{c === "暗" ? "杀" : c}阶种火本</Select.Item>)}
            </Select.Content>
          </Select.Root>
          <Button size="2" variant="soft" onClick={() => { setOpen(false); onFind(questClass); }}>查找种火本</Button>
          <Button size="2" variant="surface" disabled={busy} onClick={async () => {
            setBusy(true); setMessage(""); setLocation("");
            try {
              const located = await invoke<QuestLocationResult>("locate_cn_ember_for_class", { emberClass: questClass });
              setLocation(located.message);
            }
            catch (error) { setMessage(formatInvokeError(error)); } finally { setBusy(false); }
          }}>定位可用极级</Button>
        </Flex>}
      </div>}
      {location && <Text as="p" size="2" role="status">{location}</Text>}
      <section className="ember-batch" aria-label="游戏内强化">
        <Text size="2" as="div" weight="bold" mb="2">游戏内强化</Text>
        {batch ? <>
          <Text as="div" weight="bold">{batch.servant} · Lv. {batch.current} → {batch.goal}</Text>
          <dl className="ember-batch-summary">
            <div><dt>本批素材</dt><dd>{[5, 4].filter(n => batch.stars.includes(n))
              .map(n => `${n}★ × ${batch.stars.filter(star => star === n).length}`).join("、")}（共 {batch.stars.length} 张）</dd></div>
            <div><dt>获得经验</dt><dd>+{batch.experience.toLocaleString()} EXP</dd></div>
            <div><dt>消耗量子</dt><dd>{batch.qp.toLocaleString()} QP</dd></div>
          </dl>
          <Button mt="2" variant="solid" disabled={busy} onClick={() => void apply(batch)}>确认使用这批种火强化</Button>
        </> : <>
          <Button variant="soft" disabled={busy || !Number.isInteger(Number(target)) || Number(target) < 2 || Number(target) > 120}
            onClick={() => void prepare()}>在游戏中自动选种火</Button>
          <Text as="div" size="2" color="gray" mt="1">按目标等级选择四、五星种火。每批最多 20 张，以游戏预览的经验和 QP 为准。</Text>
        </>}
        {completed && <Text as="div" size="2" role="status">{completed}</Text>}
      </section>
      {onContinue && <Flex direction="column" gap="2" mt="3">
        <Button variant="surface" disabled={busy || !Number.isInteger(Number(target)) || Number(target) < 2}
          onClick={async () => {
            setBusy(true); setMessage("");
            try {
              const selected = await invoke<EmberTarget>("capture_cn_ember_target");
              onContinue({target: selected, goal: Number(target)}, questClass);
              setOpen(false);
            } catch (e) { setMessage(formatInvokeError(e)); } finally { setBusy(false); }
          }}>记住当前从者，安排补刷后强化</Button>
        <Text size="1" color="gray">下一步选择种火本、补刷场数和强化预算。</Text>
      </Flex>}
      <InlineError message={message} className="ember-inline-error" />
      <Flex justify="between" align="center" mt="4">
        <SourceButton label="Mooncell 从者经验表" url="https://fgo.wiki/w/游戏数据基础#从者经验" />
        <Dialog.Close><Button variant="soft" color="gray">关闭</Button></Dialog.Close>
      </Flex>
    </Dialog.Content>
  </Dialog.Root>;
}
