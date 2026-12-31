import { preview } from "./bondCalculator";
import { dismissibleItems, type CnActiveWorkflows, type DismissWorkflowDockItem } from "../types/activeWorkflows";
import type { ServantFeed } from "../types/servantFeed";
import type { ChaldeaWorkspace } from "../types/chaldeaAccount";
import type { YearReviewResult } from "../types/yearReview";
import type { EnhancementChoices } from "../types/emberWorkflow";
import type { SchedulerPolicyPatch, SchedulerState, SchedulerTaskConfig, SchedulerTaskPatch } from "../types/scheduler";
import type { InvokeArgs } from "./shared";
import { clone } from "./shared";
import { devState } from "./state";

const devActivityQuests = [
  { questId: 700, title: "冠位钻研战Ⅰ", war: "冠位戴冠战\n魔术师", kind: "grand", ap: 20, stormPods: 0 },
  { questId: 701, title: "冠位钻研战Ⅱ", war: "冠位戴冠战\n骑兵", kind: "grand", ap: 40, stormPods: 1 },
];

const devFreeQuests = [
  { questId: 93000007, title: "熊熊燃烧的森林", war: "特异点F", spot: "未确认坐标Ｘ－Ｇ", kind: "free", ap: 15, stormPods: 0 },
  { questId: 93000108, title: "艺术之都", war: "第一特异点", spot: "巴黎", kind: "free", ap: 13, stormPods: 0 },
  { questId: 93000514, title: "风之城", war: "第五特异点", spot: "芝加哥", kind: "free", ap: 21, stormPods: 0 },
];

function searchDevFreeQuests(query: string) {
  const term = query.trim().toLowerCase();
  const matches = devFreeQuests.filter((q) => [q.title, q.war, q.spot, String(q.questId)].some((text) => text.toLowerCase().includes(term)));
  return { total: matches.length, podQuests: term.includes("白纸化") ? 19 : 0, quests: clone(matches.slice(0, 40)) };
}

