import type { ProjectCommand } from "../projects/projectSaveQueue";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Badge, Button, Flex, Select, Switch, Text, TextField } from "@radix-ui/themes";
import { MagnifyingGlassIcon, PlusIcon } from "@radix-ui/react-icons";
import { invoke } from "../../tauri";
import type { Project } from "../../types/project";
import type { BattleMaintenanceSettings } from "../../types/battleMaintenance";
import type { BondBonuses, BondCalculationResult, BondOptions, BondRequest, BondRow, BondStrategy, BondTarget } from "../../types/bondCalculator";

export interface CalculatorProps {
  activeProjectId?: string | null;
  onCommand?: ProjectCommand;
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return <Flex direction="column" gap="1" minWidth="0"><Text size="1" color="gray">{label}</Text>{children}</Flex>;
}

function Numeric({ label, value, onChange, placeholder, step }: {
  label: string; value: string; onChange: (v: string) => void; placeholder?: string; step?: number;
}) {
  return <Field label={label}><TextField.Root aria-label={label} type="number" min={0} step={step ?? 1}
    placeholder={placeholder} value={value} onChange={e => onChange(e.target.value)} /></Field>;
}

function Toggle({ label, checked, change }: { label: string; checked: boolean; change: (v: boolean) => void }) {
  return <Flex asChild align="center" gap="2"><label><Switch size="1" checked={checked} onCheckedChange={change} /><Text size="2">{label}</Text></label></Flex>;
}

function Distance({ goal }: { goal: BondTarget | null }) {
  if (!goal) return <>—</>;
  return goal.remaining ? <>{goal.runs.toLocaleString()} 场<small>差 {goal.remaining.toLocaleString()} 点</small></> : <>已达成</>;
}

function Projection({ rows }: { rows: BondRow[] }) {
  return <div className="chaldea-table-wrap"><table className="chaldea-table bond-results" aria-label="羁绊里程碑">
    <thead><tr><th>位置 / 从者</th><th>单场羁绊</th><th>下一级</th><th>9 绊</th><th>10 绊</th><th>当前上限</th><th>15 绊</th><th>下一次出石</th><th>预计圣晶石</th></tr></thead>
    <tbody>{rows.map(r => <tr key={r.slot ?? "manual"}>
      <td><strong>{r.slot == null ? "试算" : `${r.slot + 1} 号位`} · {r.name}</strong>
        <small>{r.level} / {r.cap} 绊 · {r.points.toLocaleString()} 点{r.estimated && "（估算）"}</small>
        {r.capped && <Badge color="amber">已满上限</Badge>}</td>
      <td><Text weight="bold" color="blue">{r.perRunBond.toLocaleString()}</Text>
        <small>礼装 +{r.ceBonusBps / 100}% · 引导 +{r.guidanceBps / 100}%<br />位置 ×{r.positionPct / 100}</small></td>
      {[r.next, r.nine, r.ten, r.currentCap, r.fifteen].map((goal, i) => <td key={i}><Distance goal={goal} /></td>)}
      <td>{r.nextSq ? <>{r.nextSq.level} 绊 · {r.nextSq.sq} 石<small>{r.nextSq.runs} 场{r.nextSq.level > r.cap && " · 需解锁"}</small></> : "—"}</td>
      <td>上限 {r.sqToCap} 石<small>15 绊共 {r.sqToFifteen} 石</small></td>
    </tr>)}</tbody>
  </table></div>;
}

