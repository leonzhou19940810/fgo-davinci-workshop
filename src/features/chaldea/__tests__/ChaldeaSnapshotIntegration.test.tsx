import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithTheme } from "../../../test/renderWithTheme";
import { invoke } from "../../../tauri";
import type { ChaldeaAccountSnapshot } from "../../../types/chaldeaAccount";
import type { CraftEssence } from "../../../types/craftEssence";
import type { Servant } from "../../../types/servant";
import { EmberPlanDialog } from "../../quests/EmberPlanDialog";
import { QuestGuide } from "../../quests/QuestGuide";
import { CraftEssenceSelectDialog } from "../../team/CraftEssenceSelectDialog";
import { ServantSelectDialog } from "../../team/ServantSelectDialog";
import { ChaldeaAccountView } from "../ChaldeaAccountView";
import { SnapshotFreshnessBadge } from "../SnapshotFreshnessBadge";
import {
  DREAMFIRE_ITEM_ID,
  decodeEmberSvtId,
  emberStockFromSnapshot,
  isDreamfireCandidate,
  ownedCatalogSummary,
} from "../useChaldeaAccountSnapshot";
import { snapshot as baseSnapshot } from "./fixtures";

vi.mock("../../../tauri", () => ({
  invoke: vi.fn(),
  listen: vi.fn(async () => () => {}),
  convertFileSrc: (path: string) => path,
  openExternalUrl: vi.fn(),
}));

const enrichedSnapshot: ChaldeaAccountSnapshot = {
  ...baseSnapshot,
  source: {
    ...baseSnapshot.source,
    capturedAt: 1_740_000_000_000,
  },
  cards: [
    ...baseSnapshot.cards.map(c => (c.kind === "craftEssence" ? { ...c, collectionNo: 293 } : c)),
    {
      instanceId: "e1",
      svtId: 9705500,
      collectionNo: null,
      name: "睿智的业火（术）",
      kind: "ember",
      level: 1,
      exp: 0,
      ascension: 0,
      npLevel: null,
      skillLevels: [],
      hp: 0,
      atk: 0,
      grails: 0,
      adjustHp: 0,
      adjustAtk: 0,
      status: null,
      locked: false,
      inStorage: false,
    },
    {
      instanceId: "e2",
      svtId: 9705500,
      collectionNo: null,
      name: "睿智的业火（术）",
      kind: "ember",
      level: 1,
      exp: 0,
      ascension: 0,
      npLevel: null,
      skillLevels: [],
      hp: 0,
      atk: 0,
      grails: 0,
      adjustHp: 0,
      adjustAtk: 0,
      status: null,
      locked: false,
      inStorage: true,
    },
    {
      instanceId: "e3",
      svtId: 9770400,
      collectionNo: null,
      name: "睿智的猛火（ALL）",
      kind: "ember",
      level: 1,
      exp: 0,
      ascension: 0,
      npLevel: null,
      skillLevels: [],
      hp: 0,
      atk: 0,
      grails: 0,
      adjustHp: 0,
      adjustAtk: 0,
      status: null,
      locked: false,
      inStorage: false,
    },
    {
      instanceId: "f1",
      svtId: 9790100,
      collectionNo: null,
      name: "太阳之芙芙",
      kind: "statusUp",
      level: 1,
      exp: 0,
      ascension: 0,
      npLevel: null,
      skillLevels: [],
      hp: 0,
      atk: 0,
      grails: 0,
      adjustHp: 0,
      adjustAtk: 0,
      status: null,
      locked: false,
      inStorage: false,
    },
  ],
  items: [
    { itemId: 6503, name: "英雄之证", quantity: 30 },
    { itemId: 6508, name: "凶骨", quantity: null },
    { itemId: DREAMFIRE_ITEM_ID, name: "迦勒底梦火", quantity: 4 },
  ],
  collections: [
    { svtId: 103000, status: 2, maxLevel: 90, maxAscension: 4, copiesOwned: 1, copiesObtained: 1, bondLevel: 10, bondPoints: 1_000_000, bondLimitExtensions: 0 },
    { svtId: 200100, status: 2, maxLevel: 90, maxAscension: 4, copiesOwned: 1, copiesObtained: 1, bondLevel: 11, bondPoints: 1_500_000, bondLimitExtensions: 2 },
  ],
};

beforeEach(() => {
  vi.resetAllMocks();
});

