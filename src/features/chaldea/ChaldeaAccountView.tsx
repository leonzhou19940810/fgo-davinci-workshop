import { BondCalculatorView, type CalculatorProps } from "./BondCalculatorView";
import { useMemo, useState } from "react";
import { Badge, Flex, SegmentedControl, Switch, Tabs, Text, TextField } from "@radix-ui/themes";
import { MagnifyingGlassIcon } from "@radix-ui/react-icons";
import type { ChaldeaAccountSnapshot, ChaldeaOwnedCard } from "../../types/chaldeaAccount";
import { accountTime } from "./format";
import { DREAMFIRE_ITEM_ID, decodeEmberSvtId, isDreamfireCandidate } from "./useChaldeaAccountSnapshot";

function amount(value: number | null | undefined) { return value == null ? "未知" : value.toLocaleString("zh-CN"); }

function Cards({ cards, snapshot, essence = false, unknown = false }: { cards: ChaldeaOwnedCard[]; snapshot: ChaldeaAccountSnapshot; essence?: boolean; unknown?: boolean }) {
  return <table className="chaldea-table">
    <thead><tr><th>{unknown ? "未分类卡片" : essence ? "概念礼装" : "从者"}</th><th>等级</th><th>{essence ? "突破" : "技能"}</th><th>{essence ? "保管位置" : "宝具"}</th><th>详情</th></tr></thead>
    <tbody>{cards.map(card => <tr key={card.instanceId}>
      <td><strong>{card.name ?? `未匹配名称 · ${card.svtId}`}</strong><small>ID {card.svtId} · 持有实例 {card.instanceId}</small></td>
      <td>{amount(card.level)}</td>
      <td>{essence ? amount(card.ascension) : card.skillLevels.map(amount).join(" / ")}</td>
      <td>{essence ? (card.inStorage ? "灵基保管室" : "持有栏") : amount(card.npLevel)}</td>
      <td><details className="chaldea-row-details"><summary>展开</summary>
        <dl><div><dt>经验</dt><dd>{amount(card.exp)}</dd></div><div><dt>HP / ATK</dt><dd>{amount(card.hp)} / {amount(card.atk)}</dd></div>
          {!essence && <><div><dt>再临 / 圣杯</dt><dd>{amount(card.ascension)} / {amount(card.grails)}</dd></div>
            <div><dt>附加技能</dt><dd>{snapshot.appendLevels.find(item => item.instanceId === card.instanceId)?.levels?.map(amount).join(" / ") ?? "未知"}</dd></div>
            <div><dt>从者硬币</dt><dd>{amount(snapshot.coins.find(item => item.svtId === card.svtId)?.quantity)}</dd></div>
            <div><dt>保管位置</dt><dd>{card.inStorage ? "灵基保管室" : "持有栏"}</dd></div></>}
          <div><dt>锁定</dt><dd>{card.locked == null ? "未知" : card.locked ? "已锁定" : "未锁定"}</dd></div>
        </dl>
      </details></td>
    </tr>)}</tbody>
  </table>;
}

interface GroupedCardSummary {
  svtId: number;
  name: string;
  tag: string | null;
  held: number;
  storage: number;
}

function GroupedMaterialCards({ rows, emptyLabel }: { rows: GroupedCardSummary[]; emptyLabel: string }) {
  return <table className="chaldea-table">
    <thead><tr><th>{emptyLabel}</th><th>持有栏</th><th>灵基保管室</th><th>合计</th></tr></thead>
    <tbody>{rows.map(row => <tr key={row.svtId}>
      <td><strong>{row.name}</strong><small>{row.tag ? `${row.tag} · ` : ""}ID {row.svtId}</small></td>
      <td>{row.held.toLocaleString("zh-CN")}</td>
      <td>{row.storage.toLocaleString("zh-CN")}</td>
      <td>{(row.held + row.storage).toLocaleString("zh-CN")}</td>
    </tr>)}</tbody>
  </table>;
}

