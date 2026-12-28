import type { YearReview, YearReviewLuck } from "../../types/yearReview";

/** 一行里的一段字；strong 的那段用大号衬线数字。 */
export interface YearReviewSegment {
  text: string;
  strong?: boolean;
}

export interface YearReviewCopy {
  eyebrow: string;
  title: string;
  /** text = name + suffix；名字太长时只省略 name，保留等级。 */
  player: { text: string; name: string; suffix: string } | null;
  joined: { year: string; month: string; day: string; line: YearReviewSegment[] } | null;
  pulls: string;
  pullsCaption: string;
  fiveStars: YearReviewSegment[];
  luck: { label: string; grade: string; rate: string }[];
  banners: { pulls: string; name: string; got: string; portrait: string | null }[];
  life: YearReviewSegment[];
  grand: { line: YearReviewSegment[]; classes: { count: string; label: string; portrait: string | null }[] } | null;
  pillars: { line: YearReviewSegment[]; items: { count: string; name: string; ratio: number }[] } | null;
  roster: { value: string; label: string }[];
  ending: string;
  footer: [string, string];
}

/** 终章最多画几根柱子。 */
export const SHOWN_PILLARS = 5;

const DIGITS = "零一二三四五六七八九";

/** 1–99 的中文数字；单独的 2 读作「两」（两年），十几、几十几照常读。 */
export function chineseCount(value: number): string {
  if (!Number.isInteger(value) || value < 0 || value >= 100) return String(value);
  if (value === 2) return "两";
  if (value < 10) return DIGITS[value];
  const tens = Math.floor(value / 10);
  const ones = value % 10;
  return `${tens === 1 ? "" : DIGITS[tens]}十${ones ? DIGITS[ones] : ""}`;
}

/** 「十年」「两年」；不满一年说「入坑至今」。 */
export function yearsPhrase(years: number): string {
  return years >= 1 ? `${chineseCount(years)}年` : "入坑至今";
}

export function formatCount(value: number): string {
  return value.toLocaleString("en-US");
}

export function formatRate(luck: YearReviewLuck): string {
  return `出货率 ${luck.rate.toFixed(2)}%`;
}

/** capturedAt 是毫秒时间戳，按北京时间写成 2026.12.28。 */
export function capturedDate(capturedAt: number): string {
  const day = new Date(capturedAt + 8 * 3600 * 1000);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${day.getUTCFullYear()}.${pad(day.getUTCMonth() + 1)}.${pad(day.getUTCDate())}`;
}

export function segmentsText(segments: YearReviewSegment[]): string {
  return segments.map(segment => segment.text).join(" ");
}

function playerLine(review: YearReview): YearReviewCopy["player"] {
  const name = review.name?.trim() ?? "";
  const level = review.level == null ? "" : `Lv.${review.level}`;
  if (!name && !level) return null;
  const suffix = name && level ? `\u3000${level}` : level;
  return { text: name + suffix, name, suffix };
}

export function yearReviewCopy(review: YearReview): YearReviewCopy {
  const years = yearsPhrase(review.years);
  const shownPillars = review.pillars.slice(0, SHOWN_PILLARS);
  const maxPillar = Math.max(1, ...shownPillars.map(pillar => pillar.count));
  const since = review.questsLifetime ? "累计" : "";
  const luck = [
    review.luck && { label: "今年", luck: review.luck },
    review.lifeLuck && { label: years, luck: review.lifeLuck },
  ].filter((item): item is { label: string; luck: YearReviewLuck } => Boolean(item));
  return {
    eyebrow: `CHALDEA RECORD ${review.year}`,
    title: "星之年鉴",
    player: playerLine(review),
    joined: review.joined && {
      year: String(review.joined.year),
      month: String(review.joined.month),
      day: String(review.joined.day),
      line: review.loginDays == null
        ? [{ text: "加入迦勒底" }]
        : [{ text: "加入迦勒底，累计登录" }, { text: formatCount(review.loginDays), strong: true }, { text: "天" }],
    },
    pulls: formatCount(review.pulls),
    pullsCaption: "今年的召唤次数",
    fiveStars: [{ text: "五星从者" }, { text: formatCount(review.fiveStars), strong: true }, { text: "位" }],
    luck: luck.map(item => ({ label: item.label, grade: item.luck.grade, rate: formatRate(item.luck) })),
    banners: review.banners.map(banner => ({
      pulls: `${formatCount(banner.pulls)} 抽`,
      name: banner.name,
      got: banner.got > 0 ? `出 ${formatCount(banner.got)} 位` : "",
      portrait: banner.portrait,
    })),
    life: [
      { text: `${years}一共` }, { text: formatCount(review.lifePulls), strong: true },
      { text: "抽　五星" }, { text: formatCount(review.lifeFiveStars), strong: true }, { text: "位" },
    ],
    grand: review.grandTotal > 0 ? {
      line: [{ text: `冠位钻研战${since}` }, { text: formatCount(review.grandTotal), strong: true }, { text: "次" }],
      classes: review.grand.map(item => ({ count: formatCount(item.count), label: item.label, portrait: item.portrait })),
    } : null,
    pillars: review.pillarTotal > 0 && shownPillars.length ? {
      line: [{ text: `柱子战${since}` }, { text: formatCount(review.pillarTotal), strong: true }, { text: "次" }],
      items: shownPillars.map(pillar => ({ count: formatCount(pillar.count), name: pillar.name, ratio: Math.max(0, pillar.count) / maxPillar })),
    } : null,
    roster: [
      { value: formatCount(review.roster.owned), label: "灵基持有" },
      { value: formatCount(review.roster.fiveStars), label: "五星从者" },
      { value: formatCount(review.roster.level120), label: "120 级" },
      { value: formatCount(review.roster.level100), label: "100 级以上" },
      { value: formatCount(review.roster.bond10), label: "十羁绊以上" },
      { value: formatCount(review.roster.bond15), label: "十五羁绊" },
    ],
    ending: review.years >= 1 ? `${years}了，藤丸立香，辛苦啦` : "藤丸立香，辛苦啦",
    footer: [`数据来自迦勒底同步 · ${capturedDate(review.capturedAt)} · 达·芬奇工房`, "统计思路参考 Chaldea（chaldea-center）"],
  };
}