function Candidates({ projectId, baseBond, bonuses, onCommand }: CalculatorProps & {
  projectId: string | null; baseBond: number; bonuses: BondBonuses;
}) {
  const [settings, setSettings] = useState<BattleMaintenanceSettings | null>(null);
  const [slotId, setSlotId] = useState("");
  const [strategy, setStrategy] = useState<BondStrategy>("fastestSq");
  const [target, setTarget] = useState("cap");
  const [count, setCount] = useState("3");
  const targetBondLevel = strategy === "closest" && target !== "cap" ? Number(target) : null;
  const recommendation = useMemo(() => ({
    projectId, baseBond, strategy, bonuses, slotId: slotId || null, targetBondLevel,
  }), [projectId, baseBond, strategy, bonuses, slotId, targetBondLevel]);
  const [rows, setRows] = useState<BondRow[] | null>(null);
  const [error, setError] = useState("");
  const [slotError, setSlotError] = useState("");
  const [message, setMessage] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (!projectId) return;
    let live = true;
    void invoke<BattleMaintenanceSettings>("get_battle_maintenance_settings", { projectId }).then(s => {
      if (!live) return;
      setSettings(s);
      setSlotId(s.rotationOptions.slots.find(slot => !slot.lockedReason)?.slotId ?? "");
    }).catch(e => { if (live) setSlotError(String(e)); });
    return () => { live = false; };
  }, [projectId]);
  useEffect(() => {
    let live = true;
    setRows(null);
    setError("");
    setMessage("");
    const timer = window.setTimeout(() => {
      void invoke<BondRow[]>("suggest_bond_rotation_candidates", recommendation)
        .then(value => { if (live) setRows(value); }).catch(e => { if (live) setError(String(e)); });
    }, 140);
    return () => { live = false; window.clearTimeout(timer); };
  }, [recommendation]);

  async function save() {
    if (!rows || !projectId || !slotId || !onCommand) return;
    setSaving(true);
    setError("");
    setMessage("");
    try {
      const saved = await onCommand(projectId, "bondRotation:" + slotId, () =>
        invoke<Project>("apply_suggested_bond_rotation_candidates", {
          ...recommendation, limit: Number(count),
        }));
      setMessage("候补名单已更新，自动轮换" + (saved.bondRotation?.enabled ? "已开启" : "未开启") + "。");
    } catch (e) { setError(String(e)); }
    finally { setSaving(false); }
  }
  return <section aria-label="高收益羁绊候补推荐">
    <Flex align="center" gap="2" wrap="wrap" mb="3">
      <Text weight="medium" size="3" mr="auto">高收益羁绊候补推荐</Text>
      <Select.Root size="1" value={strategy} onValueChange={v => setStrategy(v as BondStrategy)}>
        <Select.Trigger aria-label="推荐排序" /><Select.Content>
          <Select.Item value="fastestSq">最快出石</Select.Item>
          <Select.Item value="closest">最快满绊/9绊</Select.Item>
          <Select.Item value="efficiency">最高单场产石</Select.Item>
        </Select.Content>
      </Select.Root>
      {strategy === "closest" && <Select.Root size="1" value={target} onValueChange={setTarget}>
        <Select.Trigger aria-label="推荐目标" /><Select.Content>
          <Select.Item value="cap">{projectId ? "跟随队伍" : "当前上限"}</Select.Item><Select.Item value="9">9 绊</Select.Item><Select.Item value="10">10 绊</Select.Item>
        </Select.Content>
      </Select.Root>}
    </Flex>
    {projectId && <Flex align="center" gap="3" wrap="wrap" mb="3">
      <Select.Root value={slotId} onValueChange={setSlotId}>
        <Select.Trigger aria-label="轮换槽位" placeholder="选择轮换槽位" /><Select.Content>
          {settings?.rotationOptions.slots.map(s => <Select.Item key={s.slotId} value={s.slotId} disabled={!!s.lockedReason}>
            {s.slotIndex + 1} 号位 · {s.name}{s.lockedReason && `（${s.lockedReason}）`}
          </Select.Item>)}
        </Select.Content>
      </Select.Root>
      <Text size="2">合并后最多保留</Text><TextField.Root style={{ width: 68 }} type="number" min="1" aria-label="推荐人数" value={count} onChange={e => setCount(e.target.value)} />
      <Button variant="soft" loading={saving} disabled={!onCommand || !slotId || !rows?.length || !Number.isInteger(Number(count)) || Number(count) < 1} onClick={() => void save()}><PlusIcon />加入候补</Button>
      {settings && !slotId && <Text size="1" color="gray">当前没有可轮换的位置</Text>}
    </Flex>}
    {!projectId && <Text as="p" size="1" color="gray">按后排试算，选择队伍后可写入轮换槽位。</Text>}
    {(error || slotError) && <Text as="p" role="alert" color="red" size="2">{error || slotError}</Text>}
    {message && <Text as="p" role="status" size="2" color="green">{message}</Text>}
    {rows?.length === 0 && <Text size="2" color="gray">没有符合条件的已持有从者</Text>}
    {!!rows?.length && <div className="chaldea-table-wrap"><table className="chaldea-table" aria-label="羁绊候补">
      <thead><tr><th>候补从者</th><th>当前羁绊</th><th>单场</th><th>目标</th><th>所需场次</th><th>可得圣晶石</th></tr></thead>
      <tbody>{rows.map(r => <tr key={r.atlasId}><td>{r.name} {r.nearDreamfire && <Badge color="purple">下一级可开梦火</Badge>}</td>
        <td>{r.level} / {r.cap} 绊</td><td>{r.perRunBond.toLocaleString()}</td>
        <td>{r.target ? `${r.target.level} 绊` : "上限内无石"}</td><td><Distance goal={r.target} /></td><td>{r.target?.sq ?? 0} 石</td>
      </tr>)}</tbody>
    </table></div>}
  </section>;
}