const labels: Record<string, string> = { userGame: "御主", userItem: "道具", userSvt: "持有卡片", userSvtStorage: "灵基保管室", userSvtCollection: "从者记录", userSvtAppendPassiveSkill: "附加技能解锁", userSvtAppendPassiveSkillLv: "附加技能等级", userSvtCoin: "从者硬币", userSvtGrand: "冠位", userEquip: "御主礼装", userQuest: "关卡进度", userGacha: "召唤次数", userGachaPickupCollateral: "推荐召唤", userLogin: "登录天数" };
const domains = { servants: "持有从者", essences: "概念礼装", embers: "种火", statusUps: "芙芙", items: "道具", bond: "羁绊", grand: "冠位", unknown: "未分类" };

function groupMaterialCards(cards: ChaldeaOwnedCard[], kind: "ember" | "statusUp"): GroupedCardSummary[] {
  const byId = new Map<number, GroupedCardSummary>();
  for (const card of cards) {
    if (card.kind !== kind) continue;
    let group = byId.get(card.svtId);
    if (!group) {
      const decoded = kind === "ember" ? decodeEmberSvtId(card.svtId) : null;
      group = {
        svtId: card.svtId,
        name: card.name ?? `未匹配名称 · ${card.svtId}`,
        tag: decoded ? `${decoded.classLabel} · ${decoded.stars}★` : null,
        held: 0,
        storage: 0,
      };
      byId.set(card.svtId, group);
    }
    if (card.inStorage) group.storage += 1;
    else group.held += 1;
  }
  return Array.from(byId.values()).sort((a, b) => (b.held + b.storage) - (a.held + a.storage) || b.svtId - a.svtId);
}

