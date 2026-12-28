import { useState } from "react";
import { Badge, Button, Dialog, Flex, IconButton, Separator, Text } from "@radix-ui/themes";
import {
  ChevronDownIcon,
  ChevronUpIcon,
  Cross1Icon,
  ExternalLinkIcon,
  HeartIcon,
} from "@radix-ui/react-icons";
import { forkAttribution } from "../../config/forkAttribution";
import { openExternalUrl } from "../../tauri";
import wechatImage from "../../../src-tauri/resources/images/sponsorship/wechat.png";
import alipayImage from "../../../src-tauri/resources/images/sponsorship/alipay.png";

const CHALDEA_REPO_URL = "https://github.com/chaldea-center/chaldea";

export function SupportAuthorDialog() {
  const [showUpstreamQr, setShowUpstreamQr] = useState(false);
  const hasForkQr = Boolean(
    forkAttribution.maintainerWechatQr || forkAttribution.maintainerAlipayQr,
  );

  return (
    <Dialog.Root
      onOpenChange={(open) => {
        if (!open) setShowUpstreamQr(false);
      }}
    >
      <Dialog.Trigger>
        <Button
          type="button"
          size="1"
          variant="solid"
          color="gray"
          className="status-support-btn"
        >
          <HeartIcon width={12} height={12} />
          <Text size="1">支持作者</Text>
        </Button>
      </Dialog.Trigger>

      <Dialog.Content maxWidth="720px" className="sponsorship-dialog">
        <Dialog.Close>
          <IconButton
            type="button"
            size="1"
            variant="ghost"
            color="gray"
            className="sponsorship-dialog-close"
            aria-label="关闭支持作者"
          >
            <Cross1Icon width={14} height={14} />
          </IconButton>
        </Dialog.Close>
        <Dialog.Title size="4">支持作者</Dialog.Title>
        <Dialog.Description size="2" color="gray">
          {forkAttribution.maintainerNote}
        </Dialog.Description>

        <section className="sponsorship-section" aria-label="支持本分支维护者">
          <Flex align="center" justify="between" gap="2" wrap="wrap" mb="2">
            <Flex align="center" gap="2" wrap="wrap">
              <Text size="3" weight="bold">支持 {forkAttribution.forkDisplayName} 维护者</Text>
              <Badge color="blue" variant="soft">{forkAttribution.maintainerLabel}</Badge>
            </Flex>
            <Flex align="center" gap="2" wrap="wrap">
              <Button
                type="button"
                size="1"
                variant="soft"
                onClick={() => void openExternalUrl(forkAttribution.forkFeedbackFormUrl).catch(console.error)}
              >
                意见反馈
                <ExternalLinkIcon width={12} height={12} />
              </Button>
              <Button
                type="button"
                size="1"
                variant="ghost"
                onClick={() => void openExternalUrl(forkAttribution.forkDiscussionsUrl).catch(console.error)}
              >
                许愿池
                <ExternalLinkIcon width={12} height={12} />
              </Button>
            </Flex>
          </Flex>
          {hasForkQr ? (
            <div className="sponsorship-code-grid">
              {forkAttribution.maintainerWechatQr && (
                <figure className="sponsorship-code-card">
                  <img
                    src={forkAttribution.maintainerWechatQr}
                    alt="微信支持分支维护者二维码"
                    className="sponsorship-code-image"
                  />
                  <figcaption>{forkAttribution.maintainerLabel} · 微信</figcaption>
                </figure>
              )}
              {forkAttribution.maintainerAlipayQr && (
                <figure className="sponsorship-code-card">
                  <img
                    src={forkAttribution.maintainerAlipayQr}
                    alt="支付宝支持分支维护者二维码"
                    className="sponsorship-code-image"
                  />
                  <figcaption>{forkAttribution.maintainerLabel} · 支付宝</figcaption>
                </figure>
              )}
            </div>
          ) : (
            <div className="sponsorship-placeholder-card">
              <Text as="div" size="2" weight="medium">
                分支维护者个人赞赏码尚未配置
              </Text>
              <Text as="p" size="1" color="gray" mt="1" mb="0">
                公开发布前在 <code>src/config/forkAttribution.ts</code> 配置个人微信 / 支付宝收款码即可显示在此区域，不会与原作者收款码混淆。
              </Text>
            </div>
          )}
        </section>

        <Separator size="4" my="4" />

        <section className="sponsorship-section" aria-label="原作者支持与开源致谢">
          <Flex align="center" justify="between" gap="2" wrap="wrap" mb="2">
            <Flex align="center" gap="2" wrap="wrap">
              <Text size="3" weight="bold">原作者支持与开源致谢</Text>
              <Badge color="gray" variant="soft">
                {forkAttribution.upstreamName} · {forkAttribution.upstreamAuthor}
              </Badge>
            </Flex>
            <Flex align="center" gap="2" wrap="wrap">
              <Button
                type="button"
                size="1"
                variant="soft"
                color="gray"
                aria-expanded={showUpstreamQr}
                onClick={() => setShowUpstreamQr((prev) => !prev)}
              >
                {showUpstreamQr ? "收起原作者收款码" : "查看原作者收款码"}
                {showUpstreamQr ? <ChevronUpIcon /> : <ChevronDownIcon />}
              </Button>
              <Button
                type="button"
                size="1"
                variant="ghost"
                onClick={() => void openExternalUrl(forkAttribution.upstreamRepoUrl)}
              >
                上游开源仓库 <ExternalLinkIcon />
              </Button>
            </Flex>
          </Flex>
          <Text as="p" size="2" color="gray" mt="0" mb="2">
            感谢使用，Mash 仍在持续开发中，各位御主也可以访问上游仓库或点击上方「查看原作者收款码」支持原作者（{forkAttribution.upstreamAuthor}），谢谢大家的支持。
          </Text>
          <Text as="p" size="1" color="gray" mt="0" mb={showUpstreamQr ? "3" : "0"}>
            {forkAttribution.licenseSummary}
          </Text>

          {showUpstreamQr && (
            <div className="sponsorship-code-grid sponsorship-code-grid--upstream">
              <figure className="sponsorship-code-card">
                <img
                  src={wechatImage}
                  alt="微信支持作者二维码"
                  className="sponsorship-code-image"
                />
                <figcaption>原作者 · 微信</figcaption>
              </figure>
              <figure className="sponsorship-code-card">
                <img
                  src={alipayImage}
                  alt="支付宝支持作者二维码"
                  className="sponsorship-code-image"
                />
                <figcaption>原作者 · 支付宝</figcaption>
              </figure>
            </div>
          )}
          <Flex align="center" justify="between" gap="2" wrap="wrap" mt="3">
            <Text as="p" size="1" color="gray" my="0">
              年度总结的统计思路参考了 Chaldea（AGPL-3.0），感谢 chaldea-center 开源。
            </Text>
            <Button
              type="button"
              size="1"
              variant="ghost"
              onClick={() => void openExternalUrl(CHALDEA_REPO_URL).catch(console.error)}
            >
              Chaldea 项目 <ExternalLinkIcon />
            </Button>
          </Flex>
        </section>
      </Dialog.Content>
    </Dialog.Root>
  );
}
