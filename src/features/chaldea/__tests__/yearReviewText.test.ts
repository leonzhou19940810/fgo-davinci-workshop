import { describe, expect, it } from "vitest";
import type { YearReview } from "../../../types/yearReview";
import { capturedDate, chineseCount, segmentsText, yearReviewCopy, yearsPhrase } from "../yearReviewText";
import { yearReview } from "./fixtures";

const copyOf = (patch: Partial<YearReview> = {}) => yearReviewCopy({ ...yearReview, ...patch });

describe("中文年数", () => {
  it("reads years the way players say them", () => {
    expect([1, 2, 3, 9, 10, 11, 12, 20, 22, 99].map(chineseCount)).toEqual(["一", "两", "三", "九", "十", "十一", "十二", "二十", "二十二", "九十九"]);
    expect(yearsPhrase(10)).toBe("十年");
    expect(yearsPhrase(2)).toBe("两年");
    expect(yearsPhrase(11)).toBe("十一年");
    expect(yearsPhrase(0)).toBe("入坑至今");
  });
});

describe("星之年鉴文案", () => {
  it("assembles every line of the finished design", () => {
    const copy = copyOf();
    expect(copy.eyebrow).toBe("CHALDEA RECORD 2026");
    expect(copy.title).toBe("星之年鉴");
    expect(copy.player?.text).toBe("模拟御主　Lv.170");
    expect(copy.joined && [copy.joined.year, copy.joined.month, copy.joined.day]).toEqual(["2016", "10", "1"]);
    expect(copy.joined && segmentsText(copy.joined.line)).toBe("加入迦勒底，累计登录 3,001 天");
    expect(copy.pulls).toBe("2,400");
    expect(copy.pullsCaption).toBe("今年的召唤次数");
    expect(segmentsText(copy.fiveStars)).toBe("五星从者 30 位");
    expect(copy.luck).toEqual([
      { label: "今年", grade: "酋长", rate: "出货率 0.77%" },
      { label: "十年", grade: "非酋", rate: "出货率 0.92%" },
    ]);
    expect(copy.banners.map(banner => [banner.pulls, banner.name, banner.got])).toEqual([["479 抽", "Ｕ－奥尔加玛丽", "出 6 位"], ["330 抽", "太公望", ""]]);
    expect(segmentsText(copy.life)).toBe("十年一共 20,100 抽　五星 201 位");
    expect(copy.grand && segmentsText(copy.grand.line)).toBe("冠位钻研战 1,779 次");
    expect(copy.grand?.classes.map(item => item.count)).toEqual(["295", "1,484"]);
    expect(copy.pillars && segmentsText(copy.pillars.line)).toBe("柱子战 701 次");
    expect(copy.roster.map(item => item.label)).toEqual(["灵基持有", "五星从者", "120 级", "100 级以上", "十羁绊以上", "十五羁绊"]);
    expect(copy.roster.map(item => item.value)).toEqual(["366", "116", "12", "18", "90", "9"]);
    expect(copy.ending).toBe("十年了，藤丸立香，辛苦啦");
    expect(copy.footer).toEqual(["数据来自迦勒底同步 · 2026.12.28 · 达·芬奇工房", "统计思路参考 Chaldea（chaldea-center）"]);
  });

  it("writes 入坑至今 and drops the years from the ending before the first anniversary", () => {
    const copy = copyOf({ years: 0 });
    expect(copy.luck[1].label).toBe("入坑至今");
    expect(segmentsText(copy.life)).toBe("入坑至今一共 20,100 抽　五星 201 位");
    expect(copy.ending).toBe("藤丸立香，辛苦啦");
    expect(copyOf({ years: 2 }).ending).toBe("两年了，藤丸立香，辛苦啦");
  });

  it("leaves out the parts that have no data", () => {
    const copy = copyOf({ joined: null, luck: null, banners: [], grandTotal: 0, pillarTotal: 0, pillars: [] });
    expect(copy.joined).toBeNull();
    expect(copy.luck.map(item => item.label)).toEqual(["十年"]);
    expect(copy.banners).toEqual([]);
    expect(copy.grand).toBeNull();
    expect(copy.pillars).toBeNull();
    expect(copyOf({ luck: null, lifeLuck: null }).luck).toEqual([]);
    expect(copyOf({ loginDays: null }).joined?.line).toEqual([{ text: "加入迦勒底" }]);
  });

  it("keeps the player line when only part of it is known", () => {
    expect(copyOf({ name: null }).player?.text).toBe("Lv.170");
    expect(copyOf({ level: null }).player?.text).toBe("模拟御主");
    expect(copyOf({ name: null, level: null }).player).toBeNull();
  });

  it("says so when duels and pillars cannot be split by year", () => {
    const copy = copyOf({ questsLifetime: true });
    expect(copy.grand && segmentsText(copy.grand.line)).toBe("冠位钻研战累计 1,779 次");
    expect(copy.pillars && segmentsText(copy.pillars.line)).toBe("柱子战累计 701 次");
  });

  it("shows at most five pillars, sized against the biggest one shown", () => {
    const items = copyOf().pillars?.items ?? [];
    expect(items.map(item => item.name)).toEqual(["大蛇·冻土", "Ｍ·光谱", "类星体·创世记", "麦哲伦·星路", "马亚尔·永恒"]);
    expect(items[0].ratio).toBe(1);
    expect(items[4].ratio).toBeCloseTo(57 / 215);
  });

  it("dates the footer on the Beijing calendar", () => {
    expect(capturedDate(Date.UTC(2026, 11, 27, 15, 59))).toBe("2026.12.27");
    expect(capturedDate(Date.UTC(2026, 11, 27, 16, 0))).toBe("2026.12.28");
  });
});
