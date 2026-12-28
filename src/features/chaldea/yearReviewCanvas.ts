import type { YearReview } from "../../types/yearReview";
import { yearReviewCopy, type YearReviewCopy, type YearReviewSegment } from "./yearReviewText";

/**
 * 星之年鉴长图。宽 1080，高度随有数据的段落累加。
 *
 * Cormorant Garamond 默认是旧式数字（3、4、7、9 会下沉）。Canvas 没有
 * font-variant-numeric，但 Chromium 与 WebKit 在画布挂在文档上时都会沿用
 * 画布元素 CSS 的数字样式，所以绘制前给画布设 lining-nums，且保证它在文档里。
 */
export const YEAR_REVIEW_WIDTH = 1080;

const CENTER = YEAR_REVIEW_WIDTH / 2;
const NUMERIC = "\"Cormorant Garamond Variable\"";
const CJK = "\"Songti SC\", \"Source Han Serif SC\", \"Noto Serif CJK SC\", \"STZhongsong\", \"SimSun\", serif";
const MIXED = `${NUMERIC}, ${CJK}`;
const mixed = (size: number, weight = 400) => `${weight} ${size}px ${MIXED}`;
const chinese = (size: number, weight = 900) => `${weight} ${size}px ${CJK}`;

const COLOR = {
  ground: "#070b24",
  frame: "#b59655",
  frameDots: "rgba(181, 150, 85, 0.533)",
  portraitEdge: "#d9b667",
  portraitGlow: "rgba(242, 201, 107, 0.267)",
  eyebrow: "#c9b077",
  body: "#efe3c4",
  label: "#d9ccab",
  figure: "#fff1c6",
  big: "#fff6da",
  bigGlow: "rgba(242, 201, 107, 0.467)",
  footer: "#a9966a",
  panel: "rgba(255, 255, 255, 0.031)",
  dateCell: "rgba(255, 255, 255, 0.039)",
};
const TITLE_GOLD: [number, string][] = [[0.18, "#fffbe9"], [0.55, "#f0cf82"], [1, "#b98a35"]];
const HEADING_GOLD: [number, string][] = [[0.2, "#fffbe9"], [0.6, "#efcb7c"], [1, "#b98a35"]];

type Ctx = CanvasRenderingContext2D;
type Paint = (ctx: Ctx) => void;
type Images = Map<string, HTMLImageElement>;

interface Fitted { font: string; text: string; scale: number }

function spacedWidth(ctx: Ctx, text: string, spacing: number) {
  return ctx.measureText(text).width + spacing * [...text].length;
}

/** 逐字加字距，和 CSS letter-spacing 一样每个字后面都留一份。 */
function drawSpaced(ctx: Ctx, text: string, left: number, baseline: number, spacing: number) {
  if (!spacing) { ctx.fillText(text, left, baseline); return; }
  let x = left;
  for (const char of text) {
    ctx.fillText(char, x, baseline);
    x += ctx.measureText(char).width + spacing;
  }
}

/** 先缩字号，到下限还放不下再省略 text 的结尾（suffix 原样保留）。 */
function fit(ctx: Ctx, text: string, font: (size: number) => string, size: number, min: number, maxWidth: number, spacing = 0, suffix = ""): Fitted {
  for (let current = size; current >= min; current -= 1) {
    ctx.font = font(current);
    const scale = current / size;
    if (spacedWidth(ctx, text + suffix, spacing * scale) <= maxWidth) return { font: font(current), text: text + suffix, scale };
  }
  ctx.font = font(min);
  const scale = min / size;
  const chars = [...text];
  while (chars.length > 1 && spacedWidth(ctx, `${chars.join("")}…${suffix}`, spacing * scale) > maxWidth) chars.pop();
  return { font: font(min), text: `${chars.join("")}…${suffix}`, scale };
}