const devNow = Math.floor(Date.now() / 1000);
const devSchedulerDefaults: SchedulerState = {
  stateRevision: 0,
  phase: "sleeping",
  activeTaskId: null,
  nextWakeAt: devNow + 18 * 60,
  message: "白纸化风暴罐已清空，自然体 36/149，按 5 分钟/点休眠等待回体（期间可清理 0 AP 自由关）",
  consecutiveGlobalFailures: 0,
  policy: {
    allowApRecovery: false,
    allowTeapot: false,
    allowCommandSpellRevive: false,
    maxConsecutiveTaskFailures: 3,
    maxConsecutiveGlobalFailures: 3,
    webhookUrl: null,
  },
  hud: {
    capturedAt: devNow - 120,
    onTerminal: true,
    apCurrent: 149,
    apMax: 149,
    stormPods: 3,
    stormPodsMax: 9,
    masterLevel: 186,
    masterLevelCap: 190,
    estimatedApFullAt: devNow,
    evidence: "终端 HUD：AP 149/149 · 风暴罐 3/9 · 等级 186/190",
  },
  tasks: [
    {
      id: "terminal_hud_check",
      kind: "terminalHudCheck",
      title: "终端体力与风暴罐巡检",
      description: "只读识别国服终端左下角 AP 与风暴罐余量，为排程与回体休眠提供精确依据",
      enabled: true,
      priority: 10,
      resumePolicy: "restart",
      config: { apCost: 0, apReserve: 0, minApToStart: 0, minStormPods: 0, maxRunsPerCycle: 1, intervalMinutes: 15 },
      status: "waiting",
      nextRunAt: devNow + 13 * 60,
      lastRunAt: devNow - 120,
      lastMessage: "终端 HUD：AP 149/149 · 风暴罐 3/9 · 等级 186/190",
      consecutiveFailures: 0,
      totalRuns: 4,
      manualRunRequested: false,
    },
    {
      id: "storm_pod_clear",
      kind: "stormPodClear",
      title: "白纸化 / 冠位戴冠战（风暴罐清理）",
      description: "当风暴罐与自然体充足时自动刷白纸化/戴冠本；耗尽后休眠至次日 04:00 刷新",
      enabled: true,
      priority: 20,
      resumePolicy: "restart",
      config: { projectId: "dev-project-1", questId: 94150841, questLabel: "白纸化日常 / 戴冠战", apCost: 40, apReserve: 0, minApToStart: 40, minStormPods: 1, maxRunsPerCycle: 3, intervalMinutes: 15 },
      status: "ready",
      nextRunAt: null,
      lastRunAt: devNow - 3600,
      lastMessage: "风暴罐 3/9 与自然体充足，待命执行",
      consecutiveFailures: 0,
      totalRuns: 2,
      manualRunRequested: false,
    },
    {
      id: "main_story_push",
      kind: "storyPush",
      title: "主线剧情推进（自然体）",
      description: "消耗自然体力推进主线，回体后自动续推。禁苹果、禁石、禁令咒。",
      enabled: false,
      priority: 25,
      resumePolicy: "restart",
      config: { apCost: 40, apReserve: 0, minApToStart: 40, minStormPods: 1, maxRunsPerCycle: 3, intervalMinutes: 15, storyUniversalAuto: false, pauseOnSpecialQuests: true },
      status: "idle",
      lastMessage: "请先配置队伍与主线章节后启用",
      consecutiveFailures: 0,
      totalRuns: 0,
      manualRunRequested: false,
    },
    {
      id: "natural_ap_farm",
      kind: "naturalApFarm",
      title: "日常自然体清体（种火 / 自由本）",
      description: "自然体达到阈值自动清体，体力不足按 5 分钟/点精准休眠，绝不消耗苹果或圣晶石",
      enabled: true,
      priority: 30,
      resumePolicy: "restart",
      config: { projectId: "dev-project-1", questId: 93040401, questLabel: "弓术极级 / 自由本", apCost: 40, apReserve: 10, minApToStart: 40, minStormPods: 0, maxRunsPerCycle: 3, intervalMinutes: 15 },
      status: "waiting",
      nextRunAt: devNow + 18 * 60,
      lastRunAt: devNow - 2400,
      lastMessage: "等待风暴罐清理后按剩余自然体清体",
      consecutiveFailures: 0,
      totalRuns: 3,
      manualRunRequested: false,
    },
    {
      id: "zero_ap_chapter_clear",
      kind: "zeroApChapterClear",
      title: "0 AP 闲时清理（首通 / 主线物语）",
      description: "体力任务休眠等待回体期间自动插入执行 0 AP 自由关首通或主线物语自动推进",
      enabled: true,
      priority: 40,
      resumePolicy: "restart",
      config: { projectId: "dev-project-1", chapterId: 9135, chapterLabel: "非灵长生存圈 通古斯卡·圣域（自动寻路）", chapterClearMode: "storyChapter", apCost: 0, apReserve: 0, minApToStart: 0, minStormPods: 0, maxRunsPerCycle: 1, intervalMinutes: 15 },
      status: "idle",
      nextRunAt: null,
      lastRunAt: null,
      lastMessage: "自然体休眠窗口将自动插入推进",
      consecutiveFailures: 0,
      totalRuns: 0,
      manualRunRequested: false,
    },
    {
      id: "daily_friend_summon",
      kind: "dailyFriendSummon",
      title: "每日友情点召唤",
      description: "自动从终端进入召唤页领取每日免费 10 连友情点召唤（含限时友情池，严禁触碰圣晶石/呼符池），完成后返回终端并休眠至次日 00:05",
      enabled: false,
      priority: 50,
      resumePolicy: "restart",
      config: { apCost: 0, apReserve: 0, minApToStart: 0, minStormPods: 0, maxRunsPerCycle: 1, intervalMinutes: 15 },
      status: "idle",
      nextRunAt: null,
      lastRunAt: null,
      lastMessage: "启用后自动从终端领取每日免费友情点 10 连（次日 00:05 刷新）",
      consecutiveFailures: 0,
      totalRuns: 0,
      manualRunRequested: false,
    },
  ],
  logs: [
    { timestamp: devNow - 2400, level: "info", taskId: "natural_ap_farm", message: "「日常自然体清体」已完成 2 场（零苹果消耗）" },
    { timestamp: devNow - 120, level: "info", taskId: "terminal_hud_check", message: "「终端体力与风暴罐巡检」终端 HUD：AP 149/149 · 风暴罐 3/9 · 等级 186/190" },
  ],
  serial: "127.0.0.1:5555",
};
const devSchedulerState = clone(devSchedulerDefaults);
const devServantFeed: ServantFeed = {
  stage: "idle", message: "", batches: 0, cards: 0, qp: 0, goal: 120, needs: null, useGrails: false, grails: 0, grailNeeds: null,
  policy: { enabled: true, targets: [], preserveFiveStar: false, maxBatches: 5, maxTriggers: 10, minQpReserve: 5_000_000 },
};

const devQueuePreset = (presetId: string, label: string, group: (id: number) => string,
  rows: { id: number; name: string; questCount: number }[]) => {
  const totalQuests = rows.reduce((sum, ch) => sum + ch.questCount, 0);
  return {
    presetId,
    label: `${label}（${rows.length} 章 · ${totalQuests} 关）`,
    chapterIds: rows.map(ch => ch.id),
    totalQuests,
    claimedQuests: 0,
    chapters: rows.map(ch => ({ ...ch, claimedCount: 0, group: group(ch.id) })),
  };
};

