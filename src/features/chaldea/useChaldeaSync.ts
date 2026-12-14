import { useCallback, useEffect, useRef, useState } from "react";
import { invoke, listen } from "../../tauri";
import type { ChaldeaWorkspace } from "../../types/chaldeaAccount";
import type { ManualImportOutcome, CaptureAppList, CaptureAuthorizationPrompt, CaptureClientContext } from "../../types/packetCapture";
import { getPacketCaptureApps, getPacketCaptureAuthorization, selectPacketCaptureApp, submitPacketCaptureApiKey } from "../packet-capture/packetCaptureApi";

function isAuthorizationPrompt(value: unknown): value is CaptureAuthorizationPrompt {
  return Boolean(
    value &&
    typeof value === "object" &&
    typeof (value as CaptureAuthorizationPrompt).requestId === "string" &&
    typeof (value as CaptureAuthorizationPrompt).acceptingInput === "boolean",
  );
}

export function useChaldeaSync() {
  const [workspace, setWorkspace] = useState<ChaldeaWorkspace | null>(null);
  const [error, setError] = useState("");
  const [readError, setReadError] = useState("");
  const [operation, setOperation] = useState<"sync" | "stop" | null>(null);
  const [clients, setClients] = useState<CaptureAppList | null>(null);
  const [authorization, setAuthorization] = useState<CaptureAuthorizationPrompt | null>(null);
  const [clientOperation, setClientOperation] = useState<"load" | "select" | null>(null);
  const [clientError, setClientError] = useState<string | null>(null);
  const alive = useRef(true);
  const epoch = useRef(0);
  const request = useRef(0);
  const action = useRef(0);
  const authRequest = useRef(0);
  const authActive = useRef(false);
  const pending = useRef<"sync" | "stop" | null>(null);
  const pendingClient = useRef<Promise<void> | null>(null);
  const clientSnapshot = useRef<CaptureAppList | null>(null);
  const refreshCapture = useRef(false);

  const invalidateAuthorization = useCallback(() => {
    authActive.current = false;
    authRequest.current++;
    setAuthorization(null);
  }, []);

  const pollAuthorization = useCallback(async () => {
    if (!authActive.current) return;
    const currentEpoch = epoch.current;
    const sequence = ++authRequest.current;
    try {
      const prompt = await getPacketCaptureAuthorization();
      if (
        alive.current &&
        authActive.current &&
        currentEpoch === epoch.current &&
        sequence === authRequest.current
      ) {
        setAuthorization(isAuthorizationPrompt(prompt) ? prompt : null);
      }
    } catch {
      // Sync workspace polling remains authoritative if prompt query is unavailable.
    }
  }, []);

  const refresh = useCallback(async () => {
    const currentEpoch = epoch.current;
    const sequence = ++request.current;
    try {
      const value = await invoke<ChaldeaWorkspace>("get_chaldea_workspace");
      if (alive.current && currentEpoch === epoch.current && sequence === request.current) {
        setWorkspace(value);
        setReadError("");
      }
    } catch (reason) {
      if (alive.current && currentEpoch === epoch.current && sequence === request.current) setReadError(String(reason));
    }
  }, []);

  useEffect(() => {
    const lifecycleEpoch = epoch;
    const lifecycleAuthRequest = authRequest;
    alive.current = true;
    void refresh();
    const changes = listen("chaldea-sync-progress", () => {
      void refresh();
      void pollAuthorization();
    });
    const context = listen("packet-capture-context-changed", () => {
      lifecycleEpoch.current++;
      request.current++;
      action.current++;
      pending.current = null;
      clientSnapshot.current = null;
      invalidateAuthorization();
      setWorkspace(null); setClients(null); setOperation(null); setClientOperation(null);
      setError(""); setReadError(""); setClientError(null);
      void refresh();
    });
    const profiles = listen("profile-changed", () => {
      epoch.current++;
      request.current++;
      action.current++;
      pending.current = null;
      clientSnapshot.current = null;
      invalidateAuthorization();
      setWorkspace(null); setClients(null); setOperation(null); setClientOperation(null);
      setError(""); setReadError(""); setClientError(null);
      void refresh();
    });
    return () => {
      alive.current = false;
      lifecycleEpoch.current++;
      authActive.current = false;
      lifecycleAuthRequest.current++;
      for (const subscription of [changes, context, profiles]) void subscription.then(unlisten => unlisten()).catch(() => {});
    };
  }, [refresh, pollAuthorization, invalidateAuthorization]);

  const active = workspace?.active === true;
  useEffect(() => {
    if (!active && !operation && workspace && !readError) return;
    const timer = window.setInterval(() => { void refresh(); }, 1000);
    return () => window.clearInterval(timer);
  }, [active, operation, workspace, readError, refresh]);

  const allowAuthPoll = (active || operation === "sync") && operation !== "stop" && workspace?.phase !== "stopping";
  useEffect(() => {
    if (!allowAuthPoll) {
      invalidateAuthorization();
      return;
    }
    authActive.current = true;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    const tick = async () => {
      await pollAuthorization();
      if (!cancelled && authActive.current) timer = setTimeout(() => void tick(), 500);
    };
    timer = setTimeout(() => void tick(), 250);
    return () => {
      cancelled = true;
      clearTimeout(timer);
      invalidateAuthorization();
    };
  }, [allowAuthPoll, pollAuthorization, invalidateAuthorization]);

  const sync = async (forceCapture = false, allowSetup = false) => {
    if (pending.current || active) return;
    refreshCapture.current = forceCapture;
    const sequence = ++action.current;
    const currentEpoch = epoch.current;
    pending.current = "sync";
    authActive.current = true;
    setOperation("sync"); setError("");
    const isCurrent = () => alive.current && currentEpoch === epoch.current && sequence === action.current;
    try {
      if (pendingClient.current) await pendingClient.current;
      if (!isCurrent()) return;
      const list = clientSnapshot.current;
      const clientContext: CaptureClientContext | null = list ? {
        serial: list.serial, server: list.server, selectedPackage: list.selectedPackage,
      } : null;
      const value = await invoke<ChaldeaWorkspace>("sync_chaldea", { clientContext, refresh: forceCapture, allowSetup });
      if (isCurrent()) {
        request.current++;
        setWorkspace(value);
        if (!value.active) invalidateAuthorization();
      }
    } catch (reason) {
      if (isCurrent()) {
        invalidateAuthorization();
        setError(String(reason));
      }
    } finally {
      if (isCurrent()) { pending.current = null; setOperation(null); }
    }
  };

  const stop = async () => {
    if (pending.current === "stop") return;
    const sequence = ++action.current;
    const currentEpoch = epoch.current;
    pending.current = "stop";
    invalidateAuthorization();
    setOperation("stop"); setError("");
    try {
      const value = await invoke<ChaldeaWorkspace>("cancel_chaldea_sync");
      if (alive.current && currentEpoch === epoch.current && sequence === action.current) {
        request.current++; setWorkspace(value);
      }
    } catch (reason) {
      if (alive.current && currentEpoch === epoch.current && sequence === action.current) setError(String(reason));
    } finally {
      if (alive.current && currentEpoch === epoch.current && sequence === action.current) {
        pending.current = null; setOperation(null);
      }
    }
  };

  const clientRequest = async (kind: "load" | "select", packageName?: string) => {
    if (pending.current || pendingClient.current || active) return false;
    const currentEpoch = epoch.current;
    let finish!: () => void;
    const completion = new Promise<void>(resolve => { finish = resolve; });
    pendingClient.current = completion;
    setClientOperation(kind); setClientError(null);
    try {
      const value = kind === "load" ? await getPacketCaptureApps()
        : clientSnapshot.current && packageName ? await selectPacketCaptureApp(clientSnapshot.current, packageName) : null;
      if (!value || !alive.current || currentEpoch !== epoch.current) return false;
      clientSnapshot.current = value;
      setClients(value);
      return true;
    } catch (reason) {
      if (alive.current && currentEpoch === epoch.current) setClientError(String(reason));
      return false;
    } finally {
      if (alive.current && currentEpoch === epoch.current) setClientOperation(null);
      if (pendingClient.current === completion) pendingClient.current = null;
      finish();
    }
  };

  const canStop = active || operation !== null;
  return {
    workspace, error: error || readError, operation, active, canStop, initialLoading: workspace === null && !readError,
    navigationLocked: canStop, busy: operation !== null,
    authorization, submitApiKey: (requestId: string, key: string) => submitPacketCaptureApiKey(requestId, key),
    clients, clientOperation, clientError, clientBusy: clientOperation !== null,
    loadClients: () => clientRequest("load"), chooseClient: (packageName: string) => clientRequest("select", packageName),
    acceptImport: (result: ManualImportOutcome) => {
      setError("");
      setReadError("");
      request.current++;
      setWorkspace(value => value && { ...value, snapshot: result.snapshot, message: result.message, warnings: result.warnings });
      void refresh();
    },
    sync, confirmSetup: () => sync(refreshCapture.current, true), stop, refresh,
  };
}
