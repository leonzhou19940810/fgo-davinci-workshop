import { useEffect, useState } from "react";
import { Button, Checkbox, Flex, Spinner, Text } from "@radix-ui/themes";
import { invoke } from "../../tauri";
import type { ResourceStorageInfo, ResourceStorageMode } from "../../types/assets";

interface Props {
  disabled: boolean;
  moving: boolean;
  onMoving: (moving: boolean) => void;
  onChanged: () => Promise<void>;
}

function formatSize(bytes: number) {
  if (bytes === 0) return "0 B";
  if (bytes >= 1024 ** 3) return (bytes / 1024 ** 3).toFixed(2) + " GB";
  if (bytes < 1024 ** 2) return Math.ceil(bytes / 1024) + " KB";
  return (bytes / 1024 ** 2).toFixed(1) + " MB";
}

export function ResourceStorageSettings({ disabled, moving, onMoving, onChanged }: Props) {
  const [info, setInfo] = useState<ResourceStorageInfo | null>(null);
  const [migrate, setMigrate] = useState(true);
  const [error, setError] = useState("");
  useEffect(() => {
    if (disabled || moving) return;
    let active = true;
    void invoke<ResourceStorageInfo>("get_resource_storage_info")
      .then((value) => { if (active) setInfo(value); })
      .catch((err) => { if (active) setError(String(err)); });
    return () => { active = false; };
  }, [disabled, moving]);

  async function change(mode: ResourceStorageMode) {
    onMoving(true);
    setError("");
    try {
      const result = await invoke<ResourceStorageInfo | null>("set_resource_storage_root", {
        mode, migrateExisting: migrate,
      });
      if (result) {
        setInfo(result);
        if (result.warning) setError(result.warning);
        await onChanged();
      }
    } catch (err) {
      setError(String(err));
    } finally {
      onMoving(false);
    }
  }

  const busy = disabled || moving;
  return (
    <Flex direction="column" gap="2" minWidth="0" className="setup-requirement">
      <Flex align="center" justify="between" gap="2" wrap="wrap">
        <Text size="2" weight="bold">资源存储位置</Text>
        {info && <Text size="1" color="gray">
          素材包 {formatSize(info.assetsBytes)} · CV 运行时 {formatSize(info.runtimeBytes)}
        </Text>}
      </Flex>
      {info && <Text size="2" truncate title={info.effectiveRoot}>{info.effectiveRoot}</Text>}
      <Flex align="center" gap="2" wrap="wrap">
        <Button size="1" variant="soft" disabled={busy} onClick={() => change("custom")}>
          选择文件夹
        </Button>
        {info?.installDir && (
          <Button size="1" variant="soft" title={info.installDir}
            disabled={busy || info.installDir === info.effectiveRoot} onClick={() => change("installDir")}>
            放到安装目录
          </Button>
        )}
        {info?.isCustom && (
          <Button size="1" variant="soft" color="gray" title={info.defaultRoot}
            disabled={busy} onClick={() => change("default")}>
            恢复默认位置
          </Button>
        )}
        {moving && <><Spinner size="1" /><Text size="1">正在切换位置…</Text></>}
      </Flex>
      <Text size="1" color="gray">
        自选文件夹时，资源存放在 davinci-resources 子目录。选中已有工房标记的资源目录可直接使用。
      </Text>
      <Flex gap="3" align="center" wrap="wrap">
        <Text as="label" size="1">
          <Flex as="span" align="center" gap="1">
            <Checkbox checked={migrate} disabled={busy} onCheckedChange={(checked) => setMigrate(checked === true)} />
            迁移已有资源
          </Flex>
        </Text>
        <Text size="1" color="gray">
          {migrate ? "校验完成后清理旧资源，账号、队伍和设置留在原处。" : "保留原文件，缺少或未通过校验的资源需重新下载或导入。"}
        </Text>
      </Flex>
      {(error || info?.warning) && <Text role="alert" size="1" color="orange">{error || info?.warning}</Text>}
    </Flex>
  );
}