const devQueuePresets = [
  devQueuePreset("part1", "第1部 特异点F → 第七特异点", () => "part1", [
    { id: 100, name: "特异点F 燃烧污染都市 冬木", questCount: 9 },
    { id: 101, name: "第一特异点 邪龙百年战争 奥尔良", questCount: 10 },
    { id: 102, name: "第二特异点 永续疯狂帝国 七丘之城", questCount: 11 },
    { id: 103, name: "第三特异点 封锁终局四海 俄刻阿诺斯", questCount: 12 },
    { id: 104, name: "第四特异点 死界魔雾都市 伦敦", questCount: 9 },
    { id: 105, name: "第五特异点 北美神话大战 合众为一", questCount: 14 },
    { id: 106, name: "第六特异点 神圣圆桌领域 卡美洛", questCount: 14 },
    { id: 107, name: "第七特异点 绝对魔兽战线 巴比伦尼亚", questCount: 15 },
  ]),
  devQueuePreset("part15", "1.5部 亚种特异点Ⅰ → Ⅳ", () => "part15", [
    { id: 201, name: "亚种特异点Ⅰ 恶性隔绝魔境 新宿", questCount: 10 },
    { id: 202, name: "亚种特异点Ⅱ 传承地底世界 雅戈泰", questCount: 12 },
    { id: 203, name: "亚种平行世界 尸山血河舞台 下总国", questCount: 9 },
    { id: 204, name: "亚种特异点Ⅳ 禁忌降临庭园 塞勒姆", questCount: 11 },
  ]),
  devQueuePreset("part2_to_oc4", "第2部 第1章 → 奏章Ⅳ", id => id >= 400 ? "ordealCall" : "part2", [
    { id: 301, name: "Lostbelt No.1 永久冻土帝国 阿纳斯塔西娅", questCount: 14 },
    { id: 302, name: "Lostbelt No.2 无间冰焰世纪 诸神黄昏", questCount: 11 },
    { id: 303, name: "Lostbelt No.3 人智统合真国 SIN", questCount: 11 },
    { id: 304, name: "Lostbelt No.4 创世灭亡轮回 由伽·刹多罗", questCount: 10 },
    { id: 305, name: "Lostbelt No.5 神代巨神海洋 亚特兰蒂斯", questCount: 9 },
    { id: 306, name: "Lostbelt No.5 星间都市山脉 奥林波斯", questCount: 11 },
    { id: 307, name: "第2部 第5.5章 地狱界曼荼罗 平安京", questCount: 13 },
    { id: 308, name: "Lostbelt No.6 妖精圆桌领域 阿瓦隆·勒·菲", questCount: 16 },
    { id: 310, name: "第2部 第6.5章 死想显现界域 Traum", questCount: 16 },
    { id: 311, name: "Lostbelt No.7 黄金树海纪行 纳维·米克特兰", questCount: 16 },
    { id: 402, name: "奏章Ⅰ 虚数罗针内界 平面之月", questCount: 11 },
    { id: 403, name: "奏章Ⅱ 不可逆废弃孔 伊底", questCount: 12 },
    { id: 404, name: "奏章Ⅲ 新灵长后继战 原型肇始", questCount: 15 },
    { id: 405, name: "奏章Ⅳ 人类裁决法庭 三位一体·梅塔特洛尼俄斯", questCount: 13 },
  ]),
];

export function createMockWorkflowDock() {
  const dismissed = new Map<DismissWorkflowDockItem["kind"], string>();
  return (live: CnActiveWorkflows, items: readonly DismissWorkflowDockItem[] = [], includeDismissed = false) => {
    if (includeDismissed) return live;
    const visible = { ...live };
    for (const { kind, token } of dismissibleItems(live)) {
      if (items.some(item => item.kind === kind && item.token === token)) dismissed.set(kind, token);
      if (dismissed.get(kind) === token) visible[kind] = null;
    }
    return visible;
  };
}

const mockWorkflowDock = createMockWorkflowDock();

function setSchedulerPhase(phase: SchedulerState["phase"]) {
  if (devSchedulerState.phase !== phase) {
    devSchedulerState.stateRevision++;
    devSchedulerState.phase = phase;
  }
}

function mockWebhookUrl(raw: string): string | null {
  const url = raw.trim();
  if (!url) return null;
  if (!/^https?:\/\/[^/]/i.test(url) || !URL.canParse(url) || !new URL(url).hostname) {
    throw new Error("请输入包含主机名的 http:// 或 https:// Webhook 地址");
  }
  return url;
}

