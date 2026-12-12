import {
  ExternalLinkIcon
} from "@radix-ui/react-icons";
import {
  Button,
  Flex,
  Select,
  Text,
  TextField
} from "@radix-ui/themes";
import { DebugCanvas } from "./DebugCanvas";
import { DebugSection } from "./DebugSection";
import {
  EMPTY_DEBUG_SELECT_VALUE
} from "./debugPageHelpers";
import { useDebugPage } from "./useDebugPage";

export function DebugCaptureControls({
  attackButton,
  battleScene,
  bondLevelUpResult,
  canvasState,
  capture,
  capturing,
  commandCards,
  connectingStream,
  disconnectingStream,
  dynamicCapture,
  dynamicCapturePaused,
  elementNames,
  enhancementServantResult,
  handleCapture,
  handleClearOverlays,
  handleConnectStream,
  handleDisconnectStream,
  handleOpenPopout,
  handleProbeByName,
  handleProbeRaw,
  handleToggleDynamicCapture,
  handleToggleDynamicCapturePaused,
  npGaugeSlots,
  popoutOpen,
  probes,
  probing,
  rawTemplateInput,
  screenNames,
  selectedElement,
  selectedScreen,
  setRawTemplateInput,
  setSelectedElement,
  setSelectedScreen,
  setThreshold,
  streamStatus,
  supportResult,
  templateKeys,
  threshold
}: Pick<ReturnType<typeof useDebugPage>,
  | "attackButton"
  | "battleScene"
  | "bondLevelUpResult"
  | "canvasState"
  | "capture"
  | "capturing"
  | "commandCards"
  | "connectingStream"
  | "disconnectingStream"
  | "dynamicCapture"
  | "dynamicCapturePaused"
  | "elementNames"
  | "enhancementServantResult"
  | "handleCapture"
  | "handleClearOverlays"
  | "handleConnectStream"
  | "handleDisconnectStream"
  | "handleOpenPopout"
  | "handleProbeByName"
  | "handleProbeRaw"
  | "handleToggleDynamicCapture"
  | "handleToggleDynamicCapturePaused"
  | "npGaugeSlots"
  | "popoutOpen"
  | "probes"
  | "probing"
  | "rawTemplateInput"
  | "screenNames"
  | "selectedElement"
  | "selectedScreen"
  | "setRawTemplateInput"
  | "setSelectedElement"
  | "setSelectedScreen"
  | "setThreshold"
  | "streamStatus"
  | "supportResult"
  | "templateKeys"
  | "threshold"
>) {
  return <>          <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
    <Button
      type="button"
      size="3"
      disabled={capturing || dynamicCapture}
      onClick={handleCapture}
    >
      {capturing ? "截取中…" : "截取画面"}
    </Button>

    <Button
      type="button"
      size="1"
      variant={streamStatus?.connected ? "solid" : "soft"}
      color={streamStatus?.connected ? "green" : "gray"}
      disabled={connectingStream || disconnectingStream}
      onClick={
        streamStatus?.connected
          ? handleDisconnectStream
          : handleConnectStream
      }
    >
      {connectingStream
        ? "连接中…"
        : disconnectingStream
          ? "断开中…"
          : streamStatus?.connected
            ? "断开 scrcpy"
            : "连接 scrcpy"}
    </Button>

    <Button
      type="button"
      size="1"
      variant={dynamicCapture ? "solid" : "soft"}
      color={dynamicCapture ? "amber" : "gray"}
      disabled={connectingStream || disconnectingStream}
      onClick={handleToggleDynamicCapture}
    >
      {dynamicCapture ? "停止动态画面" : "动态读取画面"}
    </Button>

    {dynamicCapture && (
      <Button
        type="button"
        size="1"
        variant="surface"
        onClick={handleToggleDynamicCapturePaused}
      >
        {dynamicCapturePaused ? "继续" : "暂停"}
      </Button>
    )}

    <Button
      type="button"
      size="1"
      variant="surface"
      onClick={handleOpenPopout}
      title="把画面 + 标注弹到独立窗口，可拖到副屏全屏查看"
    >
      <ExternalLinkIcon width={12} height={12} />
      <Text size="1">{popoutOpen ? "聚焦画面窗口" : "弹出画面"}</Text>
    </Button>

    <Flex align="center" gap="1">
      <Text size="1" color="gray">
        画面
      </Text>
      <Select.Root
        value={selectedScreen || EMPTY_DEBUG_SELECT_VALUE}
        onValueChange={(value) => setSelectedScreen(value)}
        disabled={screenNames.length === 0}
      >
        <Select.Trigger className="debug-select-trigger" aria-label="画面" />
        <Select.Content>
          {screenNames.length === 0 && (
            <Select.Item value={EMPTY_DEBUG_SELECT_VALUE} disabled>
              —
            </Select.Item>
          )}
          {screenNames.map((s) => (
            <Select.Item key={s} value={s}>
              {s}
            </Select.Item>
          ))}
        </Select.Content>
      </Select.Root>
    </Flex>

    <Flex align="center" gap="1">
      <Text size="1" color="gray">
        元素
      </Text>
      <Select.Root
        value={selectedElement || EMPTY_DEBUG_SELECT_VALUE}
        onValueChange={(value) => setSelectedElement(value)}
        disabled={elementNames.length === 0}
      >
        <Select.Trigger className="debug-select-trigger" aria-label="元素" />
        <Select.Content>
          {elementNames.length === 0 && (
            <Select.Item value={EMPTY_DEBUG_SELECT_VALUE} disabled>
              —
            </Select.Item>
          )}
          {elementNames.map((e) => (
            <Select.Item key={e} value={e}>
              {e}
            </Select.Item>
          ))}
        </Select.Content>
      </Select.Root>
    </Flex>

    <Button
      type="button"
      disabled={
        probing || !capture || !selectedScreen || !selectedElement
      }
      onClick={handleProbeByName}
    >
      {probing ? "查找中…" : "查找元素"}
    </Button>

    <Button
      type="button"
      color="red"
      disabled={
        probes.length === 0 &&
        commandCards.length === 0 &&
        npGaugeSlots.length === 0 &&
        supportResult === null &&
        enhancementServantResult === null &&
        bondLevelUpResult === null &&
        battleScene === null &&
        attackButton === null
      }
      onClick={handleClearOverlays}
    >
      清除标注
    </Button>
  </Flex>

    <DebugCanvas {...canvasState} />

    <DebugSection title="原始模板探针">
      <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
        <TextField.Root
          className="debug-text-field"
          list="debug-template-list"
          placeholder="模板 key"
          value={rawTemplateInput}
          onChange={(e) => setRawTemplateInput(e.target.value)}
        />
        <datalist id="debug-template-list">
          {templateKeys.map((k) => (
            <option key={k} value={k} />
          ))}
        </datalist>
        <Flex align="center" gap="1">
          <Text size="1" color="gray">
            阈值
          </Text>
          <TextField.Root
            className="debug-threshold-field"
            type="number"
            min={0}
            max={1}
            step={0.05}
            value={threshold}
            onChange={(e) =>
              setThreshold(
                Math.max(0, Math.min(1, Number(e.target.value) || 0))
              )
            }
          />
        </Flex>
        <Button
          type="button"
          size="1"
          disabled={probing || !capture || !rawTemplateInput.trim()}
          onClick={handleProbeRaw}
        >
          {probing ? "查找中…" : "查找"}
        </Button>
      </Flex>
    </DebugSection>
  </>;
}
