/** 星之年鉴的数据，全部由后端算好；前端只画。对应 Rust 的 chaldea_account::year_review::YearReview。 */
export interface YearReviewLuck { rate: number; grade: string }
export interface YearReviewBanner { name: string; pulls: number; got: number; portrait: string | null }
export interface YearReviewGrand { label: string; count: number; portrait: string | null }
export interface YearReview {
  year: number;
  /** 入坑满几年；不满一年是 0。 */
  years: number;
  name: string | null;
  level: number | null;
  joined: { year: number; month: number; day: number } | null;
  loginDays: number | null;
  /** 当年召唤次数，不含友情点。 */
  pulls: number;
  /** 当年查实的五星从者数。 */
  fiveStars: number;
  luck: YearReviewLuck | null;
  lifePulls: number;
  lifeFiveStars: number;
  lifeLuck: YearReviewLuck | null;
  banners: YearReviewBanner[];
  /** 还没有年初底数时，戴冠战和柱子战只有历年累计。 */
  questsLifetime: boolean;
  grandTotal: number;
  grand: YearReviewGrand[];
  pillarTotal: number;
  pillars: { name: string; count: number }[];
  roster: { owned: number; fiveStars: number; level120: number; level100: number; bond10: number; bond15: number };
  capturedAt: number;
}
/** 旧存档里没有召唤记录时是 needsSync，再点一次「同步迦勒底」即可。 */
export type YearReviewResult = { status: "needsSync" } | { status: "ready"; review: YearReview };