/** 星之年鉴样例：.context/year/data.js 的数据；立绘用一小块纯色 PNG，冠位里留几个空框。 */
const devYearPortrait = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAKCAIAAAAcmWhZAAAAEUlEQVR4nGOw8uqBI4aB4AAAvsgqgUHQVdQAAAAASUVORK5CYII=";
const devYearReview: YearReviewResult = {
  status: "ready",
  review: {
    year: 2026, years: 10, name: "模拟御主", level: 170, joined: { year: 2016, month: 10, day: 1 }, loginDays: 3001,
    pulls: 2400, fiveStars: 30, luck: { rate: 0.77, grade: "酋长" },
    lifePulls: 20100, lifeFiveStars: 201, lifeLuck: { rate: 0.92, grade: "非酋" },
    banners: [
      { name: "Ｕ－奥尔加玛丽", pulls: 479, got: 6, portrait: devYearPortrait },
      { name: "宫本武藏（剑士）", pulls: 341, got: 3, portrait: devYearPortrait },
      { name: "太公望", pulls: 330, got: 1, portrait: devYearPortrait },
      { name: "河上彦斋", pulls: 275, got: 2, portrait: devYearPortrait },
    ],
    questsLifetime: true, grandTotal: 1779,
    grand: [["剑士", 295], ["弓兵", 83], ["枪兵", 141], ["骑兵", 218], ["魔术师", 70], ["暗匿者", 157], ["狂战士", 438], ["此处", 55], ["彼方", 322]]
      .map(([label, count], index) => ({ label: String(label), count: Number(count), portrait: index % 3 === 2 ? null : devYearPortrait })),
    pillarTotal: 701,
    pillars: [["大蛇·冻土", 215], ["Ｍ·光谱", 182], ["类星体·创世记", 130], ["麦哲伦·星路", 116], ["马亚尔·永恒", 57], ["旋涡·剃刀", 1]]
      .map(([name, count]) => ({ name: String(name), count: Number(count) })),
    roster: { owned: 366, fiveStars: 116, level120: 12, level100: 18, bond10: 90, bond15: 9 },
    capturedAt: Date.UTC(2026, 11, 28, 4),
  },
};

