import { BlackScreenWarning } from "../status/BlackScreenWarning";
import {
  ChevronLeftIcon,
  ReloadIcon
} from "@radix-ui/react-icons";
import {
  Box,
  Button,
  Checkbox,
  Flex,
  Text
} from "@radix-ui/themes";
import { CraftEssenceSelectDialog } from "../team/CraftEssenceSelectDialog";
import { ServantSelectDialog } from "../team/ServantSelectDialog";
import { DebugBattleControls } from "./DebugBattleControls";
import { DebugCaptureControls } from "./DebugCaptureControls";
import { DebugResultPanels } from "./DebugResultPanels";
import { DebugSection } from "./DebugSection";
import { DebugSupportControls } from "./DebugSupportControls";
import { useDebugPage } from "./useDebugPage";

export function DebugPageView({
  attackButton,
  availableServantIds,
  availableServants,
  battleScene,
  bondLevelUpResult,
  canvasState,
  capture,
  capturing,
  checkServantId,
  clearCommandCardResults,
  commandCardChecks,
  commandCardConditions,
  commandCardScreen,
  commandCards,
  commandCodeCatalog,
  connectingStream,
  coordinates,
  craftEssencePickerOpen,
  craftEssencePickerTarget,
  craftEssences,
  debuggingNpGauges,
  disconnectingStream,
  displayServantName,
  dynamicCapture,
  dynamicCapturePaused,
  dynamicNpGaugeDebug,
  elementNames,
  enhancementServantId,
  enhancementServantResult,
  enhancementServantThreshold,
  findingAttackButton,
  findingCards,
  findingEnhancementServant,
  findingSupports,
  handleCapture,
  handleClearLogs,
  handleClearOverlays,
  handleConnectStream,
  handleDebugNpGauges,
  handleDisconnectStream,
  handleFindAttackButton,
  handleFindCommandCards,
  handleFindEnhancementServant,
  handleFindSupports,
  handleOpenPopout,
  handleProbeByName,
  handleProbeRaw,
  handleReadBattleScene,
  handleReadBondLevelUp,
  handleRecognizeDigitRegions,
  handleReloadSidecar,
  handleRemoveCardServant,
  handleSelectDebugServant,
  handleToggleDynamicCapture,
  handleToggleDynamicCapturePaused,
  handleToggleDynamicNpGaugeDebug,
  handleUseAllAvailableIds,
  liveFrame,
  logEndRef,
  logs,
  npGaugeSlots,
  onBack,
  popoutOpen,
  probes,
  probing,
  rawTemplateInput,
  readingBattleScene,
  readingBondLevelUp,
  recognizingDigitRegions,
  reloading,
  screenNames,
  selectedCardServantIds,
  selectedElement,
  selectedElementSpec,
  selectedEnhancementServant,
  selectedScreen,
  selectedSupportCraftEssence,
  selectedSupportGrandCraftEssences,
  selectedSupportServant,
  servantPickerTarget,
  setCatalogRetry,
  setCommandCardConditions,
  setCraftEssencePickerOpen,
  setCraftEssencePickerTarget,
  setEnhancementServantThreshold,
  setRawTemplateInput,
  setSelectedElement,
  setSelectedScreen,
  setServantPickerTarget,
  setShowCoordOverlay,
  setShowDigitRecognitionRegions,
  setSupportCraftEssenceId,
  setSupportCraftEssenceMlbRequired,
  setSupportGrandBondCeMode,
  setSupportGrandCraftEssenceIds,
  setSupportGrandCraftEssenceMlbRequired,
  setSupportGrandStarMapScoreMin,
  setSupportResult,
  setSupportScoreGrandMode,
  setSupportStarMapScoreMin,
  setThreshold,
  setVisibleCoordGroups,
  showCoordOverlay,
  showDigitRecognitionRegions,
  streamStatus,
  supportCraftEssenceId,
  supportCraftEssenceMlbRequired,
  supportGrandBondCeMode,
  supportGrandCraftEssenceIds,
  supportGrandCraftEssenceMlbRequired,
  supportGrandStarMapScoreMin,
  supportMetadata,
  supportResult,
  supportScoreGrandMode,
  supportServantId,
  supportStarMapScoreMin,
  templateKeys,
  threshold,
  visibleCoordGroups
}: ReturnType<typeof useDebugPage>) {
  return (
    <Flex direction="column" className="debug-page">
      <Flex
        align="center"
        justify="between"
        gap="3"
        className="debug-header"
      >
        <Flex align="center" gap="3">
          <Button type="button" variant="ghost" color="gray" onClick={onBack}>
            <ChevronLeftIcon width={16} height={16} />
            <Text size="2">返回</Text>
          </Button>
          <Text size="4" weight="bold">
            CV 调试
          </Text>
        </Flex>
        <Button
          type="button"
          size="2"
          variant="surface"
          color="gray"
          disabled={reloading}
          onClick={handleReloadSidecar}
          title="重启 sidecar，并重新加载 CV 代码、cv.json 和模板"
        >
          <ReloadIcon width={14} height={14} />
          <Text size="1">{reloading ? "重启中…" : "重启 CV/重载配置"}</Text>
        </Button>
      </Flex>

      <Flex className="debug-body" gap="4">
        <Flex direction="column" className="debug-canvas-col" gap="2">
          {(liveFrame ? liveFrame.frameBlack && (liveFrame.blackFrameDurationMs ?? 0) >= 2000 : capture?.frameBlack) && <BlackScreenWarning singleFrame={!liveFrame} />}
          <DebugCaptureControls
            attackButton={attackButton}
            battleScene={battleScene}
            bondLevelUpResult={bondLevelUpResult}
            canvasState={canvasState}
            capture={capture}
            capturing={capturing}
            commandCards={commandCards}
            connectingStream={connectingStream}
            disconnectingStream={disconnectingStream}
            dynamicCapture={dynamicCapture}
            dynamicCapturePaused={dynamicCapturePaused}
            elementNames={elementNames}
            enhancementServantResult={enhancementServantResult}
            handleCapture={handleCapture}
            handleClearOverlays={handleClearOverlays}
            handleConnectStream={handleConnectStream}
            handleDisconnectStream={handleDisconnectStream}
            handleOpenPopout={handleOpenPopout}
            handleProbeByName={handleProbeByName}
            handleProbeRaw={handleProbeRaw}
            handleToggleDynamicCapture={handleToggleDynamicCapture}
            handleToggleDynamicCapturePaused={handleToggleDynamicCapturePaused}
            npGaugeSlots={npGaugeSlots}
            popoutOpen={popoutOpen}
            probes={probes}
            probing={probing}
            rawTemplateInput={rawTemplateInput}
            screenNames={screenNames}
            selectedElement={selectedElement}
            selectedScreen={selectedScreen}
            setRawTemplateInput={setRawTemplateInput}
            setSelectedElement={setSelectedElement}
            setSelectedScreen={setSelectedScreen}
            setThreshold={setThreshold}
            streamStatus={streamStatus}
            supportResult={supportResult}
            templateKeys={templateKeys}
            threshold={threshold}
          />

          <DebugBattleControls
            attackButton={attackButton}
            availableServantIds={availableServantIds}
            battleScene={battleScene}
            bondLevelUpResult={bondLevelUpResult}
            capture={capture}
            checkServantId={checkServantId}
            clearCommandCardResults={clearCommandCardResults}
            commandCardChecks={commandCardChecks}
            commandCardConditions={commandCardConditions}
            commandCardScreen={commandCardScreen}
            commandCodeCatalog={commandCodeCatalog}
            connectingStream={connectingStream}
            debuggingNpGauges={debuggingNpGauges}
            disconnectingStream={disconnectingStream}
            displayServantName={displayServantName}
            dynamicNpGaugeDebug={dynamicNpGaugeDebug}
            enhancementServantId={enhancementServantId}
            enhancementServantResult={enhancementServantResult}
            enhancementServantThreshold={enhancementServantThreshold}
            findingAttackButton={findingAttackButton}
            findingCards={findingCards}
            findingEnhancementServant={findingEnhancementServant}
            handleDebugNpGauges={handleDebugNpGauges}
            handleFindAttackButton={handleFindAttackButton}
            handleFindCommandCards={handleFindCommandCards}
            handleFindEnhancementServant={handleFindEnhancementServant}
            handleReadBattleScene={handleReadBattleScene}
            handleReadBondLevelUp={handleReadBondLevelUp}
            handleRemoveCardServant={handleRemoveCardServant}
            handleToggleDynamicNpGaugeDebug={handleToggleDynamicNpGaugeDebug}
            handleUseAllAvailableIds={handleUseAllAvailableIds}
            readingBattleScene={readingBattleScene}
            readingBondLevelUp={readingBondLevelUp}
            selectedCardServantIds={selectedCardServantIds}
            selectedEnhancementServant={selectedEnhancementServant}
            setCatalogRetry={setCatalogRetry}
            setCommandCardConditions={setCommandCardConditions}
            setEnhancementServantThreshold={setEnhancementServantThreshold}
            setServantPickerTarget={setServantPickerTarget}
          />

          <DebugSupportControls
            capture={capture}
            findingSupports={findingSupports}
            handleFindSupports={handleFindSupports}
            selectedSupportCraftEssence={selectedSupportCraftEssence}
            selectedSupportGrandCraftEssences={selectedSupportGrandCraftEssences}
            selectedSupportServant={selectedSupportServant}
            setCraftEssencePickerOpen={setCraftEssencePickerOpen}
            setCraftEssencePickerTarget={setCraftEssencePickerTarget}
            setServantPickerTarget={setServantPickerTarget}
            setSupportCraftEssenceId={setSupportCraftEssenceId}
            setSupportCraftEssenceMlbRequired={setSupportCraftEssenceMlbRequired}
            setSupportGrandBondCeMode={setSupportGrandBondCeMode}
            setSupportGrandCraftEssenceIds={setSupportGrandCraftEssenceIds}
            setSupportGrandCraftEssenceMlbRequired={setSupportGrandCraftEssenceMlbRequired}
            setSupportGrandStarMapScoreMin={setSupportGrandStarMapScoreMin}
            setSupportScoreGrandMode={setSupportScoreGrandMode}
            setSupportStarMapScoreMin={setSupportStarMapScoreMin}
            supportCraftEssenceId={supportCraftEssenceId}
            supportCraftEssenceMlbRequired={supportCraftEssenceMlbRequired}
            supportGrandBondCeMode={supportGrandBondCeMode}
            supportGrandCraftEssenceIds={supportGrandCraftEssenceIds}
            supportGrandCraftEssenceMlbRequired={supportGrandCraftEssenceMlbRequired}
            supportGrandStarMapScoreMin={supportGrandStarMapScoreMin}
            supportMetadata={supportMetadata}
            supportScoreGrandMode={supportScoreGrandMode}
            supportServantId={supportServantId}
            supportStarMapScoreMin={supportStarMapScoreMin}
          />

          <DebugSection
            title="数字识别区域"
            badge={showDigitRecognitionRegions ? "on" : "off"}
          >
            <Flex justify="between" align="center" gap="3" wrap="wrap">
              <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
                <label className="debug-coord-toggle">
                  <Checkbox
                    checked={showDigitRecognitionRegions}
                    onCheckedChange={(checked) =>
                      setShowDigitRecognitionRegions(checked === true)
                    }
                  />
                  <Text size="1">标记数字取值位置</Text>
                </label>
                <Text size="1" color="gray">
                  标记当前回合数，以及三个宝具槽的百位、十位和个位。
                </Text>
              </Flex>
              <Button
                type="button"
                size="1"
                disabled={!capture || recognizingDigitRegions}
                onClick={handleRecognizeDigitRegions}
              >
                {recognizingDigitRegions ? "识别中…" : "识别"}
              </Button>
            </Flex>
          </DebugSection>

          <DebugSection
            title="坐标叠层"
            badge={
              showCoordOverlay
                ? `${visibleCoordGroups.size} / ${coordinates?.groups.length ?? 0}`
                : "off"
            }
          >
            <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
              <label className="debug-coord-toggle">
                <Checkbox
                  checked={showCoordOverlay}
                  onCheckedChange={(checked) =>
                    setShowCoordOverlay(checked === true)
                  }
                />
                <Text size="1">坐标叠层</Text>
              </label>
              {coordinates?.groups.map((g) => (
                <label key={g.id} className="debug-coord-toggle">
                  <Checkbox
                    disabled={!showCoordOverlay}
                    checked={visibleCoordGroups.has(g.id)}
                    onCheckedChange={(checked) => {
                      setVisibleCoordGroups((prev) => {
                        const next = new Set(prev);
                        if (checked === true) next.add(g.id);
                        else next.delete(g.id);
                        return next;
                      });
                    }}
                  />
                  <Text size="1" color={showCoordOverlay ? undefined : "gray"}>
                    {g.label}
                  </Text>
                </label>
              ))}
            </Flex>
          </DebugSection>

          <Box className="debug-log-container">
            <Flex justify="between" align="center" style={{ marginBottom: 6 }}>
              <Text size="1" color="gray" className="debug-side-label">
                调试日志
              </Text>
              <Button
                type="button"
                size="1"
                variant="surface"
                color="gray"
                disabled={logs.length === 0}
                onClick={handleClearLogs}
              >
                清空
              </Button>
            </Flex>
            <Box className="debug-log">
              {logs.length === 0 && (
                <Text size="1" color="gray">
                  暂无日志
                </Text>
              )}
              {logs.map((entry, i) => (
                <div
                  key={i}
                  className={`debug-log-entry debug-log-${entry.level}`}
                >
                  <span className="debug-log-time">{entry.time}</span>
                  <span className="debug-log-msg">{entry.message}</span>
                </div>
              ))}
              <div ref={logEndRef} />
            </Box>
          </Box>
        </Flex>

        <DebugResultPanels
          attackButton={attackButton}
          bondLevelUpResult={bondLevelUpResult}
          capture={capture}
          commandCards={commandCards}
          dynamicCapturePaused={dynamicCapturePaused}
          enhancementServantResult={enhancementServantResult}
          liveFrame={liveFrame}
          npGaugeSlots={npGaugeSlots}
          probes={probes}
          selectedElement={selectedElement}
          selectedElementSpec={selectedElementSpec}
          selectedScreen={selectedScreen}
          streamStatus={streamStatus}
          supportMetadata={supportMetadata}
          supportResult={supportResult}
        />

      </Flex>
      <ServantSelectDialog
        open={servantPickerTarget !== null}
        onOpenChange={(open) => {
          if (!open) setServantPickerTarget(null);
        }}
        onSelect={handleSelectDebugServant}
        servants={availableServants}
        disabledIds={
          servantPickerTarget === "card" ? selectedCardServantIds : undefined
        }
      />
      <CraftEssenceSelectDialog
        open={craftEssencePickerOpen}
        onOpenChange={(open) => {
          setCraftEssencePickerOpen(open);
          if (!open) setCraftEssencePickerTarget(null);
        }}
        onSelect={(ce) => {
          if (craftEssencePickerTarget === "single") {
            setSupportCraftEssenceId(ce.id);
          } else if (craftEssencePickerTarget != null) {
            setSupportGrandCraftEssenceIds((prev) => {
              const next = [...prev] as [number | null, number | null, number | null];
              next[craftEssencePickerTarget] = ce.id;
              return next;
            });
          }
          setSupportResult(null);
        }}
        craftEssences={craftEssences}
        grandBondOnly={craftEssencePickerTarget === 1}
        servantId={supportServantId}
        mlbRequired={
          craftEssencePickerTarget === "single"
            ? supportCraftEssenceMlbRequired
            : craftEssencePickerTarget != null
              ? supportGrandCraftEssenceMlbRequired[craftEssencePickerTarget]
              : true
        }
        onMlbRequiredChange={
          craftEssencePickerTarget === "single"
            ? setSupportCraftEssenceMlbRequired
            : craftEssencePickerTarget != null
              ? (required) =>
                setSupportGrandCraftEssenceMlbRequired((prev) => {
                  const next = [...prev] as [boolean, boolean, boolean];
                  next[craftEssencePickerTarget] = required;
                  return next;
                })
              : undefined
        }
        grandBondCeMode={supportGrandBondCeMode}
        onGrandBondCeModeChange={
          craftEssencePickerTarget === 1 ? setSupportGrandBondCeMode : undefined
        }
      />
    </Flex>
  );
}
