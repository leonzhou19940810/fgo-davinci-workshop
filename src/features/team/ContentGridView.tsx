import {
  DndContext,
  closestCenter
} from "@dnd-kit/core";
import {
  SortableContext,
  rectSortingStrategy
} from "@dnd-kit/sortable";
import { AlertDialog, Box, Button, Flex, Text } from "@radix-ui/themes";
import { CraftEssenceManageDialog } from "./CraftEssenceManageDialog";
import { CraftEssenceSelectDialog } from "./CraftEssenceSelectDialog";
import { PortraitSelectDialog } from "./PortraitSelectDialog";
import { ServantSelectDialog } from "./ServantSelectDialog";
import { SupportSettingsDialog } from "./SupportSettingsDialog";
import { useContentGrid } from "./useContentGrid";

export function ContentGridView({
  activeCeTargetMlbRequired,
  activeProject,
  activeSlotId,
  bondEquipment,
  ceCardMap,
  ceDialogOpen,
  ceManageOpen,
  ceManageTarget,
  ceMultiSelect,
  cePickerDisabledIds,
  ceServantId,
  clearAllCeConfirmOpen,
  clearAllCeTarget,
  craftEssences,
  defaultServantClassFilter,
  deleteConfirmOpen,
  deleteTargetSlotId,
  disabledIds,
  displaySlots,
  handleCeMlbRequiredChange,
  handleCeSelect,
  handleDeleteConfirm,
  handleDragEnd,
  handleGrandBondCeModeChange,
  handleSelect,
  handleSelectAnySupport,
  handleSupportSettingsConfirm,
  leftSlots,
  managedCraftEssences,
  onClearSupportServant,
  openCeManager,
  openCePicker,
  ownedGrandError,
  pickerBondByServantId,
  pickerOwnedCeIds,
  pickerOwnedServantIds,
  portraitMap,
  portraitRefreshKey,
  portraitSlot,
  portraitSlotId,
  renderSlot,
  rightSlots,
  sensors,
  servantPicker,
  servants,
  setActiveCeTarget,
  setCeDialogOpen,
  setCeManageOpen,
  setCeManageTarget,
  setCePickerMode,
  setCeReplaceId,
  setClearAllCeConfirmOpen,
  setClearAllCeTarget,
  setDeleteConfirmOpen,
  setDeleteTargetSlotId,
  setPortraitRefreshKey,
  setPortraitSlotId,
  setServantPicker,
  setSupportSettingsOpen,
  showCeMlbOption,
  showOwnedGrandBondOption,
  showSupportGrandBondOption,
  slotIds,
  slots,
  supportGrandBondCeMode,
  supportGrandCeCardSrcGroups,
  supportGrandCraftEssenceGroups,
  supportPinned,
  supportSettingsOpen,
  updateTargetCraftEssences
}: ReturnType<typeof useContentGrid>) {
  return (
    <>
      {ownedGrandError && ownedGrandError.projectId === activeProject?.id && (
        <Text as="p" size="2" color="red" role="alert">保存冠位设置失败：{ownedGrandError.message}</Text>
      )}
      <DndContext
        sensors={sensors}
        collisionDetection={closestCenter}
        onDragEnd={handleDragEnd}
      >
        <SortableContext items={slotIds} strategy={rectSortingStrategy}>
          <Box className="formation-grid-viewport"><Box className="content-unified-grid formation-grid">
            <div className="formation-group-label frontline">前排 · FRONTLINE</div>
            <div className="formation-group-label backline">后排 · BACKLINE</div>
            {leftSlots.map(renderSlot)}
            {rightSlots.map(renderSlot)}
          </Box></Box>
        </SortableContext>
      </DndContext>

      <ServantSelectDialog
        open={servantPicker !== null}
        onOpenChange={(open) => { if (!open) setServantPicker(null); }}
        onSelect={handleSelect}
        onSelectAnySupport={activeProject && onClearSupportServant && slots.find(slot => slot.id === activeSlotId)?.type === "support" ? handleSelectAnySupport : undefined}
        servants={servants}
        bondEquipment={bondEquipment}
        disabledIds={disabledIds}
        defaultClassFilter={defaultServantClassFilter}
        portraitRefreshKey={portraitRefreshKey}
        onPortraitSaved={() => setPortraitRefreshKey((key) => key + 1)}
        ownedServantIds={pickerOwnedServantIds}
        bondByServantId={pickerBondByServantId}
      />

      <CraftEssenceSelectDialog
        open={ceDialogOpen}
        onOpenChange={(open) => {
          setCeDialogOpen(open);
          if (!open) {
            setActiveCeTarget(null);
            setCePickerMode("single");
            setCeReplaceId(null);
          }
        }}
        onSelect={handleCeSelect}
        multiSelect={ceMultiSelect}
        craftEssences={craftEssences}
        grandBondOnly={showSupportGrandBondOption || showOwnedGrandBondOption}
        servantId={ceServantId}
        mlbRequired={activeCeTargetMlbRequired}
        onMlbRequiredChange={showCeMlbOption ? handleCeMlbRequiredChange : undefined}
        grandBondCeMode={supportGrandBondCeMode}
        onGrandBondCeModeChange={
          showSupportGrandBondOption ? handleGrandBondCeModeChange : undefined
        }
        disabledIds={cePickerDisabledIds}
        ownedCeIds={pickerOwnedCeIds}
      />

      <CraftEssenceManageDialog
        open={ceManageOpen}
        onOpenChange={(open) => {
          setCeManageOpen(open);
          if (!open) setCeManageTarget(null);
        }}
        craftEssences={managedCraftEssences}
        onAdd={() => {
          if (ceManageTarget) openCePicker(ceManageTarget, "add");
        }}
        onRemove={(ce) => {
          if (!ceManageTarget) return;
          updateTargetCraftEssences(
            ceManageTarget,
            ids => ids.filter(id => id !== ce.id)
          );
        }}
        onReplace={(ce) => {
          if (ceManageTarget) openCePicker(ceManageTarget, "replace", ce.id);
        }}
      />

      {supportSettingsOpen && (
        <SupportSettingsDialog
          open={supportSettingsOpen}
          project={activeProject}
          servant={supportPinned}
          portraitSrc={supportPinned ? portraitMap[supportPinned.variantKey] : null}
          slotNumber={displaySlots.findIndex(slot => slot.type === "support") + 1}
          craftEssenceGroups={[
            (() => {
              const slot = displaySlots.find(item => item.type === "support");
              const ces = slot?.craftEssences?.length ? slot.craftEssences : slot?.craftEssence ? [slot.craftEssence] : [];
              return { count: ces.length, images: ces.map(ce => ceCardMap[ce.id]) };
            })(),
            ...supportGrandCraftEssenceGroups.map((group, index) => ({ count: group.length, images: supportGrandCeCardSrcGroups[index] })),
          ]}
          onCraftEssenceOpen={(index, grandMode) => {
            const slot = displaySlots.find(item => item.type === "support");
            if (grandMode) openCeManager({ type: "grand", index });
            else if (slot) openCeManager({ type: "slot", slotId: slot.id });
          }}
          onOpenChange={setSupportSettingsOpen}
          onConfirm={handleSupportSettingsConfirm}
        />
      )}

      <AlertDialog.Root
        open={deleteConfirmOpen}
        onOpenChange={(open) => {
          setDeleteConfirmOpen(open);
          if (!open) setDeleteTargetSlotId(null);
        }}
      >
        <AlertDialog.Content maxWidth="420px">
          <AlertDialog.Title>确认删除从者</AlertDialog.Title>
          <AlertDialog.Description size="2">
            删除从者会同步清除所有指令设置，请自行检查指令设置是否需要重新配置。删除后无法撤销，请谨慎操作。
          </AlertDialog.Description>
          <Flex gap="3" mt="4" justify="end">
            <AlertDialog.Cancel>
              <Button variant="soft" color="gray">
                取消
              </Button>
            </AlertDialog.Cancel>
            <AlertDialog.Action>
              <Button
                color="red"
                onClick={() => {
                  if (deleteTargetSlotId) {
                    void handleDeleteConfirm(deleteTargetSlotId);
                  }
                  setDeleteConfirmOpen(false);
                  setDeleteTargetSlotId(null);
                }}
              >
                确认
              </Button>
            </AlertDialog.Action>
          </Flex>
        </AlertDialog.Content>
      </AlertDialog.Root>

      <AlertDialog.Root
        open={clearAllCeConfirmOpen}
        onOpenChange={(open) => {
          setClearAllCeConfirmOpen(open);
          if (!open) setClearAllCeTarget(null);
        }}
      >
        <AlertDialog.Content maxWidth="420px">
          <AlertDialog.Title>确认清空礼装</AlertDialog.Title>
          <AlertDialog.Description size="2">
            将删除这个槽位中已选择的全部礼装，是否继续？
          </AlertDialog.Description>
          <Flex gap="3" mt="4" justify="end">
            <AlertDialog.Cancel>
              <Button variant="soft" color="gray">取消</Button>
            </AlertDialog.Cancel>
            <AlertDialog.Action>
              <Button
                color="red"
                onClick={() => {
                  if (clearAllCeTarget) {
                    updateTargetCraftEssences(clearAllCeTarget, []);
                  }
                  setClearAllCeConfirmOpen(false);
                  setClearAllCeTarget(null);
                }}
              >
                删除全部
              </Button>
            </AlertDialog.Action>
          </Flex>
        </AlertDialog.Content>
      </AlertDialog.Root>

      {portraitSlot?.servant && (
        <PortraitSelectDialog
          open={portraitSlotId != null}
          onOpenChange={(open) => {
            if (!open) setPortraitSlotId(null);
          }}
          servantId={portraitSlot.servant.id}
          variantKey={portraitSlot.servant.variantKey}
          servantName={portraitSlot.servant.name_cn}
          onSaved={() => setPortraitRefreshKey((k) => k + 1)}
        />
      )}
    </>
  );
}