export async function invokeWorkflowsMock<T>(cmd: string, args: InvokeArgs): Promise<T> {
  switch (cmd) {
    case "get_chaldea_workspace":
      return { active: false, phase: "idle", message: "", warnings: [], compatibility: null, snapshot: preview.snapshot } satisfies ChaldeaWorkspace as T;
    case "get_year_review":
      return clone(devYearReview) as T;
    case "save_year_review":
      return (typeof args.png === "string" && args.png ? "/dev/Downloads/星之年鉴.png" : null) as T;
    case "sync_chaldea":
    case "cancel_chaldea_sync":
      throw new Error("请在达·芬奇工房桌面端连接模拟器后同步迦勒底");
    case "run_startup_migration":
      return { migrated: false, from: null, to: "/dev/mash-app-data" } as T;
    case "get_servants":
      return clone(devState.servants) as T;
    case "get_craft_essences":
      return clone(devState.craftEssences) as T;
    case "get_team_bond_bonuses": {
      const matched = (args.items as import("../types/servant").TeamBondCeInput[])
        .filter(item => item.ceId === 1003)
        .map(item => ({ ...item, percent: item.mlb === false ? 2 : 10, flat: 0 }));
      const totalPercent = matched.reduce((sum, item) => sum + item.percent, 0);
      return {
        summary: matched.length ? "全队均可获得羁绊加成" : "当前没有可确认的羁绊加成",
        warnings: [],
        bonusesByServant: matched.length ? Object.fromEntries(devState.servants.map(s => [s.id, { totalPercent, totalFlat: 0, matched }])) : {},
      } as T;
    }
    case "get_bond_targets":
      return { ids: [], message: args.ceId === 1003 ? "全队均可获得羁绊加成" : "此礼装当前没有适用的羁绊加成" } as T;
    case "get_cn_chapter_clear_workflow":
      return null as T;
    case "list_cn_free_chapters":
      return {
        chapters: [
          { id: 305, name: "Lostbelt No.5 神代巨神海洋 亚特兰蒂斯", questCount: 9 },
          { id: 307, name: "第2部 第5.5章 地狱界曼荼罗 平安京", questCount: 13 },
          { id: 404, name: "奏章Ⅲ 新灵长后继战 原型肇始", questCount: 15 },
        ],
        updated: 1796680000,
        dataPack: {
          origin: "bundled",
          dataVersion: "2026.12.08",
          builtAt: 1796680000,
          updatedAt: 1796680000,
          questCount: 15353,
          mapCount: 299,
          staleDays: 0,
        },
      } as T;
    case "get_cn_chapter_clear_plan":
      return {
        chapterId: Number(args.chapterId ?? 404),
        chapterName: "奏章Ⅲ 新灵长后继战 原型肇始",
        quests: [
          { questId: 93040401, name: "月球之巅", spot: "哈利法塔", phaseCount: 3, rewardCount: 1, recommendLv: 90, noBattle: false, noContinue: false },
          { questId: 93040402, name: "月球街道", spot: "市中心", phaseCount: 3, rewardCount: 1, recommendLv: 90, noBattle: false, noContinue: false },
          { questId: 93040403, name: "运算都市", spot: "商务区", phaseCount: 3, rewardCount: 1, recommendLv: 90, noBattle: false, noContinue: false },
        ],
      } as T;
    case "list_cn_main_interludes":
      return {
        chapters: [
          {
            id: 8354,
            name: "圣诞节2018（冥界的圣诞快乐）",
            questCount: 8,
            quartzTotal: 7,
            autoRouteMode: "gateList",
            gimmickNote: "迦勒底之门单列表剧情关，支持全自动队列或当前列表推进",
          },
          {
            id: 9135,
            name: "非灵长生存圈 通古斯卡·圣域",
            questCount: 19,
            quartzTotal: 15,
            autoRouteMode: "singleMap",
            gimmickNote: "单图多地点主线剧情（已排除 40 AP 讨伐战），支持全自动跨地点寻路",
          },
          {
            id: 9189,
            name: "幸福累计都市 迪拜",
            questCount: 26,
            quartzTotal: 14,
            autoRouteMode: "singleMap",
            gimmickNote: "单图主线与观光剧情关，支持全自动跨地点寻路",
          },
          {
            id: 9136,
            name: "德川回天迷宫 大奥",
            questCount: 34,
            quartzTotal: 34,
            autoRouteMode: "listOnly",
            gimmickNote: "迷宫格需手动选路，仅列圣晶石节点；打开房间列表后可自动推剧情",
          },
        ],
        updated: 1796680000,
        dataPack: {
          origin: "bundled",
          dataVersion: "2026.12.08",
          builtAt: 1796680000,
          updatedAt: 1796680000,
          questCount: 15353,
          mapCount: 299,
          staleDays: 0,
        },
      } as T;
    case "get_cn_main_interlude_plan": {
      const id = Number(args.chapterId ?? 9135);
      if (id === 9136) {
        return {
          chapterId: 9136,
          chapterName: "德川回天迷宫 大奥",
          autoRouteMode: "listOnly",
          gimmickNote: "迷宫格需手动选路，仅列圣晶石节点；打开房间列表后可自动推剧情",
          quartzTotal: 34,
          quests: [
            { questId: 94071902, name: "第一幕 「德川的邀请」", spot: "御锭口", phaseCount: 3, rewardCount: 1, recommendLv: 80, noBattle: false, noContinue: false },
          ],
        } as T;
      }
      return {
        chapterId: id,
        chapterName: id === 8354 ? "圣诞节2018（冥界的圣诞快乐）" : "非灵长生存圈 通古斯卡·圣域",
        autoRouteMode: id === 8354 ? "gateList" : "singleMap",
        gimmickNote: id === 8354 ? "迦勒底之门单列表剧情关，支持全自动队列或当前列表推进" : "单图多地点主线剧情（已排除 40 AP 讨伐战），支持全自动跨地点寻路",
        quartzTotal: 15,
        quests: [
          { questId: 94071002, name: "第1节 Beyond the walls of the world", spot: "Storm Border", phaseCount: 1, rewardCount: 1, recommendLv: 1, noBattle: true, noContinue: false },
          { questId: 94071003, name: "第2节 大碰撞", spot: "Storm Border", phaseCount: 3, rewardCount: 1, recommendLv: 90, noBattle: false, noContinue: false },
          { questId: 94071004, name: "第3节 追求永恒者", spot: "深邃的森林", phaseCount: 4, rewardCount: 1, recommendLv: 90, noBattle: false, noContinue: true },
        ],
      } as T;
    }
    case "list_cn_main_story_chapters":
      return {
        chapters: [
          { era: "part1", id: 100, name: "特异点F 燃烧污染都市 冬木", questCount: 12, totalAp: 126, specialCount: 0, routeMode: "singleMap", gimmickNote: "按自然体顺序推进，绝不消耗苹果或圣晶石" },
          { era: "part2", id: 308, name: "Lostbelt No.6 妖精圆桌领域 阿瓦隆·勒·菲", questCount: 44, totalAp: 2340, specialCount: 24, routeMode: "singleMap", gimmickNote: "高难关键战默认进入前暂停交玩家手打" },
          { era: "part2", id: 311, name: "Lostbelt No.7 黄金树海纪行 纳维·米克特兰", questCount: 159, totalAp: 5200, specialCount: 142, routeMode: "manualOnly", gimmickNote: "含 132 关禁续关及昼夜/总力战机制，仅支持手动推进" },
          { era: "ordealCall", id: 402, name: "奏章Ⅰ 虚数罗针内界 平面之月", questCount: 18, totalAp: 960, specialCount: 4, routeMode: "singleMap", gimmickNote: "非高难主线自动推进，高难节点默认暂停" },
        ],
        updated: 1796680000,
        dataPack: {
          origin: "bundled",
          dataVersion: "2026.12.10",
          builtAt: 1796680000,
          updatedAt: 1796680000,
          questCount: 15353,
          mapCount: 299,
          staleDays: 0,
        },
      } as T;
    case "get_cn_main_story_plan": {
      const id = Number(args.chapterId ?? 100);
      return {
        chapterId: id,
        chapterName: id === 308 ? "Lostbelt No.6 妖精圆桌领域 阿瓦隆·勒·菲" : "特异点F 燃烧污染都市 冬木",
        era: id === 308 ? "part2" : "part1",
        routeMode: id === 311 ? "manualOnly" : "singleMap",
        gimmickNote: id === 311 ? "含 132 关禁续关及特殊机制，仅支持手动推进" : "按自然体顺序推进，高难默认暂停",
        quests: [
          { questId: 1000001, name: "第1节 燃烧的街道", spot: "燃烧的街道", phaseCount: 2, rewardCount: 1, ap: 5, recommendLv: 1, noBattle: false, noContinue: false, specialQuest: false, manualOnly: false },
          { questId: 1000002, name: "第2节 决战", spot: "变动坐标点0号", phaseCount: 3, rewardCount: 1, ap: 8, recommendLv: 90, noBattle: false, noContinue: true, specialQuest: true, manualOnly: false },
        ],
      } as T;
    }
    case "get_cn_zero_ap_queue_preset":
      return devQueuePresets[2] as T;
    case "list_cn_free_queue_presets":
      return devQueuePresets as T;
    case "start_cn_chapter_clear_workflow":
    case "start_cn_chapter_clear_queue_workflow":
    case "retry_skipped_cn_chapter_clear_workflow":
    case "start_cn_story_list_workflow":
    case "start_cn_story_chapter_workflow":
    case "start_cn_main_story_push_workflow":
    case "continue_cn_chapter_clear_without_rotation":
    case "resume_cn_chapter_clear_workflow":
    case "stop_cn_chapter_clear_workflow":
      throw new Error("请在桌面版使用推图");
    case "dismiss_cn_workflow_dock_items":
    case "get_cn_active_workflows": {
      const { phase, stateRevision } = devSchedulerState;
      const dockToken = `${phase[0].toUpperCase()}${phase.slice(1)}:${stateRevision}`;
      const live: CnActiveWorkflows = {
        ember: null,
        bond: null,
        maintenance: null,
        chapterClear: null,
        scheduler: phase === "stopped" ? null : {
          phase,
          dockToken,
          activeTaskTitle: devSchedulerState.tasks.find(t => t.id === devSchedulerState.activeTaskId)?.title ?? null,
          nextWakeAt: devSchedulerState.nextWakeAt ?? null,
          apCurrent: devSchedulerState.hud?.apCurrent ?? null,
          apMax: devSchedulerState.hud?.apMax ?? null,
          stormPods: devSchedulerState.hud?.stormPods ?? null,
          stormPodsMax: devSchedulerState.hud?.stormPodsMax ?? null,
          message: devSchedulerState.message,
        },
      };
      return cmd === "dismiss_cn_workflow_dock_items"
        ? mockWorkflowDock(live, args.items as DismissWorkflowDockItem[]) as T
        : mockWorkflowDock(live, [], args.includeDismissed === true) as T;
    }
    case "get_webhook_url":
      return devSchedulerState.policy.webhookUrl as T;
    case "set_webhook_url":
      devSchedulerState.policy.webhookUrl = mockWebhookUrl(String(args.webhookUrl ?? ""));
      return devSchedulerState.policy.webhookUrl as T;
    case "test_webhook_notification": {
      const url = mockWebhookUrl(String(args.webhookUrl ?? "")) ?? devSchedulerState.policy.webhookUrl;
      if (!url) throw new Error("请先填写 Webhook 地址");
      return "测试消息已发送（开发模拟）" as T;
    }
    case "get_cn_scheduler_snapshot":
      return clone(args?.defaultsOnly === true ? devSchedulerDefaults : devSchedulerState) as T;
    case "start_cn_scheduler":
      setSchedulerPhase("running");
      devSchedulerState.message = "调度器已启动，正在评估队列与终端体力";
      return clone(devSchedulerState) as T;
    case "stop_cn_scheduler":
      setSchedulerPhase("stopped");
      devSchedulerState.activeTaskId = null;
      devSchedulerState.nextWakeAt = null;
      devSchedulerState.message = "已手动停止自动调度";
      return clone(devSchedulerState) as T;
    case "draft_cn_scheduler_pod_target": {
      const config = args.config as SchedulerTaskConfig;
      const target = devActivityQuests.find((q) => q.questId === args.activityQuestId);
      if (args.activityQuestId != null && !target) throw new Error("未找到所选活动关卡");
      const apCost = target?.ap ?? 40;
      return {
        ...clone(config),
        questId: target?.questId ?? null,
        questLabel: target?.title ?? null,
        activityStormPods: target?.stormPods ?? null,
        apCost,
        minApToStart: config.minApToStart === 0 || config.minApToStart === config.apCost
          ? apCost : config.minApToStart,
        minStormPods: config.minStormPods <= (config.activityStormPods ?? 1)
          ? (target?.stormPods ?? 1) : config.minStormPods,
      } as T;
    }
    case "update_cn_scheduler_task": {
      const patch = args.patch as SchedulerTaskPatch;
      const target = devSchedulerState.tasks.find(t => t.id === patch.taskId);
      if (target) {
        if (patch.enabled != null) target.enabled = patch.enabled;
        if (patch.priority != null) target.priority = patch.priority;
        if (patch.config) {
          target.config = { ...patch.config };
          if (target.kind === "storyPush" && target.config.projectId && target.config.chapterId) {
            target.lastMessage = "主线推进已配置";
          }
        }
        if (patch.resetBreaker) { target.consecutiveFailures = 0; target.status = "idle"; }
      }
      devSchedulerState.tasks.sort((a, b) => a.priority - b.priority);
      return clone(devSchedulerState) as T;
    }
    case "update_cn_scheduler_policy": {
      const patch = args.patch as SchedulerPolicyPatch;
      if (patch.webhookUrl != null) devSchedulerState.policy.webhookUrl = mockWebhookUrl(patch.webhookUrl);
      if (patch.maxConsecutiveTaskFailures != null) devSchedulerState.policy.maxConsecutiveTaskFailures = patch.maxConsecutiveTaskFailures;
      if (patch.maxConsecutiveGlobalFailures != null) devSchedulerState.policy.maxConsecutiveGlobalFailures = patch.maxConsecutiveGlobalFailures;
      return clone(devSchedulerState) as T;
    }
    case "run_cn_scheduler_task_now": {
      const taskId = String(args.taskId ?? "");
      const target = devSchedulerState.tasks.find(t => t.id === taskId);
      setSchedulerPhase("running");
      devSchedulerState.activeTaskId = taskId;
      devSchedulerState.message = `已将「${target?.title ?? taskId}」插队到队首立即执行`;
      return clone(devSchedulerState) as T;
    }
    case "probe_cn_terminal_hud":
      return clone(devSchedulerState.hud) as T;
    case "get_pending_bond_route":
    case "get_cn_battle_maintenance":
    case "get_cn_bond_workflow":
    case "get_cn_ember_workflow":
      return null as T;
    case "get_cn_servant_feed":
      return clone(devServantFeed) as T;
    case "update_cn_servant_feed":
      devServantFeed.policy = { ...(args.policy as typeof devServantFeed.policy), enabled: true };
      devServantFeed.goal = Number(args.goal);
      devServantFeed.useGrails = Boolean(args.useGrails);
      return clone(devServantFeed) as T;
    case "start_cn_servant_feed":
    case "stop_cn_servant_feed":
    case "acknowledge_cn_servant_feed":
      throw new Error("请在桌面版使用从者强化");
    case "retry_cn_battle_maintenance":
    case "acknowledge_cn_inventory_batch":
    case "cancel_cn_battle_maintenance":
      throw new Error("请在桌面版使用自动续刷");
    case "get_battle_maintenance_settings": {
      const project = devState.projects.find(p => p.id === args.projectId);
      if (!project) throw new Error("队伍不存在");
      return {
        inventoryEnhance: project.inventoryEnhance ?? {
          enabled: false, targets: [], preserveFiveStar: false, maxBatches: 5, maxTriggers: 10, minQpReserve: 5_000_000,
        },
        restock: project.stormPodRestock ?? { enabled: false, maxPurchases: 9, maxManaPrisms: 90 },
        rotation: project.bondRotation ?? { enabled: false, slots: [] },
        autoDreamfire: project.autoDreamfire ?? {
          enabled: false, whitelistServantIds: [], maxPerServant: 1, maxPerTask: 1,
          minLanternsReserve: 5, minQpReserve: 50_000_000,
        },
        recommendationBaseBond: 855,
        rotationOptions: {
          slots: project.slots.map((slot, slotIndex) => ({
            slotId: slot.id, slotIndex, servantId: slot.servantId ?? null,
            name: devState.servants.find(s => s.id === slot.servantId)?.name_cn ?? "空位",
            lockedReason: slot.type === "support" ? "助战不参与轮换" : !slot.servantId ? "先选择从者" : slot.ownedGrandMode ? "自有冠位保持不变" : null
          })),
          candidates: devState.servants.map(s => ({ servantId: s.id, name: s.name_cn, className: s.class, bondLevel: null, bondCap: null, owned: null })),
          snapshotCapturedAt: preview.snapshot?.source.capturedAt ?? null,
          warning: "预览使用模拟名单，实际持有与羁绊状态将在游戏内核对。",
        },
      } as T;
    }
    case "list_cn_enhancement_choices": {
      const snapshot = preview.snapshot?.server === "CN" ? preview.snapshot : null;
      return {
        snapshotCapturedAt: snapshot?.source.capturedAt ?? null,
        reason: snapshot ? null : "还没有国服账号数据。请到「迦勒底同步」导入，也可以手动记录。",
        choices: snapshot ? devState.servants.map((s, i) => ({
          instanceId: String(i + 1), servantId: s.id, name: s.name_cn_server ?? s.name_cn,
          className: s.class, level: 30 + i, atk: 3100 + i, hp: 4500 + i, locked: i % 2 === 0,
        })) : [],
      } satisfies EnhancementChoices as T;
    }
    case "pick_cn_ember_target":
    case "capture_cn_ember_target":
    case "start_cn_ember_workflow":
    case "approve_cn_ember_workflow":
    case "stop_cn_ember_workflow":
      throw new Error("请在桌面版使用种火补刷与强化");
    case "locate_cn_chapter_quest":
    case "enter_cn_chapter_quest":
      throw new Error("请在桌面版连接蓝叠后定位章节");
    case "prepare_cn_ember_batch":
    case "apply_cn_ember_batch":
    case "read_cn_ember_stock":
    case "read_cn_servant_level":
    case "enter_cn_ember_quest":
    case "locate_cn_ember_for_class":
    case "locate_cn_ember_quest":
    case "open_cn_bond_limit":
    case "open_cn_servant_enhancement":
      throw new Error("请在桌面版连接模拟器后使用从者强化导航");
    case "plan_cn_embers":
      throw new Error("种火规划使用桌面版的国服经验数据");
    case "get_account_resource_counts":
      return {
        status: "notSynced", server: devState.server, capturedAt: null, syncedAt: null, itemsCapturedAt: null, masterCapturedAt: null,
        counts: { gold: null, silver: null, blue: null, copper: null, saintQuartz: null, stormPods: null, manaPrisms: null }
      } as T;
    case "get_cn_activity_quests":
      return clone(devActivityQuests) as T;
    case "resolve_cn_activity_quest_rollover":
      return null as T;
    case "search_cn_free_quests":
      return searchDevFreeQuests(String(args.query ?? "")) as T;
    case "get_cn_free_quest": {
      const quest = devFreeQuests.find((q) => q.questId === args.questId);
      if (!quest) throw new Error("该自由本当前未开放");
      return clone(quest) as T;
    }
    case "search_cn_quests":
      throw new Error("国服关卡资料由桌面版读取");
    case "get_cn_quest_battle_intel":
      return null as T;
    case "get_craft_essence_picker_data": {
      const bondCe = args.servantId === 2 ? devState.altriaBondCe : null;
      return {
        craftEssences: clone(args.grandBondOnly ? (bondCe ? [bondCe] : []) : devState.craftEssences),
        recommendedIds: args.grandBondOnly ? [] : [1003],
        bonusDetails: { 1003: [{ text: "牵绊点数增加10%" }] },
        emptyReason: args.grandBondOnly && !bondCe
          ? args.servantId == null ? "请先选择冠位从者" : "未找到该从者的牵绊礼装数据"
          : null,
      } as T;
    }
    case "get_mystic_codes":
      return [{
        id: 470,
        name: "御主立绘 470",
        itemMalePath: null,
        itemFemalePath: null,
        masterFigureMalePath: null,
        masterFigureFemalePath: null,
        masterFaceMalePath: null,
        masterFaceFemalePath: null,
        skills: [],
      }] as T;
    case "update_servant_picker_settings": {
      if (args.action === "toggleLayout") {
        devState.servantPickerSettings = { ...devState.servantPickerSettings, layout: devState.servantPickerSettings.layout === "list" ? "grid" : "list" };
      } else if (args.action === "cycleGridSize") {
        const next = { small: "medium", medium: "large", large: "small" } as const;
        devState.servantPickerSettings = { ...devState.servantPickerSettings, gridSize: next[devState.servantPickerSettings.gridSize] };
      } else {
        throw new Error("无效的显示设置操作");
      }
      return { ...devState.servantPickerSettings } as T;
    }
    case "clear_support_servant": {
      const project = devState.projects.find(item => item.id === args.projectId);
      if (!project) throw new Error(`project not found: ${args.projectId}`);
      project.supportServantId = null;
      project.supportServantVariantKey = null;
      project.supportServantLevelMin = null;
      project.supportNoblePhantasmLevelMin = null;
      project.supportStarMapScoreMin = null;
      project.supportGrandStarMapScoreMin = null;
      project.supportSkillLevelMins = [null, null, null];
      project.supportAppendSkillLevelMins = [null, null, null, null, null];
      for (const slot of project.slots) {
        if (slot.type === "support") {
          slot.servantId = null;
          slot.servantVariantKey = null;
        }
      }
      return clone(project) as T;
    }
    case "start_automation":
    case "start_rank_up_quest_automation":
    case "start_interlude_automation":
    case "stop_automation":
    case "stop_automation_after_current":
    case "start_enhancement_automation":
    case "stop_enhancement_automation":
    case "start_craft_essence_enhancement_automation":
    case "stop_craft_essence_enhancement_automation":
    case "debug_shutdown":
    case "debug_reload_sidecar":
      return null as T;
    case "capture_rank_up_quest_page":
    case "capture_interlude_page":
      return {
        captureId: "dev-rank-up-capture",
        imagePath: "/dev/rank-up-quest.png",
        rows: [],
      } as T;
    case "debug_get_cv_config":
      return { screens: {} } as T;
    case "debug_list_templates":
      return [] as T;
    case "debug_runner_coordinates":
      return { groups: [] } as T;
    case "get_servant_metadata": {
      const servant =
        devState.servants.find(
          (item) =>
            item.id === args.servantId && item.variantKey === args.variantKey
        ) ?? devState.servants.find((item) => item.id === args.servantId);
      return {
        id: servant?.id ?? args.servantId,
        name: servant?.name_cn ?? "模拟从者",
        names: servant ? [servant.name_cn] : ["模拟从者"],
        npNames: servant?.noblePhantasmName ? [servant.noblePhantasmName] : [],
      } as T;
    }
    default: throw new Error(`开发模式暂未模拟 Tauri 命令：${cmd}`);
  }
}
