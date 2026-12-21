import forkAlipayQr from "../../src-tauri/resources/images/sponsorship/fork-alipay.png";
import forkWechatQr from "../../src-tauri/resources/images/sponsorship/fork-wechat.png";

export interface ForkAttributionConfig {
  forkDisplayName: string;
  forkSubtitle: string;
  forkRepoUrl: string;
  forkIssuesUrl: string;
  forkDiscussionsUrl: string;
  forkFeedbackFormUrl: string;
  forkGuideUrl: string;
  forkTutorialVideoUrl: string;
  maintainerLabel: string;
  maintainerNote: string;
  /**
   * Drop custom QR images into `src-tauri/resources/images/sponsorship/`
   * (e.g. `fork-wechat.png` / `fork-alipay.png`), import them here, and assign them below.
   */
  maintainerWechatQr: string | null;
  maintainerAlipayQr: string | null;
  upstreamName: string;
  upstreamAuthor: string;
  upstreamRepoUrl: string;
  licenseSummary: string;
}

export const forkAttribution: ForkAttributionConfig = {
  forkDisplayName: "达·芬奇工房",
  forkSubtitle: "DaVinci · 基于 Mash（MIT）二次开发",
  forkRepoUrl: "https://github.com/leonzhou19940810/fgo-davinci-workshop",
  forkIssuesUrl: "https://github.com/leonzhou19940810/fgo-davinci-workshop/issues/new/choose",
  forkDiscussionsUrl: "https://github.com/leonzhou19940810/fgo-davinci-workshop/discussions",
  forkFeedbackFormUrl: "https://kcnxk6y360mv.feishu.cn/share/base/shrcn0OqfgssQ1hTeWyFskEAE1b",
  forkGuideUrl: "https://github.com/leonzhou19940810/fgo-davinci-workshop/blob/main/docs/user-guide.md",
  forkTutorialVideoUrl: "https://www.bilibili.com/video/BV1ixCyzLEsg",
  maintainerLabel: "Leon",
  maintainerNote:
    "达·芬奇工房（DaVinci）基于开源项目 Mash（MIT 协议）二次开发，重点增强国服第 2 部第 1 章～奏章Ⅳ 14 章 178 关 0 AP 自由关卡首通连清、主线物语 0 AP 剧情清理、LB7 九层地图自动切层与 Alas 式排程控制体验。",
  maintainerWechatQr: forkWechatQr,
  maintainerAlipayQr: forkAlipayQr,
  upstreamName: "Mash",
  upstreamAuthor: "ZaiZheTingDun",
  upstreamRepoUrl: "https://github.com/ZaiZheTingDun/mash-app",
  licenseSummary:
    "达·芬奇工房新增与整体分发采用 MIT + NO CLAUDE License（MITNC-1.0），上游 Mash 原有部分完整保留原作者 ZaiZheTingDun 的 MIT 版权声明；应用底层同时包含 Apache-2.0、OFL 等第三方开源组件。",
};
