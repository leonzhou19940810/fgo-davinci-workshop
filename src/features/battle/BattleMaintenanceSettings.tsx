import { useEffect, useState } from "react";
import { Box, Button, Flex, Select, Switch, Text, TextField } from "@radix-ui/themes";
import { ArrowDownIcon, ArrowUpIcon, Cross2Icon } from "@radix-ui/react-icons";
import { invoke } from "../../tauri";
import { SectionHeading } from "../../components/common/SectionHeading";
import type { Project } from "../../types/project";
import type { BattleMaintenanceSettings as Settings } from "../../types/battleMaintenance";

export function BattleMaintenanceSettings({ project, disabled, onUpdate, onSavingChange }: {
  project: Project;
  disabled: boolean;
  onUpdate: (project: Project) => Promise<void>;
  onSavingChange?: (saving: boolean) => void;
}) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [search, setSearch] = useState("");
  useEffect(() => {
    let live = true;
    setSettings(null); setError("");
    void invoke<Settings>("get_battle_maintenance_settings", { projectId: project.id })
      .then(value => { if (live) setSettings(value); })
      .catch(e => { if (live) setError(String(e)); });
    return () => { live = false; };
  }, [project.id]);
  const blocked = disabled || saving;
  async function save(next: Settings) {
    setSaving(true); onSavingChange?.(true); setError("");
    try {
      await onUpdate({ ...project, bondRotation: next.rotation });
      setSettings(await invoke<Settings>("get_battle_maintenance_settings", { projectId: project.id }));
    } catch (e) { setError(String(e)); }
    finally { setSaving(false); onSavingChange?.(false); }
  }
  function setCandidates(slotId: string, candidates: number[]) {
    if (!settings) return;
    const slots = settings.rotation.slots.filter(slot => slot.slotId !== slotId);
    if (candidates.length) slots.push({ slotId, candidates });
    void save({ ...settings, rotation: { ...settings.rotation, slots } });
  }
  return <Box className="battle-panel battle-maintenance-panel" aria-label="自动续刷设置">
    <SectionHeading rail stacked english="CONTINUATION">自动续刷</SectionHeading>
    {error && <Text as="p" color="red" size="2" role="alert">{error}</Text>}
    {!settings ? <Text size="2" color="gray">{error ? "设置未加载，请切换队伍后重试。" : "读取续刷设置…"}</Text> : <Flex direction="column" gap="4">
      <Box>
        <Text as="label" size="2"><Flex align="center" gap="2"><Switch checked={settings.rotation.enabled} disabled={blocked}
          onCheckedChange={enabled => void save({ ...settings, rotation: { ...settings.rotation, enabled } })} />满羁绊时换用候补</Flex></Text>
        {settings.rotation.enabled && <Flex direction="column" gap="3" mt="3">
          <Text size="1" color="gray">按候补顺序选择仍可积累羁绊的从者，保留礼装；不使用梦火。</Text>
          {settings.rotationOptions.warning && <Text size="1" color="gray">{settings.rotationOptions.warning}</Text>}
          <TextField.Root aria-label="搜索轮换候补" placeholder="搜索候补从者" value={search} disabled={blocked} onChange={e => setSearch(e.target.value)} />
          {settings.rotationOptions.slots.map(slot => {
            const candidates = settings.rotation.slots.find(s => s.slotId === slot.slotId)?.candidates ?? [];
            return <Flex key={slot.slotId} direction="column" gap="2" py="2" style={{ borderBottom: "1px solid var(--gray-5)" }}>
              <Flex align="center" justify="between" gap="3" wrap="wrap">
                <Text size="2" weight="medium">{String(slot.slotIndex + 1).padStart(2, "0")} · {slot.name}</Text>
                {slot.lockedReason ? <Text size="1" color="gray">{slot.lockedReason}</Text> : <Select.Root value="" disabled={blocked}
                  onValueChange={value => setCandidates(slot.slotId, [...candidates, Number(value)])}>
                  <Select.Trigger placeholder="添加候补" aria-label={`为${slot.slotIndex + 1}号位添加候补`} />
                  <Select.Content position="popper">
                    {settings.rotationOptions.candidates.filter(c => !candidates.includes(c.servantId) && (!search || `${c.name} ${c.className} ${c.servantId}`.toLowerCase().includes(search.toLowerCase())))
                      .map(c => <Select.Item key={c.servantId} value={String(c.servantId)}>{c.name} · {c.className}{c.bondLevel != null ? ` · 绊${c.bondLevel}` : ""}{c.owned === true ? " · 已持有" : ""}</Select.Item>)}
                  </Select.Content>
                </Select.Root>}
              </Flex>
              {candidates.map((id, index) => <Flex key={id} align="center" gap="2" wrap="wrap">
                <Text size="2" style={{ flex: "1 1 140px" }}>{index + 1}. {settings.rotationOptions.candidates.find(c => c.servantId === id)?.name ?? `从者 ${id}`}</Text>
                <Button size="1" variant="ghost" aria-label={`上移${id}`} disabled={blocked || index === 0 || !!slot.lockedReason} onClick={() => { const next = [...candidates]; [next[index - 1], next[index]] = [next[index], next[index - 1]]; setCandidates(slot.slotId, next); }}><ArrowUpIcon /></Button>
                <Button size="1" variant="ghost" aria-label={`下移${id}`} disabled={blocked || index === candidates.length - 1 || !!slot.lockedReason} onClick={() => { const next = [...candidates]; [next[index], next[index + 1]] = [next[index + 1], next[index]]; setCandidates(slot.slotId, next); }}><ArrowDownIcon /></Button>
                <Button size="1" variant="ghost" color="gray" aria-label={`移除候补${id}`} disabled={blocked} onClick={() => setCandidates(slot.slotId, candidates.filter(c => c !== id))}><Cross2Icon /></Button>
              </Flex>)}
            </Flex>;
          })}
        </Flex>}
      </Box>
      {saving && <Text size="1" color="gray" role="status">保存设置…</Text>}
    </Flex>}
  </Box>;
}
