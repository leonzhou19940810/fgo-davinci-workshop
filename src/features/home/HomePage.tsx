import { useEffect, useRef, useState } from "react";
import { Avatar, Button, Dialog, Flex, IconButton, Text } from "@radix-ui/themes";
import { ArrowLeftIcon } from "@radix-ui/react-icons";
import { InlineError } from "../../components/common/InlineError";
import { convertFileSrc } from "../../tauri";
import { formatInvokeError } from "../../utils/formatInvokeError";
import { masterFacePath, masterFigurePath, type MysticCode } from "../../types/mysticCode";
import type { MysticCodeGender } from "../../types/appUiSettings";
import { EmberPlanDialog } from "../quests/EmberPlanDialog";
import type { ChaldeaAccountSnapshot } from "../../types/chaldeaAccount";
import type { EmberContinuationDraft } from "../../types/emberWorkflow";
import { TaskCard } from "./TaskCard";

interface HomePageProps {
  mysticCodes: MysticCode[];
  figureId: number;
  gender: MysticCodeGender;
  showSummon: boolean;
  showEnhancement: boolean;
  showRankUpQuest: boolean;
  onSelectFigure: (id: number) => Promise<void>;
  onOpenTeam: () => void;
  onOpenSummon: () => void;
  onOpenPacketCapture: () => void;
  onOpenLotteryDraw: () => void;
  onOpenCraftEssenceEnhancement: () => void;
  onOpenRankUpQuest: () => void;
  onNavigateBond?: () => Promise<void>;
  onNavigateEnhancement?: () => Promise<void>;
  onContinueEmber?: (draft: EmberContinuationDraft, questClass: string) => void;
  onOpenEmberQuests?: (questClass: string) => void;
  onOpenQuestGuide?: () => void;
  onOpenScheduler?: () => void;
  onOpenInterlude?: () => void;
  onOpenChaldea?: () => void;
  accountSnapshot?: ChaldeaAccountSnapshot | null;
}

interface MenuCardEntry {
  key: string;
  appearance: "battle" | "summon" | "enhance";
  caption: string;
  title: string;
  description: string;
  disabled?: boolean;
  onClick: () => void;
}

function renderNumberedCards(entries: MenuCardEntry[]) {
  return entries.map((entry, index) => (
    <TaskCard
      key={entry.key}
      appearance={entry.appearance}
      number={String(index + 1).padStart(2, "0")}
      caption={entry.caption}
      title={entry.title}
      description={entry.description}
      disabled={entry.disabled}
      onClick={entry.onClick}
    />
  ));
}

