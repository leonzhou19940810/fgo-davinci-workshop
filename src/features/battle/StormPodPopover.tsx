import type { ProjectPatch } from "../projects/projectSaveQueue";
import { useEffect, useRef, useState } from "react";
import { Button, Flex, IconButton, Popover, Separator, Switch, Text, TextField } from "@radix-ui/themes";
import { Cross2Icon } from "@radix-ui/react-icons";
import stormPodIcon from "../../assets/storm-pod.png";
import { invoke } from "../../tauri";
import type { Project } from "../../types/project";
import type { BattleMaintenanceSettings } from "../../types/battleMaintenance";
import { AccountResourceSnapshot } from "./AccountResourceSnapshot";
import { useAccountResourceCounts, resourceQuantity } from "./useAccountResourceCounts";

interface Props {
  project: Project;
  disabled?: boolean;
  compact?: boolean;
  onUpdate: ProjectPatch;
  onSavingChange?: (saving: boolean) => void;
}
interface Draft { use: boolean; autoBuy: boolean; count: string; mana: string }
export function StormPodPopover(props: Props) {
  return <StormPodSettings key={props.project.id} {...props} />;
}
function StormPodSettings({ project, disabled = false, compact = false, onUpdate, onSavingChange }: Props) {
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [saved, setSaved] = useState<Draft | null>(null);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [reload, setReload] = useState(0);
  const savingRef = useRef(false);
  const resources = useAccountResourceCounts(`storm:${project.id}`, open);
  const dirty = draft != null && saved != null && (draft.use !== saved.use || draft.autoBuy !== saved.autoBuy || draft.count !== saved.count || draft.mana !== saved.mana);
  useEffect(() => {
    if (!open) return;
    let live = true;
    setLoading(true); setDraft(null); setSaved(null); setError("");
    void invoke<BattleMaintenanceSettings>("get_battle_maintenance_settings", { projectId: project.id }).then(value => {
      if (!live) return;
      const next = { use: project.useStormPod ?? false, autoBuy: value.restock.enabled, count: String(value.restock.maxPurchases), mana: String(value.restock.maxManaPrisms) };
      setSaved(next); setDraft(next);
    }).catch(reason => { if (live) setError(`读取设置失败：${String(reason)}`); })
      .finally(() => { if (live) setLoading(false); });
    return () => { live = false; };
    // An open editor owns only its transient draft; changing another project field must not reset typed budgets.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, project.id, reload]);

  async function closeAndSave() {
    if (savingRef.current) return;
    if (!dirty || !draft) { setOpen(false); return; }
    if (disabled) { setError("任务运行中，修改尚未保存"); return; }
    const budget = (value: string, previous: string | undefined) => {
      const parsed = Number(value);
      if (value.trim() && Number.isSafeInteger(parsed) && parsed > 0 && parsed <= 4294967295) return parsed;
      return !draft.autoBuy && previous != null ? Number(previous) : null;
    };
    const count = budget(draft.count, saved?.count), mana = budget(draft.mana, saved?.mana);
    if (count == null || mana == null) {
      setError("尚未保存：购买总量和魔力棱镜预算需为正整数"); return;
    }
    savingRef.current = true; setSaving(true); onSavingChange?.(true); setError("");
    try {
      await onUpdate(project.id, ["useStormPod", "stormPodRestock"], () => ({ useStormPod: draft.use,
        stormPodRestock: { enabled: draft.autoBuy, maxPurchases: count, maxManaPrisms: mana } }));
      setSaved(draft); setOpen(false);
    } catch (reason) { setError(`未保存：${String(reason)}`); }
    finally { savingRef.current = false; setSaving(false); onSavingChange?.(false); }
  }
  const blocked = disabled || loading || saving;
  const counts = resources.snapshot?.status === "available" ? resources.snapshot.counts : null;
  return <Popover.Root modal open={open} onOpenChange={next => {
    if (next) { if (!disabled) setOpen(true); }
    else void closeAndSave();
  }}>
    <Popover.Trigger>
      <button type="button" className={`formation-teapot storm-pod-trigger${compact ? " is-compact" : ""}`} aria-label="风暴罐设置" disabled={disabled}
        data-enabled={project.useStormPod ?? false}>
        {!compact && <span className="formation-teapot-caption">出击自动使用 · 购买设置</span>}
        <span className="formation-teapot-row"><img src={stormPodIcon} alt="" width="28" height="28" /><span>风暴罐</span>
          <span className="formation-teapot-state">{project.useStormPod ? "开" : "关"}</span></span>
      </button>
    </Popover.Trigger>
    <Popover.Content aria-label="风暴罐设置" side="top" align="end" sideOffset={8} collisionPadding={12}
      width="340px" maxWidth="calc(100vw - 24px)" maxHeight="var(--radix-popover-content-available-height)" className="storm-pod-popover">
      <Flex direction="column" gap="3">
        <Flex justify="between" align="center"><Text size="3" weight="bold">风暴罐</Text>
          <IconButton size="1" variant="ghost" color="gray" aria-label="关闭并保存风暴罐设置" disabled={saving} onClick={() => void closeAndSave()}><Cross2Icon /></IconButton></Flex>
        <Flex justify="between" gap="2" wrap="wrap"><Text size="2">持有 {resourceQuantity(counts?.stormPods)}</Text><Text size="2" color="gray">魔力棱镜 {resourceQuantity(counts?.manaPrisms)}</Text></Flex>
        <AccountResourceSnapshot {...resources} />
        <Separator size="4" />
        {loading && <Text size="2" color="gray">读取设置…</Text>}
        {draft && <>
          <Text as="label" size="2"><Flex justify="between" gap="3" align="center"><span>出击时使用风暴罐</span><Switch checked={draft.use} disabled={blocked} onCheckedChange={use => setDraft({ ...draft, use })} /></Flex></Text>
          <Text as="label" size="2"><Flex justify="between" gap="3" align="center"><span>不足时自动购买</span><Switch checked={draft.autoBuy} disabled={blocked} onCheckedChange={autoBuy => setDraft({ ...draft, autoBuy })} /></Flex></Text>
          {draft.autoBuy && <Flex direction="column" gap="2">
            <Text as="label" size="2"><Flex justify="between" align="center" gap="3"><span>本次最多购买（罐）</span><TextField.Root className="storm-pod-budget" aria-label="本次最多购买（罐）" type="number" min="1" max="4294967295" step="1" value={draft.count} disabled={blocked} onChange={event => setDraft({ ...draft, count: event.target.value })} /></Flex></Text>
            <Text as="label" size="2"><Flex justify="between" align="center" gap="3"><span>魔力棱镜预算</span><TextField.Root className="storm-pod-budget" aria-label="魔力棱镜预算" type="number" min="1" max="4294967295" step="1" value={draft.mana} disabled={blocked} onChange={event => setDraft({ ...draft, mana: event.target.value })} /></Flex></Text>
            <Text size="1" color="gray">整次任务累计预算；分批补购，持有不超过 9 罐。</Text>
          </Flex>}
          <Text size="1" color="gray">使用与购买分别设置；不改变关卡必需的入场消耗。</Text>
        </>}
        {error && <Text size="1" color="red" role="alert">{error}</Text>}
        {!draft && error && <Button size="1" variant="soft" disabled={loading} onClick={() => setReload(value => value + 1)}>重试读取设置</Button>}
        {draft && <Flex justify="between" align="center" gap="2">
          <Text size="1" color="gray" role="status">{saving ? "保存中…" : dirty ? "修改未保存 · 关闭时保存" : "设置已保存"}</Text>
          {dirty && <Flex gap="2"><Button size="1" variant="ghost" color="gray" disabled={saving} onClick={() => { setDraft(saved); setOpen(false); setError(""); }}>放弃修改</Button>
            <Button size="1" variant="soft" disabled={blocked} onClick={() => void closeAndSave()}>{error ? "重试保存" : "完成"}</Button></Flex>}
        </Flex>}
      </Flex>
    </Popover.Content>
  </Popover.Root>;
}