describe("Chaldea snapshot helper derivations", () => {
  it("decodes ember svtIds and counts held vs storage embers", () => {
    expect(decodeEmberSvtId(9701500)).toEqual({ classIndex: 0, rarityIndex: 0, classLabel: "剑", stars: 5 });
    expect(decodeEmberSvtId(9706400)).toEqual({ classIndex: 5, rarityIndex: 1, classLabel: "杀", stars: 4 });
    expect(decodeEmberSvtId(9770400)).toEqual({ classIndex: 7, rarityIndex: 1, classLabel: "ALL", stars: 4 });
    expect(decodeEmberSvtId(100100)).toBeNull();

    const stock = emberStockFromSnapshot(enrichedSnapshot);
    expect(stock).not.toBeNull();
    expect(stock!.heldTotal).toBe(2);
    expect(stock!.storageTotal).toBe(1);
    expect(stock!.rows[4][0]).toBe(1); // 术 5★ (held only)
    expect(stock!.rows[7][1]).toBe(1); // ALL 4★
  });

  it("identifies dreamfire candidates accurately", () => {
    expect(isDreamfireCandidate(10, 0)).toBe(true);
    expect(isDreamfireCandidate(11, 1)).toBe(true);
    expect(isDreamfireCandidate(11, 2)).toBe(false);
    expect(isDreamfireCandidate(15, 5)).toBe(false);
    expect(isDreamfireCandidate(9, 0)).toBe(false);
  });

  it("summarizes owned servants, CEs, items, and dreamfire count", () => {
    const summary = ownedCatalogSummary(enrichedSnapshot)!;
    expect(summary.ownedServantIds.has(2)).toBe(true);
    expect(summary.ownedCeIds.has(293)).toBe(true);
    expect(summary.itemQuantities.get(6503)).toBe(30);
    expect(summary.dreamfireCount).toBe(4);
    expect(summary.bondByServantId.get(2)).toEqual({ level: 10, cap: 10, canUseDreamfire: true });
  });
});

describe("SnapshotFreshnessBadge", () => {
  it("renders unsynced, fresh, and stale states with action callback", async () => {
    const onOpen = vi.fn();
    const user = userEvent.setup();
    const { rerender } = renderWithTheme(<SnapshotFreshnessBadge capturedAt={null} onOpenChaldea={onOpen} />);
    expect(screen.getByText("未同步本地账本")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "去同步" }));
    expect(onOpen).toHaveBeenCalledTimes(1);

    rerender(<SnapshotFreshnessBadge capturedAt={1_000_000} now={1_000_000 + 3 * 3600_000} onOpenChaldea={onOpen} />);
    expect(screen.getByText("采集于 3 小时前")).toBeVisible();

    rerender(<SnapshotFreshnessBadge capturedAt={1_000_000} now={1_000_000 + 3 * 86400_000} onOpenChaldea={onOpen} />);
    expect(screen.getByText("采集于 3 天前（可能偏旧）")).toBeVisible();
    expect(screen.getByRole("button", { name: "重新同步" })).toBeVisible();
  });
});

describe("ChaldeaAccountView tabs & Dreamfire filter", () => {
  it("displays grouped embers, statusUps, and bond dreamfire filtering", async () => {
    const user = userEvent.setup();
    renderWithTheme(<ChaldeaAccountView snapshot={enrichedSnapshot} />);

    await user.click(screen.getByRole("tab", { name: "种火" }));
    const emberRegion = screen.getByRole("region", { name: "种火" });
    expect(within(emberRegion).getByText("睿智的业火（术）")).toBeVisible();
    expect(within(emberRegion).getByText("术 · 5★ · ID 9705500")).toBeVisible();

    await user.click(screen.getByRole("tab", { name: "芙芙" }));
    expect(within(screen.getByRole("region", { name: "芙芙" })).getByText("太阳之芙芙")).toBeVisible();

    await user.click(screen.getByRole("tab", { name: "羁绊" }));
    expect(screen.getByText("可开梦火 1 名")).toBeVisible();
    expect(screen.getByText(/梦火 4 个/)).toBeVisible();
    expect(within(screen.getByRole("region", { name: "羁绊" })).getAllByRole("row")).toHaveLength(3);

    await user.click(screen.getByRole("switch", { name: "仅显示可开梦火" }));
    expect(within(screen.getByRole("region", { name: "羁绊" })).getAllByRole("row")).toHaveLength(2);
    expect(within(screen.getByRole("region", { name: "羁绊" })).getByText("可开梦火")).toBeVisible();
  });
});

