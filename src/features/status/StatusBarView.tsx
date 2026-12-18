import { BlackScreenWarning } from "./BlackScreenWarning";
import {
  ClockIcon,
  Cross1Icon,
  DesktopIcon,
  HamburgerMenuIcon,
  Link2Icon,
  MagnifyingGlassIcon,
  MoonIcon,
  ReaderIcon,
  SunIcon
} from "@radix-ui/react-icons";
import { useState } from "react";
import { Box, Button, Checkbox, Dialog, DropdownMenu, Flex, IconButton, Popover, Spinner, Text, TextField } from "@radix-ui/themes";
import { convertFileSrc, invoke, openExternalUrl } from "../../tauri";
import { SERVERS, SERVER_LABELS } from "../../types/server";
import { ProfileMenu } from "../profiles/ProfileMenu";
import { BattleRunStatusPanel } from "./BattleRunStatusPanel";
import { EmulatorSelector } from "./EmulatorSelector";
import { OperationLogMessage } from "./OperationLogMessage";
import { RecognitionDiagnosticActions } from "./RecognitionDiagnosticActions";
import { SupportAuthorDialog } from "./SupportAuthorDialog";
import { UpdateLogPanel } from "./UpdateLogPanel";
import { useStatusBar } from "./useStatusBar";