interface TextStyle { font: (size: number) => string; size: number; min?: number; maxWidth?: number; color: string | CanvasGradient; spacing?: number; balance?: boolean; suffix?: string }

/** 居中写一行。balance 对应定稿里的 padding-left 补偿：字距只算字与字之间，视觉上正居中。 */
function centered(ctx: Ctx, text: string, centerX: number, baseline: number, style: TextStyle) {
  const spacing = style.spacing ?? 0;
  const fitted = fit(ctx, text, style.font, style.size, style.min ?? style.size, style.maxWidth ?? Infinity, spacing, style.suffix);
  ctx.font = fitted.font;
  ctx.fillStyle = style.color;
  const gap = spacing * fitted.scale;
  const width = spacedWidth(ctx, fitted.text, gap);
  drawSpaced(ctx, fitted.text, centerX - width / 2 + (style.balance ? gap / 2 : 0), baseline, gap);
}

/** 「累计登录 3,218 天」：普通字 32px，数字 600 54px，数字两侧各留 8px。 */
function segments(ctx: Ctx, parts: YearReviewSegment[], baseline: number) {
  const fontOf = (part: YearReviewSegment) => part.strong ? mixed(54, 600) : mixed(32);
  const widths = parts.map(part => {
    ctx.font = fontOf(part);
    return ctx.measureText(part.text).width + (part.strong ? 16 : 0);
  });
  let x = CENTER - widths.reduce((sum, width) => sum + width, 0) / 2;
  parts.forEach((part, index) => {
    ctx.font = fontOf(part);
    ctx.fillStyle = part.strong ? COLOR.figure : COLOR.label;
    ctx.fillText(part.text, x + (part.strong ? 8 : 0), baseline);
    x += widths[index];
  });
}

function verticalGold(ctx: Ctx, top: number, height: number, stops: [number, string][]) {
  const gradient = ctx.createLinearGradient(0, top, 0, top + height);
  for (const [offset, color] of stops) gradient.addColorStop(offset, color);
  return gradient;
}

function roundedRect(ctx: Ctx, x: number, y: number, width: number, height: number, radius: number) {
  ctx.beginPath();
  ctx.moveTo(x + radius, y);
  ctx.arcTo(x + width, y, x + width, y + height, radius);
  ctx.arcTo(x + width, y + height, x, y + height, radius);
  ctx.arcTo(x, y + height, x, y, radius);
  ctx.arcTo(x, y, x + width, y, radius);
  ctx.closePath();
}

/** 立绘：边框算在尺寸里，图片按 cover 裁进框内；没有图时只画同尺寸的描边空框。 */
function portrait(ctx: Ctx, image: HTMLImageElement | undefined, x: number, y: number, width: number, height: number, edge: number, glow: boolean) {
  if (glow) {
    ctx.save();
    ctx.beginPath();
    ctx.rect(x - 80, y - 80, width + 160, height + 160);
    ctx.rect(x, y, width, height);
    ctx.clip("evenodd");
    ctx.shadowColor = COLOR.portraitGlow;
    ctx.shadowBlur = 34;
    ctx.fillStyle = COLOR.ground;
    ctx.fillRect(x, y, width, height);
    ctx.restore();
  }
  if (image) {
    const innerW = width - edge * 2;
    const innerH = height - edge * 2;
    const scale = Math.max(innerW / image.naturalWidth, innerH / image.naturalHeight);
    const sw = innerW / scale;
    const sh = innerH / scale;
    ctx.drawImage(image, (image.naturalWidth - sw) / 2, (image.naturalHeight - sh) / 2, sw, sh, x + edge, y + edge, innerW, innerH);
  }
  ctx.strokeStyle = COLOR.portraitEdge;
  ctx.lineWidth = edge;
  ctx.strokeRect(x + edge / 2, y + edge / 2, width - edge, height - edge);
}

