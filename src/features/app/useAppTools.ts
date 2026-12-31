import type { DownloadEvent } from "@tauri-apps/plugin-updater";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  type ActionLogMeta,
  type AttackLogMeta,
  type LogLevel
} from "../../operationLog";
import { invoke, listen } from "../../tauri";
import { UPDATE_CHECK_CANCELLED } from "../../types/applicationUpdate";
import type { SelfCheckStatus } from "../../types/selfCheck";
import { checkApplicationUpdate, type ApplicationUpdate } from "../settings/applicationUpdate";
import { BAIDU_MIRROR, QUARK_MIRROR } from "../status/downloadMirrors";

export type UpdateCheckNotice = {
  kind: "upToDate" | "error";
  message: string;
} | null;

function updateCheckError(error: unknown) {
  const detail = String(error);
  if (/error sending request|timed?\s*out|dns|network|offline|failed to fetch|connection (?:refused|reset)|超时|网络连接/i.test(detail)) {
    return `检查更新失败: 国内网络直连 GitHub 可能超时或连接中断。请开启代理后重试，或从夸克网盘（${QUARK_MIRROR}）、百度网盘（${BAIDU_MIRROR}）下载安装包覆盖安装。原始错误：${detail}`;
  }
  return `检查更新失败: ${detail}`;
}

const UPDATE_WAIT_MS = 30_000;
const UPDATE_RETRY_MS = 100;