export function StatusBarView({
  availableUpdate,
  battleDailyStatistics,
  battleRunStatus,
  battleRunStatusOpen,
  checking,
  deviceDialogOpen,
  devicePreviews,
  deviceScanError,
  deviceScanState,
  emulatorDialogOpen,
  emulatorSupported,
  handleConnect,
  handleManualAddDevice,
  handleManualDeviceOpenChange,
  handleResetAdb,
  maintainAdb,
  handleSelectDevice,
  handleServerChange,
  handleThemeToggle,
  logEndRef,
  manualDeviceBusy,
  manualDeviceError,
  manualDeviceOpen,
  manualHost,
  manualPort,
  navigationDisabled,
  onBattleRunStatusOpenChange,
  onInstallUpdate,
  onOpenDebug,
  onOpenSettings,
  onOperationLogOpenChange,
  onStopBattle,
  onThemeChange,
  onUpdateLogOpenChange,
  operationLogFaces,
  operationLogOpen,
  operationLogSkillIcons,
  operationLogs,
  refreshDevicePreviews,
  resettingAdb,
  runnerRunning,
  selectingSerial,
  servantById,
  server,
  setDeviceDialogOpen,
  setEmulatorDialogOpen,
  setEmulatorSupported,
  setManualDeviceError,
  setManualDeviceOpen,
  setManualHost,
  setManualPort,
  setShowDebugLogs,
  showDebugLogs,
  status,
  theme,
  themePreference,
  updateChecking,
  updateInstallError,
  updateInstalling,
  updateLogOpen,
  updateProgressText,
  visibleOperationLogs
}: ReturnType<typeof useStatusBar>) {
  const [exportingDiag, setExportingDiag] = useState(false);
  const [diagExportMessage, setDiagExportMessage] = useState<string | null>(null);

  const handleExportLocalDiagnostic = async () => {
    setExportingDiag(true);
    setDiagExportMessage(null);
    try {
      const savedPath = await invoke<string | null>("export_workflow_diagnostic_bundle", {
        workflowKind: "operationLog",
        reason: "用户手动导出本地脱敏诊断包",
      });
      setDiagExportMessage(savedPath ? `已保存脱敏诊断包：${savedPath}` : "已取消导出");
    } catch (error) {
      setDiagExportMessage(`导出失败：${String(error)}`);
    } finally {
      setExportingDiag(false);
    }
  };

  return (
    <>
      <EmulatorSelector
        disabled={runnerRunning}
        open={emulatorDialogOpen}
        onOpenChange={setEmulatorDialogOpen}
        onSupportChange={setEmulatorSupported}
      />
      <Dialog.Root open={deviceDialogOpen} onOpenChange={setDeviceDialogOpen}>
        <Dialog.Content maxWidth="720px" className="adb-device-dialog">
          <Flex align="center" justify="between" gap="3" mb="3">
            <Box>
              <Dialog.Title>选择 ADB 设备</Dialog.Title>
              <Dialog.Description size="2" color="gray">
                选择后会保存该连接，下次优先使用。
              </Dialog.Description>
            </Box>
            <Flex align="center" gap="2">
              <Button
                size="1"
                variant="soft"
                color="gray"
                disabled={deviceScanState === "loading" || selectingSerial != null || manualDeviceBusy}
                onClick={() => {
                  setManualDeviceOpen(true);
                  setManualDeviceError(null);
                }}
              >
                <Link2Icon width={14} height={14} />
                手动添加
              </Button>
              <Button
                size="1"
                variant="soft"
                color="gray"
                disabled={deviceScanState === "loading" || selectingSerial != null}
                onClick={refreshDevicePreviews}
              >
                {deviceScanState === "loading" ? <Spinner size="1" /> : <Link2Icon width={14} height={14} />}
                重新扫描
              </Button>
            </Flex>
          </Flex>

          {status.hint && <Text as="p" size="2" color="orange" mb="2">{status.hint}</Text>}
          <Flex gap="2" wrap="wrap" mb="3">
            <Button size="1" color="gray" variant="soft"
              disabled={runnerRunning || resettingAdb || deviceScanState === "loading" || selectingSerial != null}
              onClick={() => void maintainAdb("clear_selected_adb_device")}>清除设备选择</Button>
            <Button size="1" variant="soft"
              disabled={runnerRunning || resettingAdb || deviceScanState === "loading" || selectingSerial != null}
              onClick={() => void maintainAdb("restart_adb_server")}>重启 ADB 服务</Button>
          </Flex>
          {deviceScanState === "loading" && (
            <Flex direction="column" align="center" justify="center" gap="3" className="adb-device-dialog-state">
              <Spinner size="3" />
              <Text size="2" color="gray">正在读取现有 ADB 设备…</Text>
            </Flex>
          )}

          {deviceScanState === "empty" && (
            <Flex direction="column" align="center" justify="center" gap="3" className="adb-device-dialog-state">
              <DesktopIcon width={28} height={28} style={{ color: "var(--gray-9)" }} />
              <Text size="2" color="gray">未检测到可用 ADB 设备</Text>
              <Button size="1" variant="soft" onClick={refreshDevicePreviews}>重新扫描</Button>
            </Flex>
          )}

          {deviceScanState === "error" && (
            <Flex direction="column" align="center" justify="center" gap="3" className="adb-device-dialog-state">
              <Text size="2" color="red">{deviceScanError ?? "读取 ADB 设备失败"}</Text>
              <Button size="1" variant="soft" onClick={refreshDevicePreviews}>重新扫描</Button>
            </Flex>
          )}

          {deviceScanState === "ready" && (
            <Box>
              {devicePreviews.length === 1 && devicePreviews[0].selected && (
                <Text size="2" color="gray" as="p" mb="2">
                  已自动选择：{devicePreviews[0].serial}
                </Text>
              )}
              {devicePreviews.some(device => device.blackScreen) && <BlackScreenWarning singleFrame />}
              <div className="adb-device-grid">
                {devicePreviews.map((device) => (
                  <button
                    key={device.serial}
                    type="button"
                    className={`adb-device-card ${device.selected ? "adb-device-card--selected" : ""}`}
                    disabled={selectingSerial != null}
                    onClick={() => handleSelectDevice(device.serial)}
                  >
                    <span className="adb-device-preview">
                      {device.previewPath ? <img src={convertFileSrc(device.previewPath)} alt={`${device.serial} 截图`} /> : <DesktopIcon />}
                    </span>
                    <span className="adb-device-meta">
                      {device.emulatorLabel && <Text size="2" weight="bold">{device.emulatorLabel}</Text>}
                      <span className="adb-device-serial">{device.serial}</span>
                      {device.blackScreen && <Text size="1" color="amber">本次截图为纯黑</Text>}
                      {device.description && (
                        <span className="adb-device-description">{device.description}</span>
                      )}
                      {device.selectedMumu && <span className="adb-device-mumu">所选 MuMu 设备</span>}
                      {device.selected && <span className="adb-device-selected">当前选择</span>}
                    </span>
                    {selectingSerial === device.serial && (
                      <span className="adb-device-card-spinner"><Spinner size="1" /></span>
                    )}
                  </button>
                ))}
              </div>
            </Box>
          )}
        </Dialog.Content>
      </Dialog.Root>

      <Dialog.Root open={manualDeviceOpen} onOpenChange={handleManualDeviceOpenChange}>
        <Dialog.Content maxWidth="360px">
          <Dialog.Title>手动添加 ADB 设备</Dialog.Title>
          <Dialog.Description size="2" color="gray">
            输入设备的 IP 地址或主机名及 ADB 端口。
          </Dialog.Description>
          <form onSubmit={(event) => {
            event.preventDefault();
            handleManualAddDevice();
          }}>
            <Flex gap="2" mt="3">
              <Flex direction="column" gap="1" flexGrow="1" minWidth="0">
                <Text as="label" htmlFor="manual-adb-host" size="2">地址</Text>
                <TextField.Root
                  id="manual-adb-host"
                  size="2"
                  value={manualHost}
                  autoCapitalize="none"
                  spellCheck={false}
                  disabled={manualDeviceBusy}
                  onChange={(event) => setManualHost(event.target.value)}
                />
              </Flex>
              <Flex direction="column" gap="1" width="88px" flexShrink="0">
                <Text as="label" htmlFor="manual-adb-port" size="2">端口</Text>
                <TextField.Root
                  id="manual-adb-port"
                  size="2"
                  value={manualPort}
                  inputMode="numeric"
                  disabled={manualDeviceBusy}
                  onChange={(event) => setManualPort(event.target.value)}
                />
              </Flex>
            </Flex>
            {manualDeviceError && (
              <Text size="1" color="red" as="p" mt="2" role="alert">{manualDeviceError}</Text>
            )}
            <Flex justify="end" gap="2" mt="4">
              <Dialog.Close>
                <Button type="button" size="2" variant="soft" color="gray">
                  {manualDeviceBusy ? "关闭" : "取消"}
                </Button>
              </Dialog.Close>
              <Button type="submit" size="2" disabled={manualDeviceBusy}>
                {manualDeviceBusy ? <Spinner size="1" /> : null}
                添加
              </Button>
            </Flex>
          </form>
        </Dialog.Content>
      </Dialog.Root>

      {operationLogOpen && (
        <Box className="operation-log-panel">
          <Flex align="center" justify="between" className="operation-log-header">
            <Text size="1" weight="bold">操作日志</Text>
            <Flex align="center" gap="2">
              <RecognitionDiagnosticActions />
              <Button
                size="1"
                variant="soft"
                color="gray"
                disabled={exportingDiag}
                onClick={() => void handleExportLocalDiagnostic()}
              >
                {exportingDiag ? "导出中…" : "导出脱敏诊断包"}
              </Button>
              <label className="operation-log-debug-toggle">
                <Checkbox
                  size="1"
                  checked={showDebugLogs}
                  onCheckedChange={(checked) => setShowDebugLogs(checked === true)}
                />
                <Text size="1">显示调试</Text>
              </label>
              <IconButton
                variant="ghost"
                color="gray"
                aria-label="关闭操作日志"
                onClick={() => onOperationLogOpenChange?.(false)}
              >
                <Cross1Icon width={15} height={15} />
              </IconButton>
            </Flex>
          </Flex>
          <Box className="operation-log-list">
            {diagExportMessage && (
              <div className="operation-log-entry">
                <span className="operation-log-msg" role="status">{diagExportMessage}</span>
              </div>
            )}
            {visibleOperationLogs.length === 0 && (
              <Text size="2" className="operation-log-placeholder">
                {operationLogs.length === 0 ? "等待启动…" : "没有可见日志（开启显示调试查看更多）"}
              </Text>
            )}
            {visibleOperationLogs.map((entry, index) => (
              <div
                key={index}
                className={[
                  "operation-log-entry",
                  entry.level === "warn" ? "operation-log-entry--warn" : "",
                  entry.level === "debug" || entry.level === "localDebug"
                    ? "operation-log-entry--debug"
                    : "",
                ].filter(Boolean).join(" ")}
              >
                <span className="operation-log-time">{entry.time}</span>
                <span className="operation-log-msg">
                  <OperationLogMessage
                    entry={entry}
                    servantById={servantById}
                    faceSrcByServantId={operationLogFaces}
                    skillIcons={operationLogSkillIcons}
                  />
                </span>
              </div>
            ))}
            <div ref={logEndRef} />
          </Box>
        </Box>
      )}
      {battleRunStatusOpen && (
        <BattleRunStatusPanel
          status={battleRunStatus}
          dailyStatistics={battleDailyStatistics}
          onStop={onStopBattle}
          onClose={() => onBattleRunStatusOpenChange?.(false)}
        />
      )}
      {availableUpdate && updateLogOpen && (
        <UpdateLogPanel
          update={availableUpdate}
          checking={updateChecking}
          installing={updateInstalling}
          progress={updateProgressText}
          onInstall={onInstallUpdate}
          error={updateInstallError}
          onClose={() => onUpdateLogOpenChange?.(false)}
        />
      )}
      <Flex className="status-bar" align="center" justify="between">
        <Flex align="center">
          <ProfileMenu onOpenSettings={onOpenSettings} settingsDisabled={navigationDisabled} />
          <Button
            type="button"
            size="1"
            variant="solid"
            color="gray"
            className="status-log-btn"
            aria-pressed={operationLogOpen}
            onClick={() => onOperationLogOpenChange?.(!operationLogOpen)}
          >
            <HamburgerMenuIcon width={14} height={14} />
            <Text size="1">操作日志</Text>
          </Button>
          <Button
            type="button"
            size="1"
            variant="solid"
            color="gray"
            className="status-run-btn"
            aria-pressed={battleRunStatusOpen}
            onClick={() => onBattleRunStatusOpenChange?.(!battleRunStatusOpen)}
          >
            <ClockIcon width={14} height={14} />
            <Text size="1">
              运行状态
              {battleRunStatus != null
                ? `（${battleRunStatus.completedRuns}${battleRunStatus.maxRuns != null ? `/${battleRunStatus.maxRuns}` : ""
                } 次）`
                : ""}
            </Text>
          </Button>
          {availableUpdate && (
            <Button
              type="button"
              size="1"
              variant="solid"
              color="gray"
              className="status-log-btn"
              aria-pressed={updateLogOpen}
              onClick={() => onUpdateLogOpenChange?.(!updateLogOpen)}
            >
              <ReaderIcon width={14} height={14} />
              <Text size="1">更新日志</Text>
            </Button>
          )}
        </Flex>

        <Flex align="center" justify="end" gap="1">
          {availableUpdate && (
            <Button
              type="button"
              size="1"
              variant="solid"
              className="status-update-btn"
              disabled={availableUpdate.canInstall && (updateInstalling || updateChecking)}
              onClick={availableUpdate.canInstall
                ? onInstallUpdate
                : () => void openExternalUrl(availableUpdate.releaseUrl).catch(console.error)}
            >
              {availableUpdate.canInstall && (updateInstalling || updateChecking) && <Spinner size="1" />}
              <Text size="1">
                {!availableUpdate.canInstall
                  ? `新版本 v${availableUpdate.version}`
                  : updateInstalling
                    ? updateProgressText ?? "更新中…"
                    : updateChecking
                      ? "检测中…"
                      : "更新"}
              </Text>
            </Button>
          )}
          <SupportAuthorDialog />
          {onOpenDebug && (
            <Button
              type="button"
              size="1"
              variant="solid"
              color="gray"
              className="status-debug-btn"
              disabled={navigationDisabled}
              onClick={onOpenDebug}
            >
              <MagnifyingGlassIcon width={12} height={12} />
              <Text size="1">CV 调试</Text>
            </Button>
          )}
          {theme && onThemeChange && (
            <Button
              type="button"
              size="1"
              variant="solid"
              color="gray"
              className="status-theme-btn"
              aria-label={`切换主题模式，当前${themePreference === "system"
                ? "跟随系统"
                : theme === "dark"
                  ? "深色"
                  : "浅色"
                }`}
              onClick={handleThemeToggle}
            >
              {themePreference === "system" ? (
                <DesktopIcon width={12} height={12} />
              ) : theme === "dark" ? (
                <MoonIcon width={12} height={12} />
              ) : (
                <SunIcon width={12} height={12} />
              )}
              <Text size="1">
                {themePreference === "system"
                  ? "系统"
                  : theme === "dark"
                    ? "深色"
                    : "浅色"}
              </Text>
            </Button>
          )}
          <DropdownMenu.Root>
            <DropdownMenu.Trigger>
              <Button
                type="button"
                size="1"
                variant="solid"
                color="gray"
                className="status-server-btn"
                disabled={runnerRunning}
              >
                <Text size="1">{SERVER_LABELS[server]}</Text>
              </Button>
            </DropdownMenu.Trigger>
            <DropdownMenu.Content>
              <DropdownMenu.RadioGroup value={server} onValueChange={handleServerChange}>
                {SERVERS.map((option) => (
                  <DropdownMenu.RadioItem key={option} value={option}>
                    {SERVER_LABELS[option]}
                  </DropdownMenu.RadioItem>
                ))}
              </DropdownMenu.RadioGroup>
            </DropdownMenu.Content>
          </DropdownMenu.Root>
          {status.issue ? (
            <Button type="button" size="1" variant="soft" color="orange" title={status.hint ?? undefined}
              onClick={() => { setDeviceDialogOpen(true); refreshDevicePreviews(); }}>
              {status.issue === "selected_offline" ? "原设备离线 · 点击切换"
                : status.issue === "multiple_devices" ? `检测到 ${status.availableCount} 台设备 · 点击选择`
                : status.issue === "ldplayer_adb_disabled" ? "雷电需开启 ADB" : "点击选择设备"}
            </Button>
          ) : (
          <Popover.Root>
            <Popover.Trigger>
              <Button type="button" size="1" variant="solid" color="gray" className="status-trigger">
                <span
                  className={`status-dot ${status.connected ? "connected" : "disconnected"}`}
                />
                <Text size="1" className="status-label">
                  {status.connected ? "游戏已连接" : "游戏未连接"}
                </Text>
              </Button>
            </Popover.Trigger>
            <Popover.Content side="top" align="end" size="1" className="status-popover">
              <Flex direction="column" gap="3">
                <Button
                  size="1"
                  variant="soft"
                  disabled={deviceScanState === "loading"}
                  onClick={() => {
                    setDeviceDialogOpen(true);
                    refreshDevicePreviews();
                  }}
                >
                  {deviceScanState === "loading" ? <Spinner size="1" /> : <DesktopIcon width={14} height={14} />}
                  选择设备
                </Button>

                {emulatorSupported && (
                  <Button size="1" variant="soft" disabled={runnerRunning}
                    onClick={() => setEmulatorDialogOpen(true)}>
                    <DesktopIcon width={14} height={14} />选择模拟器
                  </Button>
                )}

                <Button
                  size="1"
                  variant="soft"
                  color="gray"
                  disabled={resettingAdb}
                  onClick={handleResetAdb}
                >
                  {resettingAdb ? <Spinner size="1" /> : <Link2Icon width={14} height={14} />}
                  {resettingAdb ? "重置中…" : "重置 ADB"}
                </Button>

                {status.connected ? (
                  <Flex align="center" gap="2">
                    <DesktopIcon width={14} height={14} style={{ color: "var(--gray-10)", flexShrink: 0 }} />
                    <Text size="2" weight="medium">{status.deviceName}</Text>
                  </Flex>
                ) : (
                  <Flex direction="column" gap="2">
                    <Text size="2" color="gray">未检测到游戏设备</Text>
                    <Button
                      size="1"
                      variant="soft"
                      disabled={checking}
                      onClick={handleConnect}
                    >
                      {checking ? (
                        <Spinner size="1" />
                      ) : (
                        <Link2Icon width={14} height={14} />
                      )}
                      {checking ? "检测中…" : "连接"}
                    </Button>
                  </Flex>
                )}
              </Flex>
            </Popover.Content>
          </Popover.Root>
          )}
        </Flex>
      </Flex>
    </>
  );
}