export function BondCalculatorView({ activeProjectId, onCommand }: CalculatorProps) {
  const [options, setOptions] = useState<BondOptions | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectId, setProjectId] = useState(activeProjectId ?? "");
  const [preset, setPreset] = useState("custom");
  const [base, setBase] = useState("");
  const [keyword, setKeyword] = useState("");
  const [questLabel, setQuestLabel] = useState("");
  const [quests, setQuests] = useState<BondOptions["quests"]>([]);
  const [query, setQuery] = useState("");
  const [atlas, setAtlas] = useState("100100");
  const [level, setLevel] = useState("0");
  const [points, setPoints] = useState("");
  const [extensions, setExtensions] = useState("0");
  const [frontline, setFrontline] = useState(true);
  const [teapot, setTeapot] = useState(false);
  const [support, setSupport] = useState<boolean | null>(null);
  const [ce, setCe] = useState("");
  const [guidance, setGuidance] = useState("");
  const [extra, setExtra] = useState("0");
  const [plan, setPlan] = useState<BondCalculationResult | null>(null);
  const [error, setError] = useState("");
  const [loadError, setLoadError] = useState("");
  const [searchError, setSearchError] = useState("");
  useEffect(() => {
    let live = true;
    void invoke<BondOptions>("get_bond_calculator_presets").then(data => {
      if (!live) return;
      setOptions(data);
      setBase(String(data.presets[0].baseBond));
      setPreset(data.presets[0].id);
    }).catch(e => { if (live) setLoadError(String(e)); });
    void invoke<Project[]>("list_projects").then(data => {
      if (live) setProjects(data);
    }).catch(e => { if (live) setLoadError(String(e)); });
    return () => { live = false; };
  }, []);
  useEffect(() => {
    if (!keyword.trim()) return;
    let live = true;
    const timer = window.setTimeout(() => {
      void invoke<BondOptions>("get_bond_calculator_presets", { keyword }).then(data => {
        if (live) setQuests(data.quests);
      }).catch(e => { if (live) setSearchError(String(e)); });
    }, 180);
    return () => { live = false; window.clearTimeout(timer); };
  }, [keyword]);

  const bonuses = useMemo<BondBonuses>(() => ({
    ceBonusBps: ce === "" ? null : Math.round(Number(ce) * 100),
    guidanceCount: guidance === "" ? null : Number(guidance),
    extraBonusBps: Math.round(Number(extra) * 100), teapot, startingSupport: support,
  }), [ce, guidance, extra, teapot, support]);
  useEffect(() => {
    if (!base) return;
    let live = true;
    const timer = window.setTimeout(() => {
      const request: BondRequest = {
        projectId: projectId || null, baseBond: Number(base), bonuses,
        manual: projectId ? null : { atlasId: Number(atlas), level: Number(level), points: points ? Number(points) : null, bondLimitExtensions: Number(extensions), frontline },
      };
      void invoke<BondCalculationResult>("calculate_bond_plan", { request }).then(data => {
        if (live) { setPlan(data); setError(""); }
      }).catch(e => { if (live) { setPlan(null); setError(String(e)); } });
    }, 120);
    return () => { live = false; window.clearTimeout(timer); };
  }, [projectId, base, bonuses, atlas, level, points, extensions, frontline]);

  const matches = options?.servants.filter(s => [s.name, s.collectionNo, s.atlasId].some(v => String(v).includes(query.trim()))) ?? [];
  return <section aria-label="羁绊计算器" className="bond-calculator">
    <Flex align="center" justify="between" gap="2" wrap="wrap">
      <Text size="3" weight="medium">羁绊计算器</Text>
      {plan && !plan.hasSnapshot && <Text size="1" color="gray">手动导入抓包或同步迦勒底可自动带入全 Box 羁绊</Text>}
    </Flex>
    <div className="workshop-glass bond-settings">
      <div className="bond-fields">
        <Field label="关卡预设"><Select.Root value={preset} onValueChange={v => {
          setPreset(v);
          setQuestLabel("");
          const selected = options?.presets.find(p => p.id === v);
          if (selected) setBase(String(selected.baseBond));
        }}>
          <Select.Trigger aria-label="关卡预设" /><Select.Content>
            {options?.presets.map(p => <Select.Item key={p.id} value={p.id}>{p.label}</Select.Item>)}
            <Select.Item value="custom">{questLabel || "自定义关卡"}</Select.Item>
          </Select.Content>
        </Select.Root></Field>
        <Numeric label="基础羁绊" value={base} onChange={v => { setBase(v); setPreset("custom"); setQuestLabel(""); }} />
        <Field label="国服关卡检索"><TextField.Root aria-label="国服关卡检索" placeholder="地名、关卡名或 ID" value={keyword} onChange={e => { setKeyword(e.target.value); setSearchError(""); setQuests([]); }}>
          <TextField.Slot><MagnifyingGlassIcon /></TextField.Slot>
        </TextField.Root></Field>
        <Field label="工坊编队"><Select.Root value={projectId || "manual"} onValueChange={v => { setProjectId(v === "manual" ? "" : v); setSupport(null); setPlan(null); }}>
          <Select.Trigger aria-label="工坊编队" /><Select.Content>
            <Select.Item value="manual">手动试算</Select.Item>
            {projects.map(p => <Select.Item key={p.id} value={p.id}>{p.name}</Select.Item>)}
          </Select.Content>
        </Select.Root></Field>
      </div>
      {preset === "grand-6" && <Text size="1" color="gray">当前使用通用预设，国服具体关卡的基础羁绊可在关卡检索中选择。</Text>}
      {keyword.trim() && <div className="bond-choices">
        {quests.map(q => <Button variant="ghost" size="1" key={q.questId} onClick={() => {
          setBase(String(q.baseBond)); setQuestLabel(q.label); setPreset("custom"); setKeyword("");
        }}>{q.label} · {q.baseBond} 点</Button>)}
        {!quests.length && <Text size="1" color="gray">{searchError || "暂无匹配关卡"}</Text>}
      </div>}
      {!projectId && <div className="bond-fields">
        <Field label="从者"><TextField.Root size="1" aria-label="搜索从者" value={query} placeholder="名称、图鉴编号或 ID" onChange={e => setQuery(e.target.value)} />
          <Select.Root value={atlas} onValueChange={v => { setAtlas(v); setQuery(""); setPoints(""); }}>
            <Select.Trigger aria-label="试算从者" /><Select.Content>
              {matches.map(s => <Select.Item key={s.atlasId} value={String(s.atlasId)}>#{s.collectionNo} {s.name} · {s.rarity}★</Select.Item>)}
            </Select.Content>
          </Select.Root>
        </Field>
        <Numeric label="当前羁绊等级" value={level} onChange={setLevel} />
        <Numeric label="累计羁绊点" value={points} onChange={setPoints} placeholder="默认等级起点" />
        <Numeric label="上限开放次数" value={extensions} onChange={setExtensions} />
      </div>}
      <div className="bond-fields">
        <Numeric label="礼装总加成 %" value={ce} onChange={setCe} placeholder={projectId ? "按编队" : "0"} step={0.01} />
        <Numeric label="梦火的引导数" value={guidance} onChange={setGuidance} placeholder={projectId ? "按编队" : "0"} />
        <Numeric label="额外活动加成 %" value={extra} onChange={setExtra} step={0.01} />
        <Flex gap="2" direction="column" justify="center">
          <Toggle label="星见茶壶 ×2" checked={teapot} change={setTeapot} />
          <Toggle label="前排助战 +4%" checked={support ?? plan?.startingSupport ?? false} change={setSupport} />
          {!projectId && <Toggle label="前排 +20%" checked={frontline} change={setFrontline} />}
        </Flex>
      </div>
    </div>
    {(loadError || error) && <Text role="alert" color="red" size="2">{loadError || error}</Text>}
    {base && plan && <>
      {plan.warnings.map(note => <Text key={note} size="1" color="amber">{note}</Text>)}
      {plan.rows.length ? <Projection rows={plan.rows} /> : <Text color="gray" size="2">队伍还没有上阵的自有从者。</Text>}
      <Text color="gray" size="1">满绊时单场数值为解锁后预计收益，超过上限的场次需先解锁。资料不全时按已知等级起点试算。</Text>
      {plan.hasSnapshot && <Candidates key={projectId} projectId={projectId || null} baseBond={Number(base)} bonuses={bonuses} onCommand={onCommand} />}
    </>}
  </section>;
}
