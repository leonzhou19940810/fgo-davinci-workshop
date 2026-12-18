import { useState } from "react";
import { Button, Callout, Dialog, Flex, SegmentedControl, Text, TextArea } from "@radix-ui/themes";
import { FileIcon, LockClosedIcon } from "@radix-ui/react-icons";
import { invoke } from "../../tauri";
import type { ManualImportOutcome } from "../../types/packetCapture";

interface Props {
  onClose: () => void;
  onImported: (outcome: ManualImportOutcome) => void;
}

export function ManualCaptureImportDialog({ onClose, onImported }: Props) {
  const [mode, setMode] = useState("file");
  const [path, setPath] = useState("");
  const [text, setText] = useState("");
  const [confirmation, setConfirmation] = useState<ManualImportOutcome | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  function reset() { setConfirmation(null); setError(""); }

  async function pick() {
    reset();
    setBusy(true);
    try {
      const file = await invoke<string | null>("pick_manual_capture_file");
      if (file) setPath(file);
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  }

  async function submit() {
    setBusy(true);
    setError("");
    const expectedConfirmationToken = confirmation?.confirmationToken ?? null;
    try {
      const result = mode === "file"
        ? await invoke<ManualImportOutcome>("import_manual_capture_file", { path, expectedConfirmationToken })
        : await invoke<ManualImportOutcome>("import_manual_capture_text", { text, expectedConfirmationToken });
      if (result.status === "needsConfirmation") {
        setConfirmation(result);
        return;
      }
      onImported(result);
      onClose();
    } catch (e) { setError(String(e)); setConfirmation(null); }
    finally { setBusy(false); }
  }

  return <Dialog.Root open onOpenChange={open => { if (!open && !busy) onClose(); }}>
    <Dialog.Content maxWidth="540px">
      <Dialog.Title>手动导入抓包</Dialog.Title>
      <Dialog.Description size="2" color="gray">
        支持登录响应 JSON、URL 编码或 Base64 文本、HAR 归档，以及 Reqable、Charles、Fiddler 导出的单条 HTTP 200 响应。单次最多 64 MB。
      </Dialog.Description>
      <Flex direction="column" gap="3" mt="4">
        <SegmentedControl.Root aria-label="导入方式" value={mode} onValueChange={value => { setMode(value); reset(); }} disabled={busy}>
          <SegmentedControl.Item value="file">选择文件</SegmentedControl.Item>
          <SegmentedControl.Item value="text">粘贴响应文本</SegmentedControl.Item>
        </SegmentedControl.Root>
        {mode === "file" ? <>
          <Button variant="soft" disabled={busy} onClick={() => void pick()}><FileIcon />选择文件 (.json / .har / .txt / .php)</Button>
          {path && <Text size="2" wrap="pretty" style={{ overflowWrap: "anywhere" }}>{path.split(/[\\/]/).pop()}</Text>}
        </> : <TextArea aria-label="登录响应文本" rows={7} resize="vertical" placeholder="粘贴完整的 toplogin 响应正文" value={text}
          disabled={busy} spellCheck={false} autoComplete="off" onChange={event => { setText(event.target.value); reset(); }} />}
        <Flex align="center" gap="1"><LockClosedIcon /><Text size="1" color="gray">仅本地解析业务字段，不上传、不保存登录凭据</Text></Flex>
        {(confirmation || error) && <Callout.Root color={error ? "red" : "amber"} role="alert"><Callout.Text>{error || confirmation?.message}</Callout.Text></Callout.Root>}
        <Flex justify="end" gap="3">
          <Button color="gray" variant="soft" onClick={onClose} disabled={busy}>取消</Button>
          <Button loading={busy} disabled={busy || !(mode === "file" ? path : text.trim())} onClick={() => void submit()}>
            {confirmation ? "确认覆盖导入" : "导入抓包"}
          </Button>
        </Flex>
      </Flex>
    </Dialog.Content>
  </Dialog.Root>;
}
