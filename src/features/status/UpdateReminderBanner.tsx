import { Cross1Icon, UpdateIcon } from "@radix-ui/react-icons";
import { Badge, Button, Flex, IconButton, Text } from "@radix-ui/themes";
import { openExternalUrl } from "../../tauri";
import type { ApplicationUpdateInfo } from "../../types/applicationUpdate";
import { BAIDU_MIRROR, QUARK_MIRROR } from "./downloadMirrors";

interface UpdateReminderBannerProps {
  update: ApplicationUpdateInfo;
  checking: boolean;
  installing: boolean;
  progress: string | null;
  onInstall: () => void;
  onViewLog: () => void;
  onSkip: () => void;
  onLater: () => void;
}

export function UpdateReminderBanner({
  update, checking, installing, progress, onInstall, onViewLog, onSkip, onLater,
}: UpdateReminderBannerProps) {
  const openPage = (url: string) => { void openExternalUrl(url).catch(console.error); };
  const openRelease = () => openPage(update.releaseUrl);
  return (
    <Flex role="region" aria-label="新版本提醒" className="update-reminder-banner"
      align="center" justify="between" wrap="wrap" gap="2">
      <Flex align="center" gap="2" wrap="wrap">
        <UpdateIcon aria-hidden="true" />
        <Text size="2" weight="medium" aria-live="polite">
          发现新版本 v{update.version}（当前 v{update.currentVersion}）
        </Text>
        <Badge color="blue">{update.canInstall ? "应用内一键更新" : "GitHub 仓库新版本"}</Badge>
        {!update.canInstall && (
          <Text size="1" color="gray">
            暂时不能一键更新。可以从网盘下载安装包覆盖安装，或开启代理后重新检查。
          </Text>
        )}
      </Flex>
      <Flex align="center" wrap="wrap" gap="3">
        <Button size="1" disabled={update.canInstall && (checking || installing)}
          onClick={update.canInstall ? onInstall : openRelease}>
          {installing ? progress ?? "更新中…" : update.canInstall ? "立即更新" : "前往 GitHub 下载"}
        </Button>
        {!update.canInstall && <>
          <Button size="1" variant="soft" onClick={() => openPage(QUARK_MIRROR)}>夸克网盘</Button>
          <Button size="1" variant="soft" onClick={() => openPage(BAIDU_MIRROR)}>百度网盘</Button>
        </>}
        <Button size="1" variant="soft" onClick={onViewLog}>查看更新日志</Button>
        {update.canInstall && (
          <Button size="1" variant="ghost" onClick={openRelease}>前往 GitHub</Button>
        )}
        <Button size="1" variant="ghost" color="gray" onClick={onSkip}>跳过此版本</Button>
        <IconButton size="1" variant="ghost" color="gray" aria-label="稍后提醒" title="稍后提醒" onClick={onLater}>
          <Cross1Icon />
        </IconButton>
      </Flex>
    </Flex>
  );
}