export function HomePage({
  mysticCodes,
  figureId,
  gender,
  showSummon,
  showEnhancement,
  showRankUpQuest,
  onSelectFigure,
  onOpenTeam,
  onOpenSummon,
  onOpenPacketCapture,
  onOpenLotteryDraw,
  onOpenCraftEssenceEnhancement,
  onOpenRankUpQuest,
  onNavigateBond,
  onNavigateEnhancement,
  onOpenEmberQuests,
  onContinueEmber,
  onOpenQuestGuide,
  onOpenScheduler,
  onOpenInterlude,
  onOpenChaldea,
  accountSnapshot = null,
}: HomePageProps) {
  const [menu, setMenu] = useState<"home" | "battle" | "growth" | "tools">("home");
  const menuTitle = { home: "选择任务", battle: "战斗", growth: "养成与强化", tools: "工具" }[menu];
  const [emberPlanOpen, setEmberPlanOpen] = useState(false);
  const [navigating, setNavigating] = useState(false);
  const [navigationError, setNavigationError] = useState(false);
  const [navigationMessage, setNavigationMessage] = useState("");
  const [pickerOpen, setPickerOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [figureClip, setFigureClip] = useState<string>();
  const figurePixels = useRef<ImageData | null>(null);
  const selected = mysticCodes.find((code) => code.id === figureId);
  const imagePath = selected ? masterFigurePath(selected, gender) : null;
  const available = mysticCodes.filter((code) => code.masterFigureFemalePath && code.masterFigureMalePath);

  const hasGrowthSubmenu = Boolean(onNavigateEnhancement || onOpenEmberQuests || onNavigateBond);

  async function navigate(action: () => Promise<void>, message: string) {
    setNavigating(true);
    setNavigationError(false);
    setNavigationMessage("正在打开游戏菜单…");
    try {
      await action();
      setNavigationMessage(message);
    } catch (error) {
      setNavigationError(true);
      setNavigationMessage(formatInvokeError(error));
    } finally {
      setNavigating(false);
    }
  }

  useEffect(() => {
    figurePixels.current = null;
    setFigureClip(undefined);
  }, [imagePath]);

  // 缓存立绘透明像素，用于将右键更换区域限制在人物轮廓内。
  const rememberFigurePixels = (image: HTMLImageElement) => {
    figurePixels.current = null;
    try {
      const canvas = document.createElement("canvas");
      canvas.width = image.naturalWidth;
      canvas.height = image.naturalHeight;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      if (!context) return;
      context.drawImage(image, 0, 0);
      const pixels = context.getImageData(0, 0, canvas.width, canvas.height);
      figurePixels.current = pixels;
      let left = pixels.width;
      let top = pixels.height;
      let right = -1;
      let bottom = -1;
      for (let y = 0; y < pixels.height; y += 1) {
        for (let x = 0; x < pixels.width; x += 1) {
          if (pixels.data[(y * pixels.width + x) * 4 + 3] < 16) continue;
          left = Math.min(left, x);
          top = Math.min(top, y);
          right = Math.max(right, x);
          bottom = Math.max(bottom, y);
        }
      }
      if (right >= left) {
        setFigureClip(`inset(${top / pixels.height * 100}% ${(pixels.width - right - 1) / pixels.width * 100}% ${(pixels.height - bottom - 1) / pixels.height * 100}% ${left / pixels.width * 100}%)`);
      }
    } catch {
      // Some asset protocols do not allow reading image pixels; the image bounds remain usable.
    }
  };

  const openFigurePicker = (event: React.MouseEvent<HTMLImageElement>) => {
    const pixels = figurePixels.current;
    if (pixels) {
      const bounds = event.currentTarget.getBoundingClientRect();
      if (bounds.width > 0 && bounds.height > 0) {
        const x = Math.floor((event.clientX - bounds.left) * pixels.width / bounds.width);
        const y = Math.floor((event.clientY - bounds.top) * pixels.height / bounds.height);
        if (x < 0 || y < 0 || x >= pixels.width || y >= pixels.height) return;
        if (pixels.data[(y * pixels.width + x) * 4 + 3] < 16) return;
      }
    }
    event.preventDefault();
    setPickerOpen(true);
  };

  const chooseFigure = async (id: number) => {
    setSaving(true);
    setSaveError(null);
    try {
      await onSelectFigure(id);
      setPickerOpen(false);
    } catch (error) {
      setSaveError(`保存立绘失败：${formatInvokeError(error)}`);
    } finally {
      setSaving(false);
    }
  };

  const homeCards: MenuCardEntry[] = [
    {
      key: "battle",
      appearance: "battle",
      caption: "BATTLE",
      title: "战斗",
      description: onOpenScheduler ? "编队出击、自动调度台与国服关卡资料" : onOpenQuestGuide ? "编队出击、强化任务、幕间与关卡资料" : "编队、开始与强化任务",
      onClick: () => setMenu("battle"),
    },
    ...(showEnhancement || hasGrowthSubmenu
      ? [{
          key: "growth",
          appearance: "enhance" as const,
          caption: hasGrowthSubmenu ? "GROWTH" : "ENHANCE",
          title: hasGrowthSubmenu ? "养成与强化" : "强化",
          description: hasGrowthSubmenu ? "礼装强化、种火规划与梦火开放" : "概念礼装强化",
          onClick: () => (hasGrowthSubmenu ? setMenu("growth") : onOpenCraftEssenceEnhancement()),
        }]
      : []),
    ...(onOpenChaldea
      ? [{
          key: "chaldea",
          appearance: "summon" as const,
          caption: "CHALDEA",
          title: "迦勒底数据",
          description: "同步本地账号、从者礼装与道具账本",
          onClick: onOpenChaldea,
        }]
      : []),
    {
      key: "tools",
      appearance: "summon",
      caption: "TOOLS",
      title: "工具",
      description: "友情点召唤、数据抓取与无限池",
      onClick: () => setMenu("tools"),
    },
  ];

  const battleCards: MenuCardEntry[] = [
    {
      key: "team",
      appearance: "battle",
      caption: "PARTY",
      title: "编队/开始",
      description: "选择队伍并开始战斗",
      onClick: onOpenTeam,
    },
    ...(onOpenScheduler
      ? [{
          key: "scheduler",
          appearance: "battle" as const,
          caption: "SCHEDULER",
          title: "自动调度台",
          description: "Alas 式排程：自动监测 AP/风暴罐、休眠回体与 0 AP 清理",
          onClick: onOpenScheduler,
        }]
      : []),
    ...(onOpenQuestGuide
      ? [{
          key: "questGuide",
          appearance: "summon" as const,
          caption: "QUEST GUIDE",
          title: "国服关卡资料",
          description: "查询掉落效率、地图选关与 0 AP 首通清理",
          onClick: onOpenQuestGuide,
        }]
      : []),
    ...(showRankUpQuest
      ? [{
          key: "rankUp",
          appearance: "enhance" as const,
          caption: "RANK UP",
          title: "强化任务",
          description: "进入强化任务",
          onClick: onOpenRankUpQuest,
        }]
      : []),
    ...(onOpenInterlude
      ? [{
          key: "interlude",
          appearance: "enhance" as const,
          caption: "INTERLUDE",
          title: "幕间物语",
          description: "完成幕间物语关卡",
          onClick: onOpenInterlude,
        }]
      : []),
  ];

  const growthCards: MenuCardEntry[] = [
    ...(showEnhancement
      ? [{
          key: "ceEnhance",
          appearance: "enhance" as const,
          caption: "CRAFT ESSENCE",
          title: "礼装强化",
          description: "概念礼装强化与满破",
          onClick: onOpenCraftEssenceEnhancement,
        }]
      : []),
    ...(onOpenEmberQuests
      ? [{
          key: "emberPlan",
          appearance: "enhance" as const,
          caption: "EMBER PLAN",
          title: "种火规划",
          description: "计算经验缺口、库存规划与补刷强化",
          onClick: () => setEmberPlanOpen(true),
        }]
      : []),
    ...(onNavigateEnhancement
      ? [{
          key: "servantEnhance",
          appearance: "summon" as const,
          caption: "SERVANT",
          title: "前往从者强化",
          description: "自动导航至游戏内从者强化界面",
          disabled: navigating,
          onClick: () => void navigate(onNavigateEnhancement, "已到达游戏内从者强化页"),
        }]
      : []),
    ...(onNavigateBond
      ? [{
          key: "bondLimit",
          appearance: "summon" as const,
          caption: "BOND LIMIT",
          title: "梦火",
          description: "自动导航至牵绊等级上限开放页",
          disabled: navigating,
          onClick: () => void navigate(onNavigateBond, "已到达牵绊等级上限开放的从者选择页"),
        }]
      : []),
  ];

  const toolsCards: MenuCardEntry[] = [
    ...(showSummon
      ? [{
          key: "summon",
          appearance: "summon" as const,
          caption: "SUMMON",
          title: "友情点召唤",
          description: "批量消耗友情点",
          onClick: onOpenSummon,
        }]
      : []),
    {
      key: "capture",
      appearance: "battle",
      caption: "CAPTURE",
      title: "数据抓取",
      description: "获取游戏响应",
      onClick: onOpenPacketCapture,
    },
    {
      key: "lottery",
      appearance: "enhance",
      caption: "LOTTERY",
      title: "奖池抽取",
      description: "连续点击无限池生成按钮",
      onClick: onOpenLotteryDraw,
    },
  ];

  const activeCards = {
    home: homeCards,
    battle: battleCards,
    growth: growthCards,
    tools: toolsCards,
  }[menu];

  return (
    <main className="home-page">
      <div className="home-panel">
        <div className="home-figure-area">
          <div className="home-figure-trigger">
            {imagePath ? (
              <img
                src={convertFileSrc(imagePath)}
                crossOrigin="anonymous"
                alt={selected?.name ?? "御主立绘"}
                title="右键更换御主立绘"
                tabIndex={0}
                style={figureClip ? { clipPath: figureClip } : undefined}
                onLoad={(event) => rememberFigurePixels(event.currentTarget)}
                onContextMenu={openFigurePicker}
                onKeyDown={(event) => {
                  if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) {
                    event.preventDefault();
                    setPickerOpen(true);
                  }
                }}
              />
            ) : (
              <span
                className="home-figure-placeholder"
                title="右键更换御主立绘"
                onContextMenu={(event) => {
                  event.preventDefault();
                  setPickerOpen(true);
                }}
              >未找到御主立绘，请更新资源包</span>
            )}
          </div>
        </div>

        <nav className="home-actions" aria-label={menu === "home" ? "主页菜单" : `${menuTitle}菜单`}>
          <div className="home-menu-heading">
            <span className="home-menu-kicker">MASH</span>
            <div className="home-menu-title-row">
              {menu !== "home" && (
                <IconButton
                  className="home-menu-back"
                  variant="ghost"
                  color="gray"
                  aria-label="返回"
                  onClick={() => setMenu("home")}
                >
                  <ArrowLeftIcon />
                </IconButton>
              )}
              <h1>{menuTitle}</h1>
            </div>
          </div>
          {renderNumberedCards(activeCards)}
          {menu === "growth" && navigationMessage && (
            navigationError
              ? <InlineError message={navigationMessage} />
              : <Text as="div" className="task-status" size="2" role="status">{navigationMessage}</Text>
          )}
        </nav>
      </div>

      {onOpenEmberQuests && (
        <EmberPlanDialog
          open={emberPlanOpen}
          onOpenChange={setEmberPlanOpen}
          hideTrigger
          onFind={onOpenEmberQuests}
          onContinue={onContinueEmber}
          accountSnapshot={accountSnapshot}
          onOpenChaldea={onOpenChaldea}
        />
      )}

      <Dialog.Root open={pickerOpen} onOpenChange={setPickerOpen}>
        <Dialog.Content className="home-figure-dialog">
          <Dialog.Title>更换御主立绘</Dialog.Title>
          <Dialog.Description size="2" color="gray">只更换主页立绘，不影响队伍的御主礼装。</Dialog.Description>
          {available.length === 0 ? (
            <Text size="2" color="gray">未找到可用立绘，请更新资源包。</Text>
          ) : (
            <div className="home-figure-options">
              {available.map((code) => {
                const face = masterFacePath(code, gender);
                return (
                  <button
                    type="button"
                    key={code.id}
                    className="home-figure-option"
                    aria-pressed={code.id === figureId}
                    disabled={saving}
                    onClick={() => void chooseFigure(code.id)}
                  >
                    <Avatar src={face ? convertFileSrc(face) : undefined} fallback={code.name.slice(0, 1)} size="5" radius="small" />
                    <span>{code.name}</span>
                  </button>
                );
              })}
            </div>
          )}
          <InlineError message={saveError} />
          <Flex justify="end" mt="4">
            <Dialog.Close>
              <Button variant="soft" color="gray" disabled={saving}>关闭</Button>
            </Dialog.Close>
          </Flex>
        </Dialog.Content>
      </Dialog.Root>
    </main>
  );
}