describe("QuestGuide & EmberPlanDialog snapshot integration", () => {
  it("shows owned material count and computes needed from target total in QuestGuide", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockResolvedValue({
      total: 1,
      items: { 6503: "英雄之证" },
      updated: 1,
      quests: [
        {
          id: 93000301,
          name: "私掠船团",
          war: "第三特异点",
          spot: "海盗船",
          kind: "free",
          ap: 12,
          openedAt: 1,
          closedAt: 2145888000,
          runs: 2311,
          rates: { 6503: 64.2 },
        },
      ],
    });
    renderWithTheme(<QuestGuide onBack={vi.fn()} accountSnapshot={enrichedSnapshot} onOpenChaldea={vi.fn()} />);
    await screen.findByRole("button", { name: "私掠船团" });
    await user.click(screen.getByRole("combobox", { name: "目标素材" }));
    await user.click(screen.getByRole("option", { name: "英雄之证" }));

    expect(await screen.findByText("当前持有：30 份")).toBeVisible();
    fireEvent.change(screen.getByLabelText("目标素材总量"), { target: { value: "50" } });
    expect(screen.getByLabelText("还缺素材数量")).toHaveValue(20);
    await waitFor(() => {
      expect(invoke).toHaveBeenLastCalledWith("search_cn_quests", expect.objectContaining({
        item: 6503,
        needed: 20,
      }));
    });
  });

  it("prefills EmberPlanDialog inventory from local snapshot and lets live OCR override it", async () => {
    const user = userEvent.setup();
    const liveRows = Array.from({ length: 8 }, () => Array<number | null>(5).fill(0));
    liveRows[4][0] = 9;
    vi.mocked(invoke).mockResolvedValueOnce({ rows: liveRows });

    renderWithTheme(
      <EmberPlanDialog open onOpenChange={vi.fn()} hideTrigger onFind={vi.fn()} accountSnapshot={enrichedSnapshot} />,
    );
    expect(screen.getByText("本地账本参考")).toBeVisible();
    expect(screen.getByRole("button", { name: "术阶 5星 1张" })).toBeVisible();

    await user.click(screen.getByRole("button", { name: "读取种火库存" }));
    expect(await screen.findByText("游戏实时读取")).toBeVisible();
    expect(screen.getByRole("button", { name: "术阶 5星 9张" })).toBeVisible();
  });
});

describe("Servant & CraftEssence picker ownership filters", () => {
  it("filters owned servants and displays bond & dreamfire badges", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_servant_picker_settings") return { layout: "list", gridSize: "medium" };
      if (cmd === "get_servant_face_path") return null;
      return null;
    });
    const servants: Servant[] = [
      { id: 2, variantKey: "2", name_cn: "阿尔托莉雅·潘德拉贡", name_en: "Altria", name_jp: "アルトリア", class: "Saber", rarity: 5, noblePhantasmName: "誓约胜利之剑" },
      { id: 999, variantKey: "999", name_cn: "未持有测试从者", name_en: "Unowned", name_jp: "未所持", class: "Archer", rarity: 5, noblePhantasmName: "测试宝具" },
    ];
    const summary = ownedCatalogSummary(enrichedSnapshot)!;
    renderWithTheme(
      <ServantSelectDialog
        open
        onOpenChange={vi.fn()}
        onSelect={vi.fn()}
        servants={servants}
        ownedServantIds={summary.ownedServantIds}
        bondByServantId={summary.bondByServantId}
      />,
    );
    expect(await screen.findByText("阿尔托莉雅·潘德拉贡")).toBeVisible();
    expect(screen.getByText("未持有测试从者")).toBeVisible();
    expect(screen.getByText("羁绊 10 · 可开梦火")).toBeVisible();

    await user.click(screen.getByRole("switch", { name: /仅显示已持有/ }));
    expect(screen.getByText("阿尔托莉雅·潘德拉贡")).toBeVisible();
    expect(screen.queryByText("未持有测试从者")).not.toBeInTheDocument();
  });

  it("filters owned craft essences when toggle is enabled", async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "get_craft_essence_picker_data") {
        return { craftEssences: ces, recommendedIds: [293, 999], bonusDetails: {}, emptyReason: null };
      }
      if (cmd === "get_craft_essence_card_path") return null;
      return null;
    });
    const ces: CraftEssence[] = [
      { id: 293, name: "迦勒底午餐时光", rarity: 5, category: "manaExchange" },
      { id: 999, name: "未持有礼装", rarity: 5, category: "normal" },
    ];
    const summary = ownedCatalogSummary(enrichedSnapshot)!;
    renderWithTheme(
      <CraftEssenceSelectDialog
        open
        onOpenChange={vi.fn()}
        onSelect={vi.fn()}
        craftEssences={ces}
        ownedCeIds={summary.ownedCeIds}
      />,
    );
    expect(await screen.findByText("迦勒底午餐时光")).toBeVisible();
    expect(screen.getByText("未持有礼装")).toBeVisible();

    await user.click(screen.getByRole("checkbox", { name: /仅显示已持有/ }));
    expect(screen.getByText("迦勒底午餐时光")).toBeVisible();
    expect(screen.queryByText("未持有礼装")).not.toBeInTheDocument();
  });
});
