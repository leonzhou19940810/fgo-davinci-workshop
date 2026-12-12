import type { DownloadEvent, Update } from "@tauri-apps/plugin-updater";
import { useCallback } from "react";
import {
  type ActionLogMeta,
  type AttackLogMeta,
  type LogLevel
} from "../../operationLog";
import { invoke } from "../../tauri";
import type { SelfCheckStatus } from "../../types/selfCheck";
import { checkApplicationUpdate } from "../settings/applicationUpdate";

export type UpdateCheckNotice = {
  kind: "upToDate" | "error";
  message: string;
} | null;

export function useAppTools({
  appendOperationLog,
  availableUpdate,
  downloadedUpdate,
  handleOperationLogOpenChange,
  handleUpdateLogOpenChange,
  setAvailableUpdate,
  setSelfCheckError,
  setSelfCheckLoading,
  setSelfCheckOpen,
  setSelfCheckStatus,
  setUpdateCheckNotice,
  setUpdateChecking,
  setUpdateInstallError,
  setUpdateInstalling,
  setUpdateProgressText,
  updateInProgress
}: {
  appendOperationLog: (message: string, level?: LogLevel, attack?: AttackLogMeta | null, action?: ActionLogMeta | null) => void;
  availableUpdate: Update | null;
  downloadedUpdate: React.MutableRefObject<Update | null>;
  handleOperationLogOpenChange: (open: boolean) => void;
  handleUpdateLogOpenChange: (open: boolean) => void;
  setAvailableUpdate: React.Dispatch<React.SetStateAction<Update | null>>;
  setSelfCheckError: React.Dispatch<React.SetStateAction<string | null>>;
  setSelfCheckLoading: React.Dispatch<React.SetStateAction<boolean>>;
  setSelfCheckOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setSelfCheckStatus: React.Dispatch<React.SetStateAction<SelfCheckStatus | null>>;
  setUpdateCheckNotice?: React.Dispatch<React.SetStateAction<UpdateCheckNotice>>;
  setUpdateChecking: React.Dispatch<React.SetStateAction<boolean>>;
  setUpdateInstallError: React.Dispatch<React.SetStateAction<string | null>>;
  setUpdateInstalling: React.Dispatch<React.SetStateAction<boolean>>;
  setUpdateProgressText: React.Dispatch<React.SetStateAction<string | null>>;
  updateInProgress: React.MutableRefObject<boolean>;
}) {
  const checkForUpdates = useCallback(async (manual: boolean) => {
    if (updateInProgress.current) return;
    updateInProgress.current = true;
    setUpdateChecking(true);
    setUpdateProgressText(null);
    if (manual) {
      setUpdateCheckNotice?.(null);
      setUpdateInstallError(null);
    }
    try {
      const update = await checkApplicationUpdate();
      downloadedUpdate.current = null;
      setAvailableUpdate(update);
      setUpdateInstallError(null);
      if (update) {
        setUpdateCheckNotice?.(null);
        handleUpdateLogOpenChange(true);
      } else {
        handleUpdateLogOpenChange(false);
        if (manual) {
          setUpdateCheckNotice?.({ kind: "upToDate", message: "当前已是最新版本" });
          handleOperationLogOpenChange(true);
          appendOperationLog("当前已是最新版本");
        }
      }
    } catch (err) {
      const message = `检查更新失败: ${String(err)}`;
      if (manual) {
        setUpdateCheckNotice?.({ kind: "error", message });
        handleOperationLogOpenChange(true);
      }
      appendOperationLog(message, "warn");
    } finally {
      updateInProgress.current = false;
      setUpdateChecking(false);
    }
  }, [appendOperationLog, downloadedUpdate, handleOperationLogOpenChange, handleUpdateLogOpenChange, setAvailableUpdate, setUpdateCheckNotice, setUpdateChecking, setUpdateInstallError, setUpdateProgressText, updateInProgress]);

  const runSelfCheck = useCallback(async () => {
    setSelfCheckOpen(true);
    setSelfCheckLoading(true);
    setSelfCheckError(null);
    setSelfCheckStatus(null);
    try {
      const next = await invoke<SelfCheckStatus>("get_self_check_status");
      setSelfCheckStatus(next);
    } catch (err) {
      setSelfCheckError(String(err));
    } finally {
      setSelfCheckLoading(false);
    }
  }, [setSelfCheckError, setSelfCheckLoading, setSelfCheckOpen, setSelfCheckStatus]);

  const saveAdbScreenshot = useCallback(async () => {
    handleOperationLogOpenChange(true);
    appendOperationLog("正在通过 ADB 截取原始截图...");
    try {
      const savedPath = await invoke<string | null>("save_adb_screenshot");
      if (savedPath) {
        appendOperationLog(`截图已保存: ${savedPath}`);
      } else {
        appendOperationLog("已取消保存截图");
      }
    } catch (err) {
      appendOperationLog(`截图失败: ${String(err)}`);
    }
  }, [appendOperationLog, handleOperationLogOpenChange]);

  const handleInstallUpdate = useCallback(async () => {
    if (!availableUpdate || updateInProgress.current) return;
    updateInProgress.current = true;
    setUpdateInstalling(true);
    setUpdateInstallError(null);
    handleUpdateLogOpenChange(true);

    let downloaded = 0;
    const formatProgress = (event: DownloadEvent) => {
      if (event.event === "Started") {
        downloaded = 0;
        const total = event.data.contentLength;
        setUpdateProgressText(total ? `0 / ${(total / 1024 / 1024).toFixed(1)} MB` : "开始下载");
        return;
      }
      if (event.event === "Progress") {
        downloaded += event.data.chunkLength;
        setUpdateProgressText(`${(downloaded / 1024 / 1024).toFixed(1)} MB`);
        return;
      }
      setUpdateProgressText("下载完成，准备安装");
    };

    let updating = false;
    try {
      if (downloadedUpdate.current !== availableUpdate) {
        setUpdateProgressText("准备下载");
        appendOperationLog(`开始下载更新 ${availableUpdate.version}…`);
        await availableUpdate.download(formatProgress);
        downloadedUpdate.current = availableUpdate;
      }
      setUpdateProgressText("准备安装");
      await invoke("begin_application_update");
      updating = true;
      setUpdateProgressText("正在安装");
      await availableUpdate.install();
      appendOperationLog("更新已安装，重启软件后生效");
      downloadedUpdate.current = null;
      setAvailableUpdate(null);
      setUpdateProgressText(null);
      handleOperationLogOpenChange(true);
    } catch (err) {
      appendOperationLog(`安装更新失败: ${String(err)}`);
      setUpdateInstallError(String(err));
    } finally {
      if (updating) {
        await invoke("finish_application_update").catch(console.error);
      }
      updateInProgress.current = false;
      setUpdateInstalling(false);
    }
  }, [appendOperationLog, availableUpdate, downloadedUpdate, handleOperationLogOpenChange, handleUpdateLogOpenChange, setAvailableUpdate, setUpdateInstallError, setUpdateInstalling, setUpdateProgressText, updateInProgress]);
  return { checkForUpdates, handleInstallUpdate, runSelfCheck, saveAdbScreenshot };
}