/** 柱子战的光球：定稿是方块上的 radial-gradient（farthest-corner）再裁成圆。 */
function orb(ctx: Ctx, centerX: number, bottom: number, size: number) {
  const radius = size / 2;
  const centerY = bottom - radius;
  const gradient = ctx.createRadialGradient(centerX, centerY, 0, centerX, centerY, size * Math.SQRT1_2);
  gradient.addColorStop(0, "#ffffff");
  gradient.addColorStop(0.22, "#ffe7a6");
  gradient.addColorStop(0.5, "rgba(217, 165, 62, 0.4)");
  gradient.addColorStop(0.72, "rgba(217, 165, 62, 0)");
  gradient.addColorStop(1, "rgba(217, 165, 62, 0)");
  ctx.fillStyle = gradient;
  ctx.beginPath();
  ctx.arc(centerX, centerY, radius, 0, Math.PI * 2);
  ctx.fill();
}

const SKY: { x: number; y: number; rx: number; ry: number; rgb: string; alpha: number }[] = [
  { x: 0.18, y: 0.12, rx: 900, ry: 620, rgb: "27, 47, 122", alpha: 0.533 },
  { x: 0.9, y: 0.46, rx: 1000, ry: 800, rgb: "38, 48, 122", alpha: 0.467 },
  { x: 0.2, y: 0.84, rx: 900, ry: 700, rgb: "23, 58, 125", alpha: 0.467 },
];

function background(ctx: Ctx, height: number) {
  ctx.fillStyle = COLOR.ground;
  ctx.fillRect(0, 0, YEAR_REVIEW_WIDTH, height);
  for (const glow of [...SKY].reverse()) {
    const cx = glow.x * YEAR_REVIEW_WIDTH;
    const cy = glow.y * height;
    const squash = glow.ry / glow.rx;
    ctx.save();
    ctx.translate(cx, cy);
    ctx.scale(1, squash);
    const gradient = ctx.createRadialGradient(0, 0, 0, 0, 0, glow.rx);
    gradient.addColorStop(0, `rgba(${glow.rgb}, ${glow.alpha})`);
    gradient.addColorStop(0.7, `rgba(${glow.rgb}, 0)`);
    gradient.addColorStop(1, `rgba(${glow.rgb}, 0)`);
    ctx.fillStyle = gradient;
    ctx.fillRect(-cx, -cy / squash, YEAR_REVIEW_WIDTH, height / squash);
    ctx.restore();
  }
  // 固定种子的星点：同样的高度每次都画在同样的位置。
  let seed = 7;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  for (let index = 0; index < height / 2.6; index += 1) {
    ctx.globalAlpha = 0.15 + random() * 0.75;
    ctx.fillStyle = random() > 0.75 ? "#ffe7a6" : "#8fb0ff";
    const radius = random() * random() * 3.4 + 0.4;
    ctx.beginPath();
    ctx.arc(random() * YEAR_REVIEW_WIDTH, random() * height, radius, 0, Math.PI * 2);
    ctx.fill();
  }
  ctx.globalAlpha = 1;
}

function frame(ctx: Ctx, height: number) {
  ctx.strokeStyle = COLOR.frame;
  ctx.lineWidth = 2;
  ctx.strokeRect(23, 23, YEAR_REVIEW_WIDTH - 46, height - 46);
  ctx.strokeStyle = COLOR.frameDots;
  ctx.setLineDash([2, 2]);
  ctx.strokeRect(35, 35, YEAR_REVIEW_WIDTH - 70, height - 70);
  ctx.setLineDash([]);
}