export function useAppTools({
  appendOperationLog,
  handleOperationLogOpenChange,
  handleUpdateLogOpenChange,
  setSelfCheckError,
  setSelfCheckLoading,
  setSelfCheckOpen,
  setSelfCheckStatus,
  setUpdateCheckNotice,
  setUpdateInstallError,
  setUpdateInstalling,
  setUpdateProgressText,
}: {
  appendOperationLog: (message: string, level?: LogLevel, attack?: AttackLogMeta | null, action?: ActionLogMeta | null) => void;
  handleOperationLogOpenChange: (open: boolean) => void;
  handleUpdateLogOpenChange: (open: boolean) => void;
  setSelfCheckError: React.Dispatch<React.SetStateAction<string | null>>;
  setSelfCheckLoading: React.Dispatch<React.SetStateAction<boolean>>;
  setSelfCheckOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setSelfCheckStatus: React.Dispatch<React.SetStateAction<SelfCheckStatus | null>>;
  setUpdateCheckNotice?: React.Dispatch<React.SetStateAction<UpdateCheckNotice>>;
  setUpdateInstallError: React.Dispatch<React.SetStateAction<string | null>>;
  setUpdateInstalling: React.Dispatch<React.SetStateAction<boolean>>;
  setUpdateProgressText: React.Dispatch<React.SetStateAction<string | null>>;
}) {
  const [availableUpdate, setAvailableUpdate] = useState<ApplicationUpdate | null>(null);
  const [manualCheck, setManualCheck] = useState(false);
  const [snoozedVersion, setSnoozedVersion] = useState<string | null>(null);
  const retryWhenOnlineRef = useRef(false);
  const [updateCheckMode, setUpdateCheckMode] = useState<"automatic" | "manual" | null>(null);
  const inFlightCheckRef = useRef<Promise<void> | null>(null);
  const promoteToManualRef = useRef(false);
  const installingRef = useRef<ApplicationUpdate | null>(null);
  const installBroadcastSeqRef = useRef(0);
  const downloadedUpdate = useRef<ApplicationUpdate | null>(null);
  const activeResource = useRef<ApplicationUpdate | null>(null);
  const mounted = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (activeResource.current !== installingRef.current) {
        void activeResource.current?.close().catch(console.error);
      }
      activeResource.current = null;
    };
  }, []);

  const replaceUpdate = useCallback((next: ApplicationUpdate | null) => {
    if (!mounted.current) {
      void next?.close().catch(console.error);
      return;
    }
    const previous = activeResource.current;
    activeResource.current = next;
    downloadedUpdate.current = null;
    setAvailableUpdate(next);
    if (previous && previous !== next && previous !== installingRef.current) {
      void previous.close().catch(console.error);
    }
  }, []);

  const clearManualReminder = useCallback((version: string | null) => {
    if (version && activeResource.current?.version === version) setManualCheck(false);
  }, []);

  const isSuperseded = useCallback(async (version: string) => {
    try {
      return await invoke<boolean>("is_application_update_superseded", { version }) === true;
    } catch (err) {
      appendOperationLog(`核验已安装版本失败：${String(err)}`, "warn");
      return false;
    }
  }, [appendOperationLog]);

  const retireUpdate = useCallback((update: ApplicationUpdate) => {
    if (activeResource.current !== update) return;
    replaceUpdate(null);
    handleUpdateLogOpenChange(false);
    setUpdateInstallError(null);
    setUpdateProgressText(null);
  }, [handleUpdateLogOpenChange, replaceUpdate, setUpdateInstallError, setUpdateProgressText]);

  useEffect(() => {
    const unlisten = listen<string>("application-update-installed", async () => {
      installBroadcastSeqRef.current += 1;
      const update = activeResource.current;
      if (update && await isSuperseded(update.version)) retireUpdate(update);
    });
    return () => { void unlisten.then((fn) => fn()); };
  }, [isSuperseded, retireUpdate]);

  const checkForUpdates = useCallback((manual: boolean): Promise<void> => {
    if (installingRef.current) return Promise.resolve();
    if (manual) {
      promoteToManualRef.current = true;
      setUpdateCheckMode("manual");
      setUpdateCheckNotice?.(null);
      setUpdateInstallError(null);
    }
    if (inFlightCheckRef.current) return inFlightCheckRef.current;
    if (!manual) setUpdateCheckMode("automatic");

    const check = async () => {
      let sequence = installBroadcastSeqRef.current;
      let requestManual = manual;
      try {
        let update = await checkApplicationUpdate(manual);
        if (update === UPDATE_CHECK_CANCELLED && !manual && promoteToManualRef.current && mounted.current) {
          requestManual = true;
          update = await checkApplicationUpdate(true);
        }
        if (update === UPDATE_CHECK_CANCELLED) return;
        // An install may complete between the backend's last check and this
        // window receiving the result, including while verification is pending.
        while (update && sequence !== installBroadcastSeqRef.current) {
          sequence = installBroadcastSeqRef.current;
          if (await isSuperseded(update.version)) {
            void update.close().catch(console.error);
            update = null;
          }
        }
        retryWhenOnlineRef.current = false;
        setUpdateProgressText(null);
        replaceUpdate(update);
        const showResult = promoteToManualRef.current;
        setManualCheck(showResult);
        if (showResult) setSnoozedVersion(null);
        setUpdateInstallError(null);
        if (update) {
          setUpdateCheckNotice?.(null);
          if (showResult) handleUpdateLogOpenChange(true);
        } else {
          handleUpdateLogOpenChange(false);
          if (showResult) {
            setUpdateCheckNotice?.({ kind: "upToDate", message: "当前已是最新版本" });
            handleOperationLogOpenChange(true);
            appendOperationLog("当前已是最新版本");
          }
        }
      } catch (err) {
        if (!requestManual) retryWhenOnlineRef.current = true;
        const message = updateCheckError(err);
        if (promoteToManualRef.current) {
          setUpdateCheckNotice?.({ kind: "error", message });
          handleOperationLogOpenChange(true);
        }
        appendOperationLog(message, "warn");
      } finally {
        inFlightCheckRef.current = null;
        promoteToManualRef.current = false;
        setUpdateCheckMode(null);
      }
    };
    inFlightCheckRef.current = check();
    return inFlightCheckRef.current;
  }, [appendOperationLog, handleOperationLogOpenChange, handleUpdateLogOpenChange, isSuperseded, replaceUpdate, setUpdateCheckNotice, setUpdateInstallError, setUpdateProgressText]);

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
    if (!availableUpdate?.canInstall || !availableUpdate.download || !availableUpdate.install ||
      activeResource.current !== availableUpdate || inFlightCheckRef.current || installingRef.current) return;
    installingRef.current = availableUpdate;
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
        if (activeResource.current !== availableUpdate) return;
        downloadedUpdate.current = availableUpdate;
      }
      setUpdateProgressText("准备安装");
      // False while a short task such as the device poll still runs.
      const deadline = Date.now() + UPDATE_WAIT_MS;
      while (await invoke<boolean>("begin_application_update", { version: availableUpdate.version }) === false) {
        if (activeResource.current !== availableUpdate) return;
        if (Date.now() >= deadline) throw "当前账号仍有后台操作，请等待完成后重试安装更新";
        await new Promise((resolve) => window.setTimeout(resolve, UPDATE_RETRY_MS));
      }
      updating = true;
      if (activeResource.current !== availableUpdate) return;
      setUpdateProgressText("正在安装");
      await availableUpdate.install();
      retireUpdate(availableUpdate);
      await invoke("mark_application_update_installed", { version: availableUpdate.version })
        .catch((err) => appendOperationLog(`同步已安装版本失败：${String(err)}`, "warn"));
      appendOperationLog("更新已安装，重启软件后生效");
      handleOperationLogOpenChange(true);
    } catch (err) {
      appendOperationLog(`安装更新失败: ${String(err)}`);
      setUpdateInstallError(String(err));
    } finally {
      if (updating) {
        await invoke("finish_application_update").catch(console.error);
      }
      installingRef.current = null;
      if (activeResource.current !== availableUpdate) void availableUpdate.close().catch(console.error);
      setUpdateInstalling(false);
    }
  }, [appendOperationLog, availableUpdate, retireUpdate, handleOperationLogOpenChange, handleUpdateLogOpenChange, setUpdateInstallError, setUpdateInstalling, setUpdateProgressText]);
  return {
    availableUpdate, checkForUpdates, handleInstallUpdate, retryWhenOnlineRef,
    updateCheckMode, manualCheck, clearManualReminder, snoozedVersion, setSnoozedVersion, runSelfCheck, saveAdbScreenshot,
  };
}
