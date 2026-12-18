import { useEffect, useRef, useState, type ReactNode } from "react";
import { AlertDialog, Button, Flex, IconButton, Text } from "@radix-ui/themes";
import { ChevronLeftIcon, ChevronRightIcon, CopyIcon, PlusIcon, TrashIcon } from "@radix-ui/react-icons";
import { SectionRailIcon } from "../../components/common/SectionRailIcon";
import { TurnHelpTooltip } from "../../components/common/TurnHelpTooltip";

export type CommandStep = "basic" | "prep" | "enemy" | "control" | "attack";
const STEPS = [
  { id: "basic", label: "基础配置", english: "BASIC SETTINGS", description: "配置冠位从者与战斗启动条件。" },
  { id: "prep", label: "准备阶段", english: "PREPARATION", description: "配置从者在本阶段需要释放的技能。" },
  { id: "enemy", label: "敌方目标", english: "TARGET", description: "选择本回合需要锁定的敌方目标。" },
  { id: "control", label: "控制行动", english: "CONTROL ACTIONS", description: "配置战斗启动时需要执行的控制行动。" },
  { id: "attack", label: "攻击阶段", english: "ATTACK", description: "配置本回合的指令卡与出卡策略。" },
] as const;

export interface CommandTimelineScene {
  id: string;
  turns: { id: string; summary: string[] }[];
}

interface CommandWorkspaceProps {
  quickMode?: boolean;
  onQuickModeChange?: (quick: boolean) => void;
  timeline?: CommandTimelineScene[];
  onSelectTurn?: (wave: number, turn: number) => void;
  onCopyTurn?: () => void;
  wave: number; waveCount: number; turn: number; turns: { id: string }[];
  fixedPreparation?: boolean;
  step: CommandStep; advanced?: boolean; busy?: boolean;
  onStep: (step: CommandStep) => void; onWave?: (wave: number) => void; onTurn: (turn: number) => void;
  onAddWave?: () => void; onDeleteWave?: () => void; onAddTurn: () => void; onDeleteTurn: () => void;
  configuredWave?: boolean; configuredTurn?: boolean; error?: string | null; children: ReactNode;
}

