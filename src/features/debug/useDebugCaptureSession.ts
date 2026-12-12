import { useCallback, useEffect } from "react";
import { invoke } from "../../tauri";
import type { LogEntry } from "./debugPageModel";
import type {
  AttackButtonResultDto,
  BattleSceneResultDto,
  DebugCaptureResult,
  DebugStreamFrameResultDto,
  DebugStreamStatusDto,
  EnhancementServantMatchResultDto,
  FindSupportsResultDto,
  NoblePhantasmMatchDto,
  ProbeResult
} from "./debugTypes";

export function useDebugCaptureSession({
  capturePollingInFlight,
  clearCommandCardResults,
  dynamicCapture,
  dynamicCapturePaused,
  log,
  screenNames,
  setAttackButton,
  setBattleScene,
  setCacheBuster,
  setCapture,
  setCapturing,
  setConnectingStream,
  setDisconnectingStream,
  setDynamicCapture,
  setDynamicCapturePaused,
  setDynamicNpGaugeDebug,
  setEnhancementServantResult,
  setLiveFrame,
  setNpGaugeSlots,
  setProbes,
  setSelectedScreen,
  setStreamStatus,
  setSupportResult
}: {
  capturePollingInFlight: React.MutableRefObject<boolean>;
  clearCommandCardResults: () => void;
  dynamicCapture: boolean;
  dynamicCapturePaused: boolean;
  log: (message: string, level?: LogEntry["level"]) => void;
  screenNames: string[];
  setAttackButton: React.Dispatch<React.SetStateAction<AttackButtonResultDto | null>>;
  setBattleScene: React.Dispatch<React.SetStateAction<BattleSceneResultDto | null>>;
  setCacheBuster: React.Dispatch<React.SetStateAction<number>>;
  setCapture: React.Dispatch<React.SetStateAction<DebugCaptureResult | null>>;
  setCapturing: React.Dispatch<React.SetStateAction<boolean>>;
  setConnectingStream: React.Dispatch<React.SetStateAction<boolean>>;
  setDisconnectingStream: React.Dispatch<React.SetStateAction<boolean>>;
  setDynamicCapture: React.Dispatch<React.SetStateAction<boolean>>;
  setDynamicCapturePaused: React.Dispatch<React.SetStateAction<boolean>>;
  setDynamicNpGaugeDebug: React.Dispatch<React.SetStateAction<boolean>>;
  setEnhancementServantResult: React.Dispatch<React.SetStateAction<EnhancementServantMatchResultDto | null>>;
  setLiveFrame: React.Dispatch<React.SetStateAction<DebugStreamFrameResultDto | null>>;
  setNpGaugeSlots: React.Dispatch<React.SetStateAction<NoblePhantasmMatchDto[]>>;
  setProbes: React.Dispatch<React.SetStateAction<ProbeResult[]>>;
  setSelectedScreen: React.Dispatch<React.SetStateAction<string>>;
  setStreamStatus: React.Dispatch<React.SetStateAction<DebugStreamStatusDto | null>>;
  setSupportResult: React.Dispatch<React.SetStateAction<FindSupportsResultDto | null>>;
}) {
  const captureFrame = useCallback(
    async (options: { logResult: boolean; clearOverlays: boolean }) => {
      const result = await invoke<DebugCaptureResult>("debug_capture");
      setCapture(result);
      setLiveFrame(null);
      setCacheBuster(Date.now());
      if (options.clearOverlays) {
        setProbes([]);
        clearCommandCardResults();
        setNpGaugeSlots([]);
        setBattleScene(null);
        setAttackButton(null);
        setSupportResult(null);
        setEnhancementServantResult(null);
      }
      if (options.logResult) {
        log(
          `截图成功 | 画面 = ${result.screen} (score=${result.score.toFixed(3)})` +
          (result.screenSize
            ? ` | 设备 = ${result.screenSize.w}×${result.screenSize.h}`
            : "")
        );
      }
      if (result.screen !== "Unknown" && screenNames.includes(result.screen)) {
        setSelectedScreen(result.screen);
      }
    },
    [clearCommandCardResults, log, screenNames, setAttackButton, setBattleScene, setCacheBuster, setCapture, setEnhancementServantResult, setLiveFrame, setNpGaugeSlots, setProbes, setSelectedScreen, setSupportResult]
  );

  const handleCapture = useCallback(async () => {
    setCapturing(true);
    log("调用 debug_capture…");
    try {
      await captureFrame({ logResult: true, clearOverlays: true });
    } catch (err) {
      log(`debug_capture 失败: ${err}`, "error");
    } finally {
      setCapturing(false);
    }
  }, [captureFrame, log, setCapturing]);

  const handleConnectStream = useCallback(async () => {
    setConnectingStream(true);
    log("连接 scrcpy debug 视频流…");
    try {
      const status = await invoke<DebugStreamStatusDto>("debug_stream_connect");
      setStreamStatus(status);
      log(
        status.screenSize
          ? `scrcpy 已连接 | ${status.screenSize.w}×${status.screenSize.h}`
          : "scrcpy 已连接"
      );
    } catch (err) {
      log(`连接 scrcpy 失败: ${err}`, "error");
    } finally {
      setConnectingStream(false);
    }
  }, [log, setConnectingStream, setStreamStatus]);

  const handleDisconnectStream = useCallback(async () => {
    setDisconnectingStream(true);
    log("断开 scrcpy debug 视频流…");
    try {
      const status = await invoke<DebugStreamStatusDto>("debug_stream_disconnect");
      setStreamStatus(status);
      setDynamicCapture(false);
      setDynamicNpGaugeDebug(false);
      setLiveFrame(null);
      log("scrcpy 已断开");
    } catch (err) {
      log(`断开 scrcpy 失败: ${err}`, "error");
    } finally {
      setDisconnectingStream(false);
    }
  }, [log, setDisconnectingStream, setDynamicCapture, setDynamicNpGaugeDebug, setLiveFrame, setStreamStatus]);

  const handleToggleDynamicCapture = useCallback(() => {
    setDynamicCapture((enabled) => {
      const next = !enabled;
      if (next) {
        setDynamicCapturePaused(false);
      }
      log(next ? "动态画面读取已开启，每 0.2 秒刷新" : "动态画面读取已停止");
      return next;
    });
  }, [log, setDynamicCapture, setDynamicCapturePaused]);

  const handleToggleDynamicCapturePaused = useCallback(() => {
    setDynamicCapturePaused((paused) => {
      const next = !paused;
      log(next ? "动态画面读取已暂停" : "动态画面读取已继续");
      return next;
    });
  }, [log, setDynamicCapturePaused]);

  useEffect(() => {
    if (!dynamicCapture || dynamicCapturePaused) return;

    let cancelled = false;
    const poll = async () => {
      if (capturePollingInFlight.current) return;
      capturePollingInFlight.current = true;
      try {
        const frame = await invoke<DebugStreamFrameResultDto>(
          "debug_stream_frame",
          { detectScreen: false }
        );
        setLiveFrame(frame);
        setStreamStatus({
          connected: true,
          screenSize: { w: frame.width, h: frame.height },
        });
      } catch (err) {
        if (!cancelled) {
          log(`动态画面读取失败: ${err}`, "error");
          setDynamicCapture(false);
        }
      } finally {
        capturePollingInFlight.current = false;
      }
    };

    poll();
    const intervalId = window.setInterval(poll, 200);
    return () => {
      cancelled = true;
      window.clearInterval(intervalId);
    };
  }, [capturePollingInFlight, dynamicCapture, dynamicCapturePaused, log, setDynamicCapture, setLiveFrame, setStreamStatus]);
  return { handleCapture, handleConnectStream, handleDisconnectStream, handleToggleDynamicCapture, handleToggleDynamicCapturePaused };
}
