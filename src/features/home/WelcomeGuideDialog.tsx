import { useEffect, useState } from "react";
import { CalendarIcon, DesktopIcon, LayersIcon, UpdateIcon } from "@radix-ui/react-icons";
import { Button, Card, Dialog, Flex, Grid, Text } from "@radix-ui/themes";
import { forkAttribution } from "../../config/forkAttribution";
import { invoke, openExternalUrl } from "../../tauri";
import type { CnActiveWorkflows } from "../../types/activeWorkflows";
import { isAutomationTerminal, type AutomationStatusPayload } from "../../types/automation";
import type { LotteryDrawStatus } from "../../types/lotteryDraw";
import type { Server } from "../../types/server";
import { formatInvokeError } from "../../utils/formatInvokeError";

const modules = [
  {
    icon: DesktopIcon,
    title: "环境与多开连接",
    body: "在底部状态栏选择模拟器或真机，确认「游戏已连接」。多开时，为每个账号选择对应的设备。",
  },
  {
    icon: LayersIcon,
    title: "关卡与养成",
    body: "国服「推图」可以推进主线、清自由关首通和主线物语，体力不足时可按队伍设置吃苹果。运行强化、幕间或戴冠战前，先核对队伍与消耗。",
  },
  {
    icon: UpdateIcon,
    title: "迦勒底同步与羁绊计算",
    body: "在「迦勒底同步」按提示抓包同步账号数据，之后就能离线计算羁绊，规划队伍。",
  },
  {
    icon: CalendarIcon,
    title: "任务调度与自动更新提醒",
    body: "用国服「自动排程」安排任务顺序和时间。在基础设置中开启 GitHub 更新提醒，发现新版后再决定是否安装。",
  },
];

async function automationIdle(server: Server) {
  const [runners, lottery, workflows] = await Promise.all([
    Promise.all([
      "get_automation_status",
      "get_enhancement_automation_status",
      "get_craft_essence_enhancement_automation_status",
      "get_friend_point_summon_automation_status",
    ].map(command => invoke<AutomationStatusPayload>(command))),
    invoke<LotteryDrawStatus>("get_lottery_draw_status"),
    server === "CN" ? invoke<CnActiveWorkflows>("get_cn_active_workflows", { includeDismissed: true }) : null,
  ]);
  const { chapterClear, scheduler, ember, bond, maintenance } = workflows ?? {};
  return runners.every(isAutomationTerminal)
    && ["idle", "stopped", "error"].includes(lottery.status)
    && (!chapterClear || ["completed", "stopped"].includes(chapterClear.stage))
    && (!scheduler || scheduler.phase === "stopped")
    && (!ember || ["completed", "failed", "stopped"].includes(ember.stage))
    && (!bond || ["finished", "cancelled"].includes(bond.phase))
    && (!maintenance || ["finished", "cancelled"].includes(maintenance.phase));
}

export function StartupWelcomeGuide({ ready, server }: { ready: boolean; server: Server | null }) {
  const [phase, setPhase] = useState<"pending" | "open" | "done">("pending");
  useEffect(() => {
    if (!ready || !server || phase !== "pending") return;
    let cancelled = false;
    async function check(currentServer: Server) {
      const dismissed = await invoke<boolean>("get_welcome_guide_dismissed");
      if (cancelled) return;
      const show = dismissed === false && await automationIdle(currentServer);
      if (!cancelled) setPhase(show ? "open" : "done");
    }
    void check(server).catch(error => {
      if (!cancelled) console.warn("未能确认新手引导的启动条件", error);
    });
    return () => { cancelled = true; };
  }, [ready, server, phase]);

  return phase === "open" && ready ? <WelcomeGuideDialog onClose={() => setPhase("done")} /> : null;
}

export function GuideLinks({ compact = false }: { compact?: boolean }) {
  const [error, setError] = useState<string | null>(null);
  function open(url: string) {
    setError(null);
    void openExternalUrl(url).catch(reason => setError(`无法打开教程，请重试。${formatInvokeError(reason)}`));
  }
  return (
    <Flex wrap="wrap" align="center" gap="2" justify={compact ? "end" : "start"}>
      <Button size={compact ? "1" : "2"} variant="soft" onClick={() => open(forkAttribution.forkGuideUrl)}>
        {compact ? "图文指南 ↗" : "打开完整图文指南 ↗"}
      </Button>
      <Button size={compact ? "1" : "2"} variant="soft" onClick={() => open(forkAttribution.forkTutorialVideoUrl)}>
        {compact ? "视频教程 ↗" : "观看 B 站视频教程 ↗"}
      </Button>
      {error && <Text size="1" color="red" role="alert">{error}</Text>}
    </Flex>
  );
}

export function WelcomeGuideDialog({ onClose }: { onClose: () => void }) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function dismiss() {
    setSaving(true);
    setError(null);
    try {
      const saved = await invoke<boolean>("set_welcome_guide_dismissed", { value: true });
      if (saved !== true) throw new Error("设置未生效");
      onClose();
    } catch (reason) {
      setError(`未能保存「不再弹出」，请重试或选择「稍后再看」。${formatInvokeError(reason)}`);
      setSaving(false);
    }
  }

  return (
    <Dialog.Root open onOpenChange={open => { if (!open && !saving) onClose(); }}>
      <Dialog.Content maxWidth="640px" size="3">
        <Dialog.Title>欢迎使用{forkAttribution.forkDisplayName}</Dialog.Title>
        <Dialog.Description size="2" color="gray" mb="4">
          先连接游戏，再选择想完成的任务。随时可以在「基础设置」里重新打开这份指南。
        </Dialog.Description>
        <Grid columns={{ initial: "1", xs: "2" }} gap="3" mb="4">
          {modules.map(({ icon: Icon, title, body }) => (
            <Card key={title} variant="surface" size="2">
              <Flex gap="2" align="center" mb="2">
                <Icon color="var(--accent-11)" width="16" height="16" />
                <Text weight="bold" size="2">{title}</Text>
              </Flex>
              <Text as="p" size="2" color="gray">{body}</Text>
            </Card>
          ))}
        </Grid>
        <GuideLinks />
        {error && <Text as="p" role="alert" size="2" color="red" mt="3">{error}</Text>}
        <Flex justify="end" align="center" gap="3" mt="5" wrap="wrap">
          <Button variant="soft" color="gray" disabled={saving} onClick={onClose}>稍后再看</Button>
          <Button loading={saving} onClick={() => void dismiss()}>我知道了，不再弹出</Button>
        </Flex>
      </Dialog.Content>
    </Dialog.Root>
  );
}
