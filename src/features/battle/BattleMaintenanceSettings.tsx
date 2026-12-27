import { captureError } from "./inventoryEnhanceTarget";
import { InventoryEnhanceSettings } from "./InventoryEnhanceSettings";
import { BondCapStopSetting } from "./BondCapStopSetting";
import { resourceQuantity } from "./useAccountResourceCounts";
import type { EmberTarget } from "../../types/emberWorkflow";
import type { ProjectPatch, ProjectCommand, ProjectChange, OperationKeys } from "../projects/projectSaveQueue";
import { useEffect, useState } from "react";
import { Box, Button, Checkbox, Flex, Select, Switch, Text, TextField } from "@radix-ui/themes";
import { ArrowDownIcon, ArrowUpIcon, Cross2Icon } from "@radix-ui/react-icons";
import { invoke } from "../../tauri";
import { SectionHeading } from "../../components/common/SectionHeading";
import type { AutoDreamfireSettings, Project } from "../../types/project";
import type { BattleMaintenanceSettings as Settings } from "../../types/battleMaintenance";

function CostNote({ cost, limit }: { cost?: number | null; limit?: number | null }) {
  if (cost == null) return null;
  const over = limit != null && cost > limit;
  return <Text size="1" color={over ? "amber" : "gray"}> · Cost {cost}{over && "，比原从者高，放不下时会先卸下本位礼装"}</Text>;
}

