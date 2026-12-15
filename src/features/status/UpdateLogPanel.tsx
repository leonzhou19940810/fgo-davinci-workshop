import { Cross1Icon } from "@radix-ui/react-icons";
import { Box, Button, Flex, IconButton, Text } from "@radix-ui/themes";
import { forkAttribution } from "../../config/forkAttribution";
import { openExternalUrl } from "../../tauri";
import type { ApplicationUpdateInfo } from "../../types/applicationUpdate";
import { UpdateLogMarkdown } from "./UpdateLogMarkdown";

interface UpdateLogPanelProps {
  update: ApplicationUpdateInfo;
  checking: boolean;
  installing: boolean;
  progress?: string | null;
  onInstall?: () => void;
  error?: string | null;
  onClose: () => void;
}

export function UpdateLogPanel({
  update, checking, installing, progress, onInstall, error, onClose,
}: UpdateLogPanelProps) {
  const { currentVersion, version } = update;
  const body = update.body?.trim();
  const normalizedBody = body?.toLowerCase();
  const normalizedVersion = version.toLowerCase();
  const isPlaceholderNotes =
    normalizedBody === `mash ${normalizedVersion}` ||
    normalizedBody === `davinci ${normalizedVersion}` ||
    normalizedBody === `${forkAttribution.forkDisplayName.toLowerCase()} ${normalizedVersion}`;

  return (
    <Box role="region" aria-label="更新日志" className="operation-log-panel">
      <Flex align="center" justify="between" className="operation-log-header">
        <Text size="1" weight="bold">更新日志</Text>
        <Flex align="center" gap="3">
          {update.canInstall && (
            <Button size="1" disabled={checking || installing} onClick={onInstall}>
              {installing ? progress ?? "更新中…" : "立即更新"}
            </Button>
          )}
          <Button size="1" variant="soft"
            onClick={() => void openExternalUrl(update.releaseUrl).catch(console.error)}>
            前往 GitHub Release ↗
          </Button>
          <IconButton variant="ghost" color="gray" aria-label="关闭更新日志" onClick={onClose}>
            <Cross1Icon width={15} height={15} />
          </IconButton>
        </Flex>
      </Flex>
      <Box className="update-log-content">
        <Text as="p" size="2" weight="bold">{forkAttribution.forkDisplayName} {version} 已可用，当前版本为 {currentVersion}。</Text>
        {body && !isPlaceholderNotes
          ? <UpdateLogMarkdown body={body} />
          : <Text as="p" size="2" color="gray" mt="2">该版本暂无更新说明。</Text>}
        {error && <Text as="p" size="2" color="red" mt="2" role="alert">更新失败：{error}</Text>}
      </Box>
    </Box>
  );
}