/** 排版：按定稿的盒子高度往下走，记下每段的画法，最后才知道总高。 */
function layout(copy: YearReviewCopy, images: Images) {
  const paints: Paint[] = [];
  let y = 112;
  let pendingMargin = 0;
  const space = (margin: number) => { y += Math.max(pendingMargin, margin); pendingMargin = 0; };
  const image = (src: string | null) => (src ? images.get(src) : undefined);

  const heading = (title: string) => {
    y += 82;
    const top = y;
    paints.push(ctx => centered(ctx, title, CENTER, top + 62, { font: chinese, size: 68, color: verticalGold(ctx, top, 81.6, HEADING_GOLD), spacing: 16.32, balance: true }));
    y += 81.6;
    const rule = y + 14;
    paints.push(ctx => {
      const gradient = ctx.createLinearGradient(202.56, 0, 877.44, 0);
      gradient.addColorStop(0, "rgba(217, 182, 103, 0)");
      gradient.addColorStop(0.3, "#d9b667");
      gradient.addColorStop(0.5, "#fff4cf");
      gradient.addColorStop(0.7, "#d9b667");
      gradient.addColorStop(1, "rgba(217, 182, 103, 0)");
      ctx.fillStyle = gradient;
      ctx.fillRect(202.56, rule, 674.88, 1);
    });
    y += 49;
  };
  const line = (parts: YearReviewSegment[]) => {
    const top = y;
    const strong = parts.some(part => part.strong);
    paints.push(ctx => segments(ctx, parts, top + (strong ? 44 : 38.2)));
    y += strong ? 62 : 56;
  };

  // 页眉
  paints.push(ctx => centered(ctx, copy.eyebrow, CENTER, 137, { font: size => mixed(size, 500), size: 27, color: COLOR.eyebrow, spacing: 13.5 }));
  paints.push(ctx => centered(ctx, copy.title, CENTER, 262, { font: chinese, size: 132, color: verticalGold(ctx, 145, 151.8, TITLE_GOLD), spacing: 13.2, balance: true }));
  y = 296.8;
  if (copy.player) {
    const player = copy.player;
    paints.push(ctx => centered(ctx, player.name, CENTER, 330.8, { font: mixed, size: 32, min: 22, maxWidth: 760, color: COLOR.label, suffix: player.suffix }));
    y += 45;
  }
  y += 20;

  // 起点
  if (copy.joined) {
    const joined = copy.joined;
    heading("起点");
    const top = y;
    paints.push(ctx => {
      ctx.font = mixed(42);
      const items = [...[...joined.year].map(digit => ({ digit, width: 66 })), { unit: "年" }, ...[...joined.month].map(digit => ({ digit, width: 66 })), { unit: "月" }, ...[...joined.day].map(digit => ({ digit, width: 66 })), { unit: "日" }]
        .map(item => ("unit" in item ? { text: item.unit, cell: false, width: ctx.measureText(item.unit).width } : { text: item.digit, cell: true, width: item.width }));
      let x = CENTER - (items.reduce((sum, item) => sum + item.width, 0) + 12 * (items.length - 1)) / 2;
      for (const item of items) {
        if (item.cell) {
          roundedRect(ctx, x + 1, top + 1, 64, 106, 8);
          ctx.fillStyle = COLOR.dateCell;
          ctx.fill();
          ctx.strokeStyle = COLOR.frame;
          ctx.lineWidth = 2;
          ctx.stroke();
          centered(ctx, item.text, x + 33, top + 77, { font: size => mixed(size, 600), size: 74, color: COLOR.figure });
        } else {
          ctx.font = mixed(42);
          ctx.fillStyle = COLOR.body;
          ctx.fillText(item.text, x, top + 69.3);
        }
        x += item.width + 12;
      }
    });
    y += 108 + 20;
    line(joined.line);
  }

  // 召唤
  heading("召唤");
  {
    const top = y;
    paints.push(ctx => {
      ctx.save();
      ctx.shadowColor = COLOR.bigGlow;
      ctx.shadowBlur = 34;
      centered(ctx, copy.pulls, CENTER, top + 141, { font: size => mixed(size, 600), size: 172, min: 96, maxWidth: 900, color: COLOR.big });
      ctx.restore();
    });
    y += 172;
    line([{ text: copy.pullsCaption }]);
    line(copy.fiveStars);
  }
  if (copy.luck.length) {
    space(30);
    const top = y;
    const boxes = copy.luck;
    paints.push(ctx => {
      const left = CENTER - (boxes.length * 300 + (boxes.length - 1) * 40) / 2;
      boxes.forEach((box, index) => {
        const x = left + index * 340;
        ctx.fillStyle = COLOR.panel;
        ctx.fillRect(x, top, 300, 223.9);
        ctx.strokeStyle = COLOR.frame;
        ctx.lineWidth = 1;
        ctx.strokeRect(x + 0.5, top + 0.5, 299, 222.9);
        centered(ctx, box.label, x + 150, top + 53, { font: size => mixed(size, 500), size: 28, min: 20, maxWidth: 270, color: COLOR.label });
        centered(ctx, box.grade, x + 150, top + 139, { font: chinese, size: 74, min: 36, maxWidth: 270, color: COLOR.figure, spacing: 8.88, balance: true });
        centered(ctx, box.rate, x + 150, top + 192.9, { font: size => mixed(size, 500), size: 28, min: 20, maxWidth: 270, color: COLOR.label });
      });
    });
    y += 223.9;
    pendingMargin = 6;
  }
  if (copy.banners.length) {
    space(38);
    const top = y;
    const banners = copy.banners;
    paints.push(ctx => {
      const left = CENTER - (banners.length * 210 + (banners.length - 1) * 16) / 2;
      banners.forEach((banner, index) => {
        const center = left + index * 226 + 105;
        portrait(ctx, image(banner.portrait), center - 74, top, 148, 375, 2, true);
        centered(ctx, banner.pulls, center, top + 434, { font: size => mixed(size, 600), size: 52, min: 32, maxWidth: 210, color: COLOR.figure });
        centered(ctx, banner.name, center, top + 472.15, { font: mixed, size: 26, min: 18, maxWidth: 210, color: COLOR.label });
        if (banner.got) centered(ctx, banner.got, center, top + 508.55, { font: mixed, size: 26, min: 18, maxWidth: 210, color: COLOR.label });
      });
    });
    y += 519;
  }
  space(30);
  line(copy.life);

  // 戴冠
  if (copy.grand) {
    const grand = copy.grand;
    heading("戴冠");
    y -= 12;
    line(grand.line);
    y += 8;
    const top = y;
    paints.push(ctx => {
      const column = (912 - 8 * 9) / 9;
      const left = CENTER - (grand.classes.length * column + (grand.classes.length - 1) * 9) / 2;
      grand.classes.forEach((item, index) => {
        const center = left + index * (column + 9) + column / 2;
        portrait(ctx, image(item.portrait), center - 46, top, 92, 233, 1, false);
        centered(ctx, item.count, center, top + 281, { font: size => mixed(size, 600), size: 45, min: 28, maxWidth: column + 8, color: COLOR.figure });
        centered(ctx, item.label, center, top + 317.04, { font: mixed, size: 22, min: 15, maxWidth: column + 8, color: COLOR.label });
      });
    });
    y += 324;
  }

  // 终章
  if (copy.pillars) {
    const pillars = copy.pillars;
    heading("终章");
    y -= 12;
    line(pillars.line);
    y += 20;
    const bottom = y + 308.4;
    paints.push(ctx => {
      const left = CENTER - (pillars.items.length * 182.4) / 2;
      pillars.items.forEach((item, index) => {
        const center = left + index * 182.4 + 91.2;
        orb(ctx, center, bottom - 135.1, 40 + 133.3 * item.ratio);
        centered(ctx, item.count, center, bottom - 50.1, { font: size => mixed(size, 600), size: 84, min: 48, maxWidth: 176, color: COLOR.figure });
        centered(ctx, item.name, center, bottom - 9.07, { font: mixed, size: 26, min: 18, maxWidth: 176, color: COLOR.label });
      });
    });
    y = bottom;
  }

  // 从者
  heading("从者");
  {
    const top = y;
    paints.push(ctx => copy.roster.forEach((item, index) => {
      const center = 236 + (index % 3) * 304;
      const row = top + Math.floor(index / 3) * 158;
      centered(ctx, item.value, center, row + 75, { font: size => mixed(size, 600), size: 92, min: 56, maxWidth: 296, color: COLOR.figure });
      centered(ctx, item.label, center, row + 122, { font: mixed, size: 28, color: COLOR.label });
    }));
    y += 290;
  }

  // 结尾与页脚
  y += 86;
  const ending = y;
  paints.push(ctx => centered(ctx, copy.ending, CENTER, ending + 49, { font: chinese, size: 46, min: 30, maxWidth: 900, color: COLOR.figure, spacing: 5.52 }));
  y += 65 + 26;
  const footer = y;
  paints.push(ctx => copy.footer.forEach((text, index) => centered(ctx, text, CENTER, footer + 22 + index * 29, { font: mixed, size: 21, min: 16, maxWidth: 900, color: COLOR.footer })));
  y += 29 * copy.footer.length + 70;

  return { height: Math.ceil(y), paints };
}