export function ChaldeaAccountView({ snapshot, initialCalculator, ...calculatorProps }: CalculatorProps & { snapshot: ChaldeaAccountSnapshot; initialCalculator?: boolean }) {
  const [tab, setTab] = useState(initialCalculator ? "bond" : "servants");
  const [bondTab, setBondTab] = useState(initialCalculator ? "calculator" : "overview");
  const [query, setQuery] = useState("");
  const [onlyDreamfireCandidates, setOnlyDreamfireCandidates] = useState(false);

  const nameOf = (id: number | null) => id == null ? "未知从者" : snapshot.cards.find(card => card.svtId === id)?.name ?? `未匹配名称 · ${id}`;
  const normalizedQuery = query.trim().normalize("NFKC").toLowerCase();
  const matches = (...values: (string | number | null)[]) =>
    values.some(value => String(value ?? "").normalize("NFKC").toLowerCase().includes(normalizedQuery));

  const hasEmbers = snapshot.cards.some(card => card.kind === "ember");
  const hasStatusUps = snapshot.cards.some(card => card.kind === "statusUp");
  const hasUnknown = snapshot.cards.some(card => card.kind === "unknown");

  const emberGroups = useMemo(() => groupMaterialCards(snapshot.cards, "ember"), [snapshot.cards]);
  const statusUpGroups = useMemo(() => groupMaterialCards(snapshot.cards, "statusUp"), [snapshot.cards]);

  const dreamfireItem = snapshot.items.find(item => item.itemId === DREAMFIRE_ITEM_ID);
  const dreamfireCandidateCount = useMemo(
    () => snapshot.collections.filter(item => isDreamfireCandidate(item.bondLevel, item.bondLimitExtensions)).length,
    [snapshot.collections],
  );

  const cards = snapshot.cards.filter(card => (tab === "essences" ? card.kind === "craftEssence" : tab === "unknown" ? card.kind === "unknown" : card.kind === "servant") && matches(card.name, card.svtId, card.instanceId));
  const filteredEmbers = emberGroups.filter(group => matches(group.name, group.tag, group.svtId));
  const filteredStatusUps = statusUpGroups.filter(group => matches(group.name, group.svtId));
  const items = snapshot.items.filter(item => matches(item.name, item.itemId));
  const bond = snapshot.collections.filter(item =>
    matches(nameOf(item.svtId), item.svtId) &&
    (!onlyDreamfireCandidates || isDreamfireCandidate(item.bondLevel, item.bondLimitExtensions)),
  );
  const grand = snapshot.grandServants.filter(item => matches(nameOf(item.svtId), item.svtId, item.graphId));

  const count = tab === "items"
    ? items.length
    : tab === "bond"
      ? bond.length
      : tab === "grand"
        ? grand.length
        : tab === "embers"
          ? filteredEmbers.length
          : tab === "statusUps"
            ? filteredStatusUps.length
            : cards.length;

  const visibleTabs = Object.entries(domains).filter(([key]) => {
    if (key === "unknown") return hasUnknown;
    if (key === "statusUps") return hasStatusUps;
    if (key === "embers") return hasEmbers;
    return true;
  });

  return <>
    <section className="chaldea-account-overview" aria-label="本地账号概览">
      <div className="chaldea-master"><strong>{snapshot.master.name ?? "御主名称未知"}</strong><span>Lv. {amount(snapshot.master.level)} · {snapshot.server === "CN" ? "国服" : "日服"} · 账号 ••••{snapshot.accountId.slice(-4)}</span></div>
      <dl className="chaldea-currencies"><div><dt>QP</dt><dd>{amount(snapshot.master.qp)}</dd></div><div><dt>圣晶石</dt><dd>{amount(snapshot.master.stone)}</dd></div><div><dt>魔力棱镜</dt><dd>{amount(snapshot.master.mana)}</dd></div><div><dt>稀有棱镜</dt><dd>{amount(snapshot.master.rarePrism)}</dd></div></dl>
      <Flex wrap="wrap" gap="4" className="chaldea-timestamps"><Text size="1">上次采集 {accountTime(snapshot.source.capturedAt)}</Text><Text size="1">本地导入 {accountTime(snapshot.source.syncedAt)}</Text></Flex>
    </section>
    {hasUnknown && <Text as="p" size="1" color="gray">部分卡片尚未匹配名称或分类，可在「未分类」中查看持有记录。</Text>}
    <Tabs.Root value={tab} onValueChange={setTab} className="chaldea-domains">
      <Tabs.List aria-label="账号数据分类">{visibleTabs.map(([key, label]) => <Tabs.Trigger key={key} value={key} aria-label={label}>{label}</Tabs.Trigger>)}</Tabs.List>
      <Tabs.Content value={tab}>
      {tab === "bond" && <SegmentedControl.Root mt="3" value={bondTab} onValueChange={setBondTab} aria-label="羁绊工具">
        <SegmentedControl.Item value="overview">羁绊总览</SegmentedControl.Item>
        <SegmentedControl.Item value="calculator">羁绊计算器</SegmentedControl.Item>
      </SegmentedControl.Root>}
      {tab === "bond" && bondTab === "calculator" ? <BondCalculatorView key={snapshot.revision} {...calculatorProps} /> : <>
      <Flex gap="3" align="center" my="3" wrap="wrap" className="chaldea-list-toolbar">
        <TextField.Root aria-label="搜索账号数据" placeholder="搜索名称、标准 ID 或持有实例" value={query} onChange={event => setQuery(event.target.value)}><TextField.Slot><MagnifyingGlassIcon /></TextField.Slot></TextField.Root>
        {tab === "bond" && (
          <Flex align="center" gap="3" wrap="wrap">
            <Badge color={dreamfireCandidateCount > 0 ? "purple" : "gray"} variant="soft">
              可开梦火 {dreamfireCandidateCount} 名
            </Badge>
            <Text size="1" color="gray">
              梦火 {amount(dreamfireItem?.quantity)} 个 · QP {amount(snapshot.master.qp)}
            </Text>
            <Text as="label" size="1">
              <Flex as="span" align="center" gap="1">
                <Switch size="1" checked={onlyDreamfireCandidates} onCheckedChange={setOnlyDreamfireCandidates} />
                仅显示可开梦火
              </Flex>
            </Text>
          </Flex>
        )}
        <Text size="1" color="gray">{count} 条</Text>
      </Flex>
      <div className="chaldea-table-wrap" role="region" aria-label={domains[tab as keyof typeof domains]}>
        {count === 0 ? <Text as="p" className="chaldea-empty" color="gray" size="2">{query || onlyDreamfireCandidates ? "没有匹配的记录" : "暂无可显示记录；未提供的数据保持未知"}</Text>
          : tab === "items" ? <table className="chaldea-table"><thead><tr><th>道具</th><th>标准 ID</th><th>持有数量</th></tr></thead><tbody>{items.map(item => <tr key={item.itemId}><td>{item.name ?? "名称未知"}</td><td>{item.itemId}</td><td>{amount(item.quantity)}</td></tr>)}</tbody></table>
          : tab === "embers" ? <GroupedMaterialCards rows={filteredEmbers} emptyLabel="种火" />
          : tab === "statusUps" ? <GroupedMaterialCards rows={filteredStatusUps} emptyLabel="芙芙" />
          : tab === "bond" ? <table className="chaldea-table"><thead><tr><th>从者</th><th>羁绊等级</th><th>羁绊点数</th><th>上限开放次数</th><th>梦火状态</th></tr></thead><tbody>{bond.map(item => {
            const candidate = isDreamfireCandidate(item.bondLevel, item.bondLimitExtensions);
            return <tr key={item.svtId}>
              <td>{nameOf(item.svtId)}<small>ID {item.svtId}</small></td>
              <td>{amount(item.bondLevel)}</td>
              <td>{amount(item.bondPoints)}</td>
              <td>{amount(item.bondLimitExtensions)}</td>
              <td>{candidate ? <Badge color="purple" variant="soft">可开梦火</Badge> : "—"}</td>
            </tr>;
          })}</tbody></table>
          : tab === "grand" ? <table className="chaldea-table"><thead><tr><th>冠位从者</th><th>等级 / 宝具</th><th>技能</th><th>礼装</th></tr></thead><tbody>{grand.map(item => <tr key={item.graphId}><td>{nameOf(item.svtId)}<small>冠位 ID {item.graphId}</small></td><td>{amount(item.level)} / {amount(item.npLevel)}</td><td>{item.skillLevels.map(amount).join(" / ")}</td><td>{item.equipment.map((ce, index) => <small key={index}>{index + 1} · {ce?.svtId == null ? "未知" : nameOf(ce.svtId)}{ce && ` · Lv. ${amount(ce.level)}`}</small>)}</td></tr>)}</tbody></table>
          : <Cards cards={cards} snapshot={snapshot} essence={tab === "essences"} unknown={tab === "unknown"} />}
      </div>
      </>}
      </Tabs.Content>
    </Tabs.Root>
    <details className="chaldea-coverage"><summary>数据覆盖与未知项</summary><Text as="p" size="1" color="gray">未出现在本次响应中的分域保留原记录；未知字段不当作 0。</Text>
      <div className="chaldea-coverage-list">{snapshot.sections.map(section => <div key={section.name}><span>{labels[section.name] ?? section.name}</span><Badge color={section.presentInLastSync ? "gray" : "amber"} variant="soft">{section.presentInLastSync ? section.complete ? "完整" : "部分" : section.capturedAt == null ? "未知" : "沿用上次"}</Badge><small>{section.capturedAt == null ? "—" : accountTime(section.capturedAt)} · {section.rows} 条</small></div>)}</div>
      {snapshot.warnings.map((warning, index) => <Text as="p" size="1" key={index}>{warning}</Text>)}
    </details>
  </>;
}