export function CommandWorkspace({ quickMode = false, onQuickModeChange, timeline = [], onSelectTurn, onCopyTurn, fixedPreparation = false, wave, waveCount, turn, turns, step, advanced = false, busy = false, onStep, onWave, onTurn, onAddWave, onDeleteWave, onAddTurn, onDeleteTurn, configuredWave = false, configuredTurn = false, error, children }: CommandWorkspaceProps) {
  const [deleting, setDeleting] = useState<"wave" | "turn" | null>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const timelineScroll = useRef<HTMLDivElement>(null);
  const visibleSteps = STEPS.filter(item =>
    item.id === "basic" || item.id === "control" ? advanced && turn === 0 : true)
    .map((item, index) => ({ ...item, number: String(index + 1).padStart(2, "0") }));
  const phase = visibleSteps.find(item => item.id === step)!;
  const turnLabel = `TURN ${String(turn + 1).padStart(2, "0")}`;
  const phaseLocation = advanced ? turnLabel : `WAVE ${String(wave + 1).padStart(2, "0")} / ${turnLabel}`;
  useEffect(() => { if (scroll.current) scroll.current.scrollTop = 0; }, [wave, turn, step, quickMode]);
  useEffect(() => {
    if (quickMode) timelineScroll.current?.querySelector('[aria-pressed="true"]')?.scrollIntoView({ block: "nearest" });
  }, [wave, turn, quickMode]);
  const remove = (kind: "wave" | "turn") => {
    if (kind === "wave" ? configuredWave : configuredTurn) setDeleting(kind);
    else (kind === "wave" ? onDeleteWave : onDeleteTurn)?.();
  };
  return <div className={`command-workspace${advanced ? " is-grand" : ""}${quickMode ? " is-quick" : fixedPreparation ? " has-simple-preparation" : ""}`}>
    {quickMode ? <aside className="command-timeline" aria-label="战斗时间线">
      <div className="command-timeline-heading"><span>战斗时间线</span>{!advanced && onAddWave && <Button size="1" variant="ghost" disabled={busy} onClick={onAddWave}><PlusIcon />添加一面</Button>}</div>
      <div className="command-timeline-scroll" ref={timelineScroll}>
        {timeline.map((scene, sceneIndex) => <section className="command-timeline-wave" key={scene.id} aria-label={advanced ? "冠位战回合" : `第 ${sceneIndex + 1} 面`}>
          <div className="command-timeline-wave-title"><span>{advanced ? "冠位战" : `第 ${sceneIndex + 1} 面`}</span><small>{advanced ? "TURN" : `WAVE ${String(sceneIndex + 1).padStart(2, "0")}`}</small></div>
          {scene.turns.map((item, turnIndex) => <button type="button" key={item.id} className="command-timeline-turn" aria-label={`${advanced ? "冠位战" : `第 ${sceneIndex + 1} 面`} · ${turnIndex + 1}T`} aria-pressed={wave === sceneIndex && turn === turnIndex} disabled={busy} onClick={() => onSelectTurn?.(sceneIndex, turnIndex)}>
            <span className="command-timeline-turn-label"><b>{turnIndex + 1}T</b><small>{advanced ? "战斗回合" : "本面回合"}</small></span>
            {item.summary.length ? <ol>{item.summary.map((line, index) => <li key={index} title={line}>{line}</li>)}</ol> : <span className="command-timeline-empty">待配置</span>}
          </button>)}
        </section>)}
      </div>
      <div className="command-timeline-actions">
        {!advanced && waveCount === 1 && turns.length >= 2 && <Text size="1" color="gray" role="note">
          当前 {turns.length} 个回合都在「第 1 面」内（用于同一面打多回合）；若清完第 1 面进入第 2/3 面，请点「添加下一面」配置后续面。
        </Text>}
        {!advanced && onAddWave && <Button size="1" variant="soft" disabled={busy} onClick={onAddWave}><PlusIcon />添加下一面</Button>}
        <Button size="1" variant="soft" disabled={busy} onClick={onAddTurn}><PlusIcon />本面加一回合</Button>
        {onCopyTurn && <Button size="1" variant="ghost" disabled={busy} onClick={onCopyTurn} title="完整复制到当前面末尾"><CopyIcon />复制当前回合</Button>}
        <div><IconButton size="1" variant="ghost" color="gray" aria-label="删除当前回合" disabled={busy || turns.length <= 1} onClick={() => remove("turn")}><TrashIcon /></IconButton><small>删除当前回合</small>
          {!advanced && onDeleteWave && <IconButton size="1" variant="ghost" color="gray" aria-label="删除当前面" disabled={busy || waveCount <= 1} onClick={() => remove("wave")}><TrashIcon /></IconButton>}
          {!advanced && onDeleteWave && <small>整面</small>}
        </div>
      </div>
    </aside> : <aside className="command-sidebar" aria-label="指令导航">
      {!advanced && <>
        <div className="command-rail-label"><SectionRailIcon /><span>WAVE</span>{onDeleteWave && <IconButton variant="ghost" color="gray" aria-label="删除当前 Battle" disabled={busy || waveCount <= 1} onClick={() => remove("wave")}><TrashIcon /></IconButton>}</div>
        <div className="command-scene-controls" role="group" aria-label={`第 ${wave + 1}/${waveCount} 面`}><strong>{String(wave + 1).padStart(2, "0")}</strong><span>/ {String(waveCount).padStart(2, "0")}</span>
          <IconButton variant="ghost" color="gray" aria-label="上一场战斗" disabled={busy || wave === 0} onClick={() => onWave?.(wave - 1)}><ChevronLeftIcon /></IconButton>
          <IconButton variant="ghost" color="gray" aria-label="下一场战斗" disabled={busy || wave + 1 === waveCount} onClick={() => onWave?.(wave + 1)}><ChevronRightIcon /></IconButton>
          {onAddWave && <IconButton variant="ghost" aria-label="添加 Battle" disabled={busy} onClick={onAddWave}><PlusIcon /></IconButton>}
        </div>
      </>}
      <div className="command-rail-label"><SectionRailIcon /><span>TURN</span><TurnHelpTooltip advanced={advanced} /><IconButton variant="ghost" color="gray" aria-label="删除当前 Turn" disabled={busy || turns.length <= 1} onClick={() => remove("turn")}><TrashIcon /></IconButton></div>
      <div className="command-scene-controls command-turn-controls" role="group" aria-label={`第 ${turn + 1}/${turns.length} 回合`}>
        <strong>{String(turn + 1).padStart(2, "0")}</strong><span>/ {String(turns.length).padStart(2, "0")}</span>
        <IconButton variant="ghost" color="gray" aria-label="上一回合" disabled={busy || turn === 0} onClick={() => onTurn(turn - 1)}><ChevronLeftIcon /></IconButton>
        <IconButton variant="ghost" color="gray" aria-label="下一回合" disabled={busy || turn + 1 >= turns.length} onClick={() => onTurn(turn + 1)}><ChevronRightIcon /></IconButton>
        <IconButton variant="ghost" aria-label="添加 Turn" disabled={busy} onClick={onAddTurn}><PlusIcon /></IconButton>
      </div>
      <div className="command-rail-label"><SectionRailIcon /><span>STEPS</span></div>
      <nav className="command-step-list">{visibleSteps.map(item => <button type="button" key={item.id} aria-pressed={step === item.id} disabled={busy} onClick={() => onStep(item.id)}><span className="command-step-node"><span>{item.number}</span></span><span className="command-step-copy"><b>{item.label}</b><small>{item.english}</small></span></button>)}</nav>
    </aside>}
    <section className="command-content">
      {onQuickModeChange && <div className="command-view-toolbar"><span>{quickMode ? `${advanced ? "冠位战" : `第 ${wave + 1} 面`} · ${turn + 1}T` : "详细编辑"}</span><div role="group" aria-label="指令编辑方式"><Button size="1" variant={quickMode ? "soft" : "ghost"} aria-pressed={quickMode} disabled={busy} onClick={() => onQuickModeChange(true)}>快捷编排</Button><Button size="1" variant={quickMode ? "ghost" : "soft"} aria-pressed={!quickMode} disabled={busy} onClick={() => onQuickModeChange(false)}>详细编辑</Button></div></div>}
      {!quickMode && <div className="command-phase-header" data-step={step}><small>{phaseLocation}</small><div><strong>{phase.number}</strong><span className="command-phase-title"><h2>{phase.label}</h2><small>{phase.english}</small></span><p>{phase.description}</p></div></div>}
      {error && <div role="alert" className="command-error">{error}</div>}
      <div className="command-scroll-region" ref={scroll}><fieldset className="command-edit-surface" disabled={busy}>{children}</fieldset></div>
    </section>
    <AlertDialog.Root open={deleting != null} onOpenChange={open => { if (!open) setDeleting(null); }}><AlertDialog.Content maxWidth="440px"><AlertDialog.Title>删除当前{deleting === "wave" ? "面" : "回合"}？</AlertDialog.Title><AlertDialog.Description>该场景已有配置。删除后后续回合将按新顺序显示。</AlertDialog.Description><Flex justify="end" gap="3" mt="4"><AlertDialog.Cancel><Button variant="soft" color="gray">取消</Button></AlertDialog.Cancel><AlertDialog.Action><Button color="red" disabled={busy} onClick={() => { (deleting === "wave" ? onDeleteWave : onDeleteTurn)?.(); setDeleting(null); }}>确认删除</Button></AlertDialog.Action></Flex></AlertDialog.Content></AlertDialog.Root>
  </div>;
}