async function loadFonts() {
  const fonts = typeof document === "undefined" ? undefined : document.fonts;
  if (!fonts) return;
  const sample = "0123456789,.%Lv CHALDEA RECORD";
  await Promise.all([
    ...[500, 600].map(weight => fonts.load(`${weight} 54px ${NUMERIC}`, sample)),
    ...[400, 600, 900].map(weight => fonts.load(chinese(32, weight), "星之年鉴")),
  ].map(promise => promise.catch(() => [])));
  await fonts.ready;
}

async function decode(src: string): Promise<[string, HTMLImageElement] | null> {
  const image = new Image();
  image.src = src;
  try {
    await image.decode();
    return [src, image];
  } catch {
    return null;
  }
}

/** 画星之年鉴。画布会被设为 1080 × 内容高度；立绘解码失败按空框画。 */
export async function drawYearReview(canvas: HTMLCanvasElement, review: YearReview): Promise<{ width: number; height: number }> {
  const copy = yearReviewCopy(review);
  const sources = [...copy.banners.map(item => item.portrait), ...(copy.grand?.classes.map(item => item.portrait) ?? [])]
    .filter((src): src is string => Boolean(src));
  const [, decoded] = await Promise.all([loadFonts(), Promise.all([...new Set(sources)].map(decode))]);
  const images: Images = new Map(decoded.filter((entry): entry is [string, HTMLImageElement] => entry !== null));

  canvas.style.setProperty("font-variant-numeric", "lining-nums");
  canvas.style.setProperty("font-feature-settings", "\"lnum\" 1");
  let host: HTMLDivElement | null = null;
  if (!canvas.isConnected) {
    host = document.createElement("div");
    host.style.cssText = "position:fixed;left:-20000px;top:0;width:0;height:0;overflow:hidden";
    host.append(canvas);
    document.body.append(host);
  }
  try {
    const context = canvas.getContext("2d");
    if (!context) throw new Error("无法生成图片");
    const { height, paints } = layout(copy, images);
    canvas.width = YEAR_REVIEW_WIDTH;
    canvas.height = height;
    context.textAlign = "left";
    context.textBaseline = "alphabetic";
    background(context, height);
    for (const paint of paints) paint(context);
    frame(context, height);
    return { width: YEAR_REVIEW_WIDTH, height };
  } finally {
    if (host) { canvas.remove(); host.remove(); }
  }
}

/** 给 save_year_review 的 PNG：不带 data: 前缀的 base64。 */
export function yearReviewPng(canvas: HTMLCanvasElement): string {
  return canvas.toDataURL("image/png").replace(/^data:image\/png;base64,/, "");
}