export function BattleMaintenanceSettings({ project, disabled, onUpdate, onCommand, onSavingChange }: {
  project: Project;
  disabled: boolean;
  onUpdate: ProjectPatch;
  onCommand: ProjectCommand;
  onSavingChange?: (saving: boolean) => void;
}) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [search, setSearch] = useState("");
  const [custom, setCustom] = useState(false);
  const [notice, setNotice] = useState("");
  useEffect(() => {
    let live = true;
    setSettings(null); setError(""); setCustom(false); setNotice("");
    void invoke<Settings>("get_battle_maintenance_settings", { projectId: project.id })
      .then(value => { if (live) setSettings(value); })
      .catch(e => { if (live) setError(String(e)); });
    return () => { live = false; };
  }, [project.id]);
  const blocked = disabled || saving;
  async function save(keys: OperationKeys, edit: ProjectChange) {
    setSaving(true); onSavingChange?.(true); setError(""); setNotice("");
    try {
      await onUpdate(project.id, keys, edit);
      setSettings(await invoke<Settings>("get_battle_maintenance_settings", { projectId: project.id }));
    } catch (e) { setError(String(e)); }
    finally { setSaving(false); onSavingChange?.(false); }
  }
  async function changeCandidates(slotId: string, intent:
    { strategy: "efficiency"; limit: number } | { candidateIds: number[] } |
    { edit: { moveUp: number } | { moveDown: number } | { remove: number } }
  ) {
    setSaving(true); onSavingChange?.(true); setError(""); setNotice("");
    try {
      const saved = await onCommand(project.id, "bondRotation:" + slotId, () =>
        invoke<Project>("apply_suggested_bond_rotation_candidates", {
          projectId: project.id, slotId, ...intent,
        }));
      if ("strategy" in intent) {
        const count = saved.bondRotation?.slots.find(s => s.slotId === slotId)?.candidates.length ?? 0;
        setNotice("推荐后共 " + count + " 名候补。");
      }
      setSettings(await invoke<Settings>("get_battle_maintenance_settings", { projectId: project.id }));
    } catch (e) { setError(String(e)); }
    finally { setSaving(false); onSavingChange?.(false); }
  }
  const inventory = project.inventoryEnhance ?? settings?.inventoryEnhance;
  async function captureTarget(pick?: () => Promise<EmberTarget | null>) {
    if (blocked || !inventory || inventory.targets.length >= 5) return;
    setSaving(true); onSavingChange?.(true); setError(""); setNotice("");
    try {
      const target = await (pick ? pick() : invoke<EmberTarget>("capture_cn_ember_target"));
      if (!target) return;
      const error = captureError(inventory.targets, target);
      if (error) throw new Error(error);
      await onUpdate(project.id, "inventoryEnhance:targets", latest => {
        const current = latest.inventoryEnhance ?? inventory;
        if (captureError(current.targets, target)) return {};
        return { inventoryEnhance: { ...current, targets: [...current.targets, target] } };
      });
      setSettings(await invoke<Settings>("get_battle_maintenance_settings", { projectId: project.id }));
    }
    finally { setSaving(false); onSavingChange?.(false); }
  }
  const policy = settings?.autoDreamfire;
  const target = settings?.rotation.targetBondLevel;
  const replacements = policy?.replacements ?? [];
  function toggleFixed(field: "fixedSlotIds" | "fixedCeSlotIds", slotId: string, checked: boolean) {
    if (!settings) return;
    void save("bondRotation:" + field + ":" + slotId, latest => {
      const rotation = latest.bondRotation ?? settings.rotation;
      const ids = rotation[field] ?? [];
      return { bondRotation: { ...rotation,
        [field]: checked ? [...new Set([...ids, slotId])] : ids.filter(id => id !== slotId),
      } };
    });
  }
  const owned = settings?.rotationOptions.slots.filter(slot =>
    slot.servantId != null &&
    project.slots.some(s => s.id === slot.slotId && s.type === "servant" && s.servantId === slot.servantId)
  ) ?? [];
  function updatePolicy(change: Partial<AutoDreamfireSettings>) {
    if (!policy) return;
    void save(Object.keys(change).map(key => "autoDreamfire:" + key), latest => {
      const current = latest.autoDreamfire ?? policy;
      const whitelistServantIds = (change.whitelistServantIds ?? current.whitelistServantIds)
        .filter(id => owned.some(slot => slot.servantId === id && latest.slots.some(s =>
          s.id === slot.slotId && s.type === "servant" && s.servantId === id)));
      return { autoDreamfire: { ...current, ...change, whitelistServantIds } };
    });
  }
  function changeTarget(targetBondLevel: number | null) {
    if (settings) void save("bondRotation:targetBondLevel", latest => ({ bondRotation: { ...(latest.bondRotation ?? settings.rotation), targetBondLevel } }));
  }
  function quota(field: "maxPerServant" | "maxPerTask" | "minLanternsReserve" | "minQpReserve",
    label: string, min: number, max: number) {
    if (!policy) return null;
    return <Text as="label" size="2" key={field}>
      {label}
      <TextField.Root key={policy[field]} size="2" aria-label={label} type="number" min={min} max={max} step={1}
        defaultValue={policy[field]} disabled={blocked}
        onKeyDown={e => { if (e.key === "Enter") e.currentTarget.blur(); }}
        onBlur={e => {
          const value = e.currentTarget.valueAsNumber;
          if (!Number.isSafeInteger(value) || value < min || value > max) {
            e.currentTarget.value = String(policy[field]);
            setError(label + "请输入范围内的整数");
          } else if (value !== policy[field]) {
            e.currentTarget.value = String(policy[field]);
            updatePolicy({ [field]: value });
          }
        }} />
    </Text>;
  }
  return <Box className="battle-panel battle-maintenance-panel" aria-label="自动续刷设置">
    <SectionHeading rail stacked english="CONTINUATION">自动续刷</SectionHeading>
    {error && <Text as="p" color="red" size="2" role="alert">{error}</Text>}
    {notice && <Text as="p" size="2" role="status">{notice}</Text>}
    {!settings ? <Text size="2" color="gray">{error ? "设置未加载，请切换队伍后重试。" : "读取续刷设置…"}</Text> : <Flex direction="column" gap="4">
      <Box>
        <Text as="label" size="2"><Flex align="center" gap="2"><Switch checked={settings.rotation.enabled} disabled={blocked}
          onCheckedChange={enabled => void save("bondRotation:enabled", latest => ({ bondRotation: { ...(latest.bondRotation ?? settings.rotation), enabled } }))} />满羁绊时换用候补</Flex></Text>
        {settings.rotation.enabled && <Flex direction="column" gap="3" mt="3">
          <Flex align="center" gap="2" wrap="wrap">
            <Text size="2">换人时机</Text>
            <Select.Root disabled={blocked} value={custom || (target != null && target !== 9) ? "custom" : target === 9 ? "nine" : "cap"}
              onValueChange={value => {
                setCustom(value === "custom");
                if (value !== "custom") changeTarget(value === "nine" ? 9 : null);
              }}>
              <Select.Trigger aria-label="换人时机" />
              <Select.Content position="popper">
                <Select.Item value="cap">满绊（达到当前上限）</Select.Item>
                <Select.Item value="nine">达到 9 绊（留 10 绊防溢出）</Select.Item>
                <Select.Item value="custom">自定义（5~14 绊）</Select.Item>
              </Select.Content>
            </Select.Root>
            {(custom || (target != null && target !== 9)) && <Select.Root disabled={blocked}
              value={target == null ? "" : String(target)} onValueChange={value => changeTarget(Number(value))}>
              <Select.Trigger aria-label="自定义羁绊等级" placeholder="选择等级" />
              <Select.Content position="popper">{Array.from({ length: 10 }, (_, i) =>
                <Select.Item key={i} value={String(i + 5)}>{i + 5} 绊</Select.Item>)}</Select.Content>
            </Select.Root>}
          </Flex>
          <Text as="label" size="2"><Flex align="center" gap="2">
            <Switch checked={settings.rotation.autoFill ?? false} disabled={blocked}
              onCheckedChange={autoFill => void save("bondRotation:autoFill", latest => ({ bondRotation: { ...(latest.bondRotation ?? settings.rotation), autoFill } }))} />
            非固定位按自动补全换人
          </Flex></Text>
          {settings.rotation.autoFill ? <>
            <Text size="1" color="gray">用国服迦勒底快照按当前礼装和御主 Cost 选人，入场前复核羁绊。只自动换从者，礼装保持原样，未固定礼装的建议见续刷状态。</Text>
            {settings.rotationOptions.slots.map(slot =>
              <Flex key={slot.slotId} align="center" gap="3" wrap="wrap">
                <Text size="2">{slot.slotIndex + 1} · {slot.name}</Text>
                {slot.lockedReason ? <Text size="1" color="gray">{slot.lockedReason}</Text> :
                  (["fixedSlotIds", "fixedCeSlotIds"] as const).map(field =>
                    <Text as="label" size="2" key={field}><Flex align="center" gap="1">
                      <Checkbox disabled={blocked} checked={settings.rotation[field]?.includes(slot.slotId) ?? false}
                        onCheckedChange={checked => toggleFixed(field, slot.slotId, checked === true)} />
                      {field === "fixedSlotIds" ? "固定从者" : "固定礼装"}
                    </Flex></Text>)}
              </Flex>)}
          </> : <>
          <Text size="1" color="gray">先换同 Cost 的候补，再换更低的，同类按下面的顺序。都没有时先用全队剩余的 Cost，还不够就卸下本位礼装再换。只换未达目标且未满绊的。推荐按每场基础羁绊 {settings.recommendationBaseBond} 点估算收益，一键推荐合并后最多保留 5 名合格候补。</Text>
          {settings.rotationOptions.warning && <Text size="1" color="gray">{settings.rotationOptions.warning}</Text>}
          <TextField.Root aria-label="搜索轮换候补" placeholder="搜索候补从者" value={search} disabled={blocked} onChange={e => setSearch(e.target.value)} />
          {settings.rotationOptions.slots.map(slot => {
            const candidates = settings.rotation.slots.find(s => s.slotId === slot.slotId)?.candidates ?? [];
            return <Flex key={slot.slotId} direction="column" gap="2" py="2" style={{ borderBottom: "1px solid var(--gray-5)" }}>
              <Flex align="center" justify="between" gap="3" wrap="wrap">
                <Text size="2" weight="medium">{String(slot.slotIndex + 1).padStart(2, "0")} · {slot.name}{slot.cost != null && ` · Cost ${slot.cost}`}</Text>
                {slot.lockedReason ? <Text size="1" color="gray">{slot.lockedReason}</Text> : <Select.Root value="" disabled={blocked}
                  onValueChange={value => void changeCandidates(slot.slotId, { candidateIds: [Number(value)] })}>
                  <Select.Trigger placeholder="添加候补" aria-label={`为${slot.slotIndex + 1}号位添加候补`} />
                  <Select.Content position="popper">
                    {settings.rotationOptions.candidates.filter(c => !candidates.includes(c.servantId) && (!search || `${c.name} ${c.className} ${c.servantId}`.toLowerCase().includes(search.toLowerCase())))
                      .map(c => <Select.Item key={c.servantId} value={String(c.servantId)}>{c.name} · {c.className}{c.cost != null ? ` · Cost ${c.cost}` : ""}{c.bondLevel != null ? ` · 绊${c.bondLevel}` : ""}{c.owned === true ? " · 已持有" : ""}</Select.Item>)}
                  </Select.Content>
                </Select.Root>}
              </Flex>
              {!slot.lockedReason && <Box><Button size="1" variant="soft" disabled={blocked}
                onClick={() => void changeCandidates(slot.slotId, { strategy: "efficiency", limit: 5 })}>一键按收益推荐候补</Button></Box>}
              {candidates.map((id, index) => <Flex key={id} align="center" gap="2" wrap="wrap">
                <Text size="2" style={{ flex: "1 1 140px" }}>{index + 1}. {settings.rotationOptions.candidates.find(c => c.servantId === id)?.name ?? `从者 ${id}`}
                  <CostNote cost={settings.rotationOptions.candidates.find(c => c.servantId === id)?.cost} limit={slot.cost} /></Text>
                <Button size="1" variant="ghost" aria-label={`上移${id}`} disabled={blocked || index === 0 || !!slot.lockedReason} onClick={() => void changeCandidates(slot.slotId, { edit: { moveUp: id } })}><ArrowUpIcon /></Button>
                <Button size="1" variant="ghost" aria-label={`下移${id}`} disabled={blocked || index === candidates.length - 1 || !!slot.lockedReason} onClick={() => void changeCandidates(slot.slotId, { edit: { moveDown: id } })}><ArrowDownIcon /></Button>
                <Button size="1" variant="ghost" color="gray" aria-label={`移除候补${id}`} disabled={blocked} onClick={() => void changeCandidates(slot.slotId, { edit: { remove: id } })}><Cross2Icon /></Button>
              </Flex>)}
            </Flex>;
          })}
          </>}
        </Flex>}
      </Box>
      <BondCapStopSetting disabled={blocked} hasUncovered={!!policy?.enabled
        && owned.some(slot => !policy.whitelistServantIds.includes(slot.servantId!))} />
      {policy && <Box>
        <Text as="label" size="2"><Flex align="center" gap="2">
          <Switch checked={policy.enabled} disabled={blocked} onCheckedChange={enabled => updatePolicy({ enabled })} />
          自动喂梦火（本次任务预授权）
        </Flex></Text>
        <Text as="p" size="1" color="gray" mt="2" mb="0">仅限逐个勾选的自有从者。每次消耗 1 个梦火和游戏显示的 QP，双读不一致或低于保留量时暂停。</Text>
        {policy.enabled && <Flex direction="column" gap="3" mt="3">
          <Text size="2">现在的规则：每位从者最多喂 {policy.maxPerServant} 次，整个任务最多 {policy.maxPerTask} 次，喂完至少留 {resourceQuantity(policy.minLanternsReserve)} 个梦火和 {resourceQuantity(policy.minQpReserve)} QP。</Text>
          <Text size="1" color="amber">勾选的从者如果也设了换人候补，会先喂梦火，达到下方的单从者上限或本任务上限后再换人。</Text>
          <Flex gap="3" wrap="wrap">
            {owned.map(slot => {
              const id = slot.servantId!;
              const ids = policy.whitelistServantIds;
              return <Text as="label" size="2" key={slot.slotId}><Flex align="center" gap="1">
                <Checkbox checked={ids.includes(id)} disabled={blocked} onCheckedChange={checked =>
                  updatePolicy({ whitelistServantIds: checked === true ? [...ids, id] : ids.filter(n => n !== id) })} />
                {slot.name}（#{id}）
              </Flex></Text>;
            })}
          </Flex>
          {!owned.some(slot => policy.whitelistServantIds.includes(slot.servantId!)) &&
            <Text size="1" color="gray">尚未勾选从者，不会自动使用梦火。助战不可选。</Text>}
          <Flex gap="3" wrap="wrap">
            {quota("maxPerServant", "单从者上限（1～5）", 1, 5)}
            {quota("maxPerTask", "本任务上限（1～10）", 1, 10)}
            {quota("minLanternsReserve", "梦火最低保留（个）", 0, 4_294_967_295)}
            {quota("minQpReserve", "QP 最低保留（点）", 0, Number.MAX_SAFE_INTEGER)}
          </Flex>
          <Text size="2" weight="medium">15 绊候补接替列表</Text>
          <Text size="1" color="gray">白名单从者满 15 绊时，固定位也按顺序接替。战斗指令锁定、冠位或无可用候补时暂停。接替不授予梦火权限。</Text>
          <Select.Root value="" disabled={blocked} onValueChange={value => updatePolicy({replacements: [...replacements, Number(value)]})}>
            <Select.Trigger aria-label="添加 15 绊候补" placeholder="添加 15 绊候补" />
            <Select.Content position="popper">
              {settings.rotationOptions.candidates.filter(c => c.servantId > 1 && !replacements.includes(c.servantId)
                && !owned.some(slot => slot.servantId === c.servantId)).map(c =>
                  <Select.Item key={c.servantId} value={String(c.servantId)}>{c.name} · {c.className}{c.cost != null ? ` · Cost ${c.cost}` : ""}{c.bondLevel != null ? ` · 绊${c.bondLevel}` : ""}</Select.Item>)}
            </Select.Content>
          </Select.Root>
          {replacements.map((id, index) => <Flex key={id} align="center" gap="2">
            <Text size="2">{index + 1}. {settings.rotationOptions.candidates.find(c => c.servantId === id)?.name ?? `从者 ${id}`}</Text>
            <Button size="1" variant="ghost" aria-label={`上移接替候补${id}`} disabled={blocked || index === 0} onClick={() => {
              const next = [...replacements];
              [next[index - 1], next[index]] = [id, next[index - 1]];
              updatePolicy({ replacements: next });
            }}><ArrowUpIcon /></Button>
            <Button size="1" variant="ghost" color="gray" aria-label={`移除接替候补${id}`} disabled={blocked}
              onClick={() => updatePolicy({ replacements: replacements.filter(n => n !== id) })}><Cross2Icon /></Button>
          </Flex>)}
        </Flex>}
      </Box>}
      {inventory && <InventoryEnhanceSettings policy={inventory} disabled={blocked} onError={setError}
        onCapture={captureTarget}
        onChange={(key, edit) => void save("inventoryEnhance:" + key, latest => {
          const current = latest.inventoryEnhance ?? inventory;
          return { inventoryEnhance: { ...current, ...edit(current) } };
        })} />}
      {saving && <Text size="1" color="gray" role="status">保存设置…</Text>}
    </Flex>}
  </Box>;
}
