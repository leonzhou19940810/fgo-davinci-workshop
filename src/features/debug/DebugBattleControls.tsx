import {
  Button,
  Flex,
  Text,
  TextField
} from "@radix-ui/themes";
import { CommandCodeChecks } from "./CommandCodeChecks";
import { DebugSection } from "./DebugSection";
import { useDebugPage } from "./useDebugPage";

export function DebugBattleControls({
  attackButton,
  availableServantIds,
  battleScene,
  bondLevelUpResult,
  capture,
  checkServantId,
  clearCommandCardResults,
  commandCardChecks,
  commandCardConditions,
  commandCardScreen,
  commandCodeCatalog,
  connectingStream,
  debuggingNpGauges,
  disconnectingStream,
  displayServantName,
  dynamicNpGaugeDebug,
  enhancementServantId,
  enhancementServantResult,
  enhancementServantThreshold,
  findingAttackButton,
  findingCards,
  findingEnhancementServant,
  handleDebugNpGauges,
  handleFindAttackButton,
  handleFindCommandCards,
  handleFindEnhancementServant,
  handleReadBattleScene,
  handleReadBondLevelUp,
  handleRemoveCardServant,
  handleToggleDynamicNpGaugeDebug,
  handleUseAllAvailableIds,
  readingBattleScene,
  readingBondLevelUp,
  selectedCardServantIds,
  selectedEnhancementServant,
  setCatalogRetry,
  setCommandCardConditions,
  setEnhancementServantThreshold,
  setServantPickerTarget
}: Pick<ReturnType<typeof useDebugPage>,
  | "attackButton"
  | "availableServantIds"
  | "battleScene"
  | "bondLevelUpResult"
  | "capture"
  | "checkServantId"
  | "clearCommandCardResults"
  | "commandCardChecks"
  | "commandCardConditions"
  | "commandCardScreen"
  | "commandCodeCatalog"
  | "connectingStream"
  | "debuggingNpGauges"
  | "disconnectingStream"
  | "displayServantName"
  | "dynamicNpGaugeDebug"
  | "enhancementServantId"
  | "enhancementServantResult"
  | "enhancementServantThreshold"
  | "findingAttackButton"
  | "findingCards"
  | "findingEnhancementServant"
  | "handleDebugNpGauges"
  | "handleFindAttackButton"
  | "handleFindCommandCards"
  | "handleFindEnhancementServant"
  | "handleReadBattleScene"
  | "handleReadBondLevelUp"
  | "handleRemoveCardServant"
  | "handleToggleDynamicNpGaugeDebug"
  | "handleUseAllAvailableIds"
  | "readingBattleScene"
  | "readingBondLevelUp"
  | "selectedCardServantIds"
  | "selectedEnhancementServant"
  | "setCatalogRetry"
  | "setCommandCardConditions"
  | "setEnhancementServantThreshold"
  | "setServantPickerTarget"
>) {
  return <>          <DebugSection title="指令卡识别">
    <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
      <Flex align="center" gap="1" wrap="wrap" className="debug-servant-choice-list">
        {selectedCardServantIds.length === 0 ? (
          <Text size="1" color="gray">
            {commandCardConditions.length > 0
              ? "条件中的从者会自动加入候选"
              : "未选择候选从者，可留空只定位卡槽"}
          </Text>
        ) : (
          selectedCardServantIds.map((id) => (
            <Button
              key={`card-servant-${id}`}
              type="button"
              size="1"
              variant="soft"
              color="gray"
              onClick={() => handleRemoveCardServant(id)}
              title="点击移除"
            >
              {displayServantName(id)}
            </Button>
          ))
        )}
      </Flex>
      <Button
        type="button"
        size="1"
        variant="surface"
        onClick={() => setServantPickerTarget("card")}
      >
        添加从者
      </Button>
      <Button
        type="button"
        size="1"
        variant="surface"
        disabled={availableServantIds.length === 0}
        onClick={handleUseAllAvailableIds}
        title={`填入全部 ${availableServantIds.length} 个有素材的从者 id`}
      >
        全选 ({availableServantIds.length})
      </Button>
      <Button
        type="button"
        size="1"
        disabled={findingCards || !capture}
        onClick={handleFindCommandCards}
      >
        {findingCards ? "识别中…" : "识别指令卡"}
      </Button>
    </Flex>
    <CommandCodeChecks
      catalog={commandCodeCatalog}
      onRetryCatalog={() => setCatalogRetry((retry) => retry + 1)}
      screen={commandCardScreen}
      conditions={commandCardConditions}
      checks={commandCardChecks}
      draftServantId={checkServantId}
      servantName={displayServantName}
      onPickServant={() => setServantPickerTarget("commandCode")}
      onAdd={(condition) => {
        clearCommandCardResults();
        setCommandCardConditions((conditions) => [...conditions, condition]);
      }}
      onRemove={(index) => {
        clearCommandCardResults();
        setCommandCardConditions((conditions) => conditions.filter((_, i) => i !== index));
      }}
    />
  </DebugSection>

    <DebugSection title="宝具调试">
      <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
        <Button
          type="button"
          size="1"
          disabled={debuggingNpGauges || dynamicNpGaugeDebug || !capture}
          onClick={handleDebugNpGauges}
        >
          {debuggingNpGauges ? "读取中…" : "读取宝具识别"}
        </Button>
        <Button
          type="button"
          size="1"
          variant={dynamicNpGaugeDebug ? "solid" : "soft"}
          color={dynamicNpGaugeDebug ? "amber" : "gray"}
          disabled={connectingStream || disconnectingStream}
          onClick={handleToggleDynamicNpGaugeDebug}
        >
          {dynamicNpGaugeDebug ? "停止动态检测" : "动态检测宝具"}
        </Button>
      </Flex>
    </DebugSection>

    <DebugSection
      title="强化从者头像识别"
      badge={
        enhancementServantResult
          ? `#${enhancementServantResult.servantId}`
          : undefined
      }
    >
      <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
        <Button
          type="button"
          size="1"
          variant="surface"
          onClick={() => setServantPickerTarget("enhancement")}
        >
          {selectedEnhancementServant
            ? displayServantName(selectedEnhancementServant.id)
            : "选择从者"}
        </Button>
        <TextField.Root
          className="debug-threshold-field"
          type="number"
          step="0.01"
          min="0"
          max="1"
          value={enhancementServantThreshold}
          onChange={(e) => setEnhancementServantThreshold(e.target.value)}
          title="强化从者头像匹配阈值"
        />
        <Button
          type="button"
          size="1"
          disabled={
            findingEnhancementServant ||
            !capture ||
            enhancementServantId === null
          }
          onClick={handleFindEnhancementServant}
        >
          {findingEnhancementServant ? "识别中…" : "识别强化从者"}
        </Button>
        <Text size="2" color="gray">
          使用生产逻辑的从者列表区域和 face crop。
        </Text>
      </Flex>
    </DebugSection>

    <DebugSection
      title="战斗场景识别"
      badge={
        battleScene && battleScene.scene !== null && battleScene.total !== null
          ? `${battleScene.scene}/${battleScene.total}`
          : battleScene
            ? "未识别"
            : undefined
      }
    >
      <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
        <Text size="2" color="gray">
          读取右上角 BATTLE m/n，用于挑选第 m 组指令配置。
        </Text>
        <Button
          type="button"
          size="1"
          disabled={readingBattleScene || !capture}
          onClick={handleReadBattleScene}
        >
          {readingBattleScene ? "识别中…" : "识别战斗场景"}
        </Button>
      </Flex>
    </DebugSection>

    <DebugSection
      title="牵绊升级识别"
      badge={
        bondLevelUpResult
          ? bondLevelUpResult.ok
            ? `Lv.${bondLevelUpResult.bondLevelAfter ?? "?"}`
            : "未识别"
          : undefined
      }
    >
      <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
        <Text size="2" color="gray">
          调用生产逻辑 `read_bond_level_up`，使用配置 anchor、多尺度数字模板和从者币 OCR 行。
        </Text>
        <Button
          type="button"
          size="1"
          disabled={readingBondLevelUp || !capture}
          onClick={handleReadBondLevelUp}
        >
          {readingBondLevelUp ? "识别中…" : "识别牵绊升级"}
        </Button>
      </Flex>
    </DebugSection>

    <DebugSection
      title="攻击按钮识别"
      badge={
        attackButton
          ? `${(attackButton.score * 100).toFixed(0)}% ${attackButton.found ? "✓" : "✗"}`
          : undefined
      }
    >
      <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
        <Text size="2" color="gray">
          复用 `cv.json` 的 `Battle.variants.main.elements.attack_button` 探针，确认战斗回合开始时是否能命中攻击按钮。
        </Text>
        <Button
          type="button"
          size="1"
          disabled={findingAttackButton || !capture}
          onClick={handleFindAttackButton}
        >
          {findingAttackButton ? "识别中…" : "识别攻击按钮"}
        </Button>
      </Flex>
    </DebugSection>
  </>;
}
