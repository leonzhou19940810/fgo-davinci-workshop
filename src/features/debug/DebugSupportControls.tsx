import {
  Button,
  Checkbox,
  Flex,
  Select,
  Text,
  TextField
} from "@radix-ui/themes";
import type { SupportGrandBondCeMode } from "../../types/project";
import { DebugSection } from "./DebugSection";
import { useDebugPage } from "./useDebugPage";

export function DebugSupportControls({
  capture,
  findingSupports,
  handleFindSupports,
  selectedSupportCraftEssence,
  selectedSupportGrandCraftEssences,
  selectedSupportServant,
  setCraftEssencePickerOpen,
  setCraftEssencePickerTarget,
  setServantPickerTarget,
  setSupportCraftEssenceId,
  setSupportCraftEssenceMlbRequired,
  setSupportGrandBondCeMode,
  setSupportGrandCraftEssenceIds,
  setSupportGrandCraftEssenceMlbRequired,
  setSupportGrandStarMapScoreMin,
  setSupportScoreGrandMode,
  setSupportStarMapScoreMin,
  supportCraftEssenceId,
  supportCraftEssenceMlbRequired,
  supportGrandBondCeMode,
  supportGrandCraftEssenceIds,
  supportGrandCraftEssenceMlbRequired,
  supportGrandStarMapScoreMin,
  supportMetadata,
  supportScoreGrandMode,
  supportServantId,
  supportStarMapScoreMin
}: Pick<ReturnType<typeof useDebugPage>,
  | "capture"
  | "findingSupports"
  | "handleFindSupports"
  | "selectedSupportCraftEssence"
  | "selectedSupportGrandCraftEssences"
  | "selectedSupportServant"
  | "setCraftEssencePickerOpen"
  | "setCraftEssencePickerTarget"
  | "setServantPickerTarget"
  | "setSupportCraftEssenceId"
  | "setSupportCraftEssenceMlbRequired"
  | "setSupportGrandBondCeMode"
  | "setSupportGrandCraftEssenceIds"
  | "setSupportGrandCraftEssenceMlbRequired"
  | "setSupportGrandStarMapScoreMin"
  | "setSupportScoreGrandMode"
  | "setSupportStarMapScoreMin"
  | "supportCraftEssenceId"
  | "supportCraftEssenceMlbRequired"
  | "supportGrandBondCeMode"
  | "supportGrandCraftEssenceIds"
  | "supportGrandCraftEssenceMlbRequired"
  | "supportGrandStarMapScoreMin"
  | "supportMetadata"
  | "supportScoreGrandMode"
  | "supportServantId"
  | "supportStarMapScoreMin"
>) {
  return <>          <DebugSection
    title="助战识别"
    badge={
      supportMetadata
        ? `${supportMetadata.name} · ${supportMetadata.npNames.length} 宝具`
        : undefined
    }
  >
    <Flex gap="2" align="center" wrap="wrap" className="debug-toolbar">
      <Button
        type="button"
        size="1"
        variant="surface"
        onClick={() => setServantPickerTarget("support")}
      >
        {selectedSupportServant
          ? selectedSupportServant.name_cn_server?.trim() ||
          selectedSupportServant.name_cn
          : "选择助战从者"}
      </Button>
      <Flex gap="1" align="center">
        <Text size="1" color="gray">星图 ≥</Text>
        <TextField.Root
          type="number"
          min={0}
          max={62}
          value={supportStarMapScoreMin ?? ""}
          placeholder="任意"
          aria-label="Debug 星图分值"
          style={{ width: 76 }}
          onChange={(event) => {
            const value = event.currentTarget.valueAsNumber;
            setSupportStarMapScoreMin(
              Number.isFinite(value)
                ? Math.min(62, Math.max(0, Math.trunc(value)))
                : null
            );
          }}
        />
      </Flex>
      <label className="debug-coord-toggle">
        <Checkbox
          checked={supportScoreGrandMode}
          onCheckedChange={(checked) =>
            setSupportScoreGrandMode(checked === true)
          }
        />
        <Text size="1">冠位分值</Text>
      </label>
      {supportScoreGrandMode && (
        <Flex gap="1" align="center">
          <Text size="1" color="gray">冠位星图 ≥</Text>
          <TextField.Root
            type="number"
            min={0}
            max={16}
            value={supportGrandStarMapScoreMin ?? ""}
            placeholder="任意"
            aria-label="Debug 冠位星图分值"
            style={{ width: 76 }}
            onChange={(event) => {
              const value = event.currentTarget.valueAsNumber;
              setSupportGrandStarMapScoreMin(
                Number.isFinite(value)
                  ? Math.min(16, Math.max(0, Math.trunc(value)))
                  : null
              );
            }}
          />
        </Flex>
      )}
      <Button
        type="button"
        size="1"
        variant="surface"
        onClick={() => {
          setCraftEssencePickerTarget("single");
          setCraftEssencePickerOpen(true);
        }}
        title="留空跳过礼装识别。选择后会按行运行 verify_support_ce 并叠加搜索框 + 分数。"
      >
        {selectedSupportCraftEssence
          ? selectedSupportCraftEssence.name
          : "选择礼装 (可选)"}
      </Button>
      {supportCraftEssenceId !== null && (
        <Button
          type="button"
          size="1"
          variant="ghost"
          color="gray"
          onClick={() => {
            setSupportCraftEssenceId(null);
            setSupportCraftEssenceMlbRequired(true);
          }}
        >
          清除礼装
        </Button>
      )}
      <label className="debug-coord-toggle">
        <Checkbox
          checked={supportCraftEssenceMlbRequired}
          onCheckedChange={(checked) =>
            setSupportCraftEssenceMlbRequired(checked === true)
          }
        />
        <Text size="1">满破</Text>
      </label>
      {[0, 1, 2].map((index) => {
        const ce = selectedSupportGrandCraftEssences[index];
        return (
          <Flex key={index} align="center" gap="1">
            <Button
              type="button"
              size="1"
              variant="surface"
              onClick={() => {
                setCraftEssencePickerTarget(index as 0 | 1 | 2);
                setCraftEssencePickerOpen(true);
              }}
              title="冠位战右侧三张礼装按位置匹配；留空的位置不校验。"
            >
              {ce ? `冠${index + 1}: ${ce.name}` : `冠位礼装 ${index + 1}`}
            </Button>
            <label className="debug-coord-toggle">
              <Checkbox
                checked={supportGrandCraftEssenceMlbRequired[index]}
                onCheckedChange={(checked) => {
                  setSupportGrandCraftEssenceMlbRequired((prev) => {
                    const next = [...prev] as [boolean, boolean, boolean];
                    next[index] = checked === true;
                    return next;
                  });
                }}
              />
              <Text size="1">满破</Text>
            </label>
          </Flex>
        );
      })}
      <Flex gap="1" align="center">
        <Text size="1" color="gray">
          冠2牵绊
        </Text>
        <Select.Root
          value={supportGrandBondCeMode}
          onValueChange={(value) =>
            setSupportGrandBondCeMode(value as SupportGrandBondCeMode)
          }
        >
          <Select.Trigger aria-label="Debug 冠位第二礼装牵绊形态" />
          <Select.Content>
            <Select.Item value="any">任意</Select.Item>
            <Select.Item value="bond">通常效果</Select.Item>
            <Select.Item value="bondNp">自充 50%</Select.Item>
          </Select.Content>
        </Select.Root>
      </Flex>
      {supportGrandCraftEssenceIds.some((id) => id != null) && (
        <Button
          type="button"
          size="1"
          variant="ghost"
          color="gray"
          onClick={() => {
            setSupportGrandCraftEssenceIds([null, null, null]);
            setSupportGrandCraftEssenceMlbRequired([true, true, true]);
            setSupportGrandBondCeMode("any");
          }}
        >
          清除冠位礼装
        </Button>
      )}
      <Button
        type="button"
        size="1"
        disabled={
          findingSupports || !capture || supportServantId === null
        }
        onClick={handleFindSupports}
      >
        {findingSupports ? "识别中…" : "识别助战"}
      </Button>
    </Flex>
  </DebugSection>
  </>;
}
