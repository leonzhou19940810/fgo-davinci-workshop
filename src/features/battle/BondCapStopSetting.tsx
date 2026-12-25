import { useEffect, useState } from "react";
import { Box, Flex, Switch, Text } from "@radix-ui/themes";
import { invoke } from "../../tauri";
import type { RecognitionSettings } from "../../types/recognition";

/** The stop applies to every team. On CN it lives here, next to the other ways
 * of handling a full bond, instead of in the general settings. */
export function BondCapStopSetting({ disabled, hasUncovered }: {
  disabled: boolean;
  /** Automatic lanterns are on, but someone in the team is not ticked. */
  hasUncovered: boolean;
}) {
  const [stop, setStop] = useState<boolean | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    let live = true;
    void invoke<RecognitionSettings>("get_recognition_settings")
      .then(settings => { if (live) setStop(settings.stopOnBondMaxLevel === true); })
      .catch(e => { if (live) setError(String(e)); });
    return () => { live = false; };
  }, []);
  async function save(value: boolean) {
    setSaving(true); setError("");
    try {
      const saved = await invoke<RecognitionSettings>("set_stop_on_bond_max_level", { value });
      setStop(saved.stopOnBondMaxLevel === true);
    } catch (e) { setError(String(e)); }
    finally { setSaving(false); }
  }
  return <Box>
    <Text as="label" size="2"><Flex align="center" gap="2">
      <Switch checked={stop === true} disabled={disabled || saving || stop === null}
        onCheckedChange={value => void save(value)} />
      有人满绊时停止
    </Flex></Text>
    <Text as="p" size="1" color="gray" mt="2" mb="0">从者升到 10 绊以上的当前上限时，停在升级画面。能自动换人或喂梦火的会先处理，不停。对所有队伍生效，开始前就已满绊的不会触发。</Text>
    {stop === false && hasUncovered && <Text as="p" size="1" color="amber" mt="1" mb="0">没勾选自动喂梦火的从者满绊后会继续刷，不会停下提醒。</Text>}
    {error && <Text as="p" color="red" size="2" role="alert">{error}</Text>}
  </Box>;
}
