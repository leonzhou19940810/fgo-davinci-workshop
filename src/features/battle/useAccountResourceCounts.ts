import { useCallback, useEffect, useRef, useState } from "react";
import { invoke, listen } from "../../tauri";
import type { AccountResourceCounts } from "../../types/accountResources";

export function resourceQuantity(value: number | null | undefined) {
  return value == null ? "未知" : value.toLocaleString("zh-CN");
}

export function useAccountResourceCounts(scope: string, enabled = true) {
  const [result, setResult] = useState<{ scope: string; version: number; snapshot: AccountResourceCounts | null; error: string } | null>(null);
  const [reload, setReload] = useState(0);
  const request = useRef(0);
  const refresh = useCallback(() => { request.current += 1; setResult(null); setReload(value => value + 1); }, []);
  useEffect(() => {
    const subscription = listen("profile-changed", refresh);
    return () => { void subscription.then(unlisten => unlisten()); };
  }, [refresh]);
  useEffect(() => {
    let live = true;
    if (!enabled) return;
    const generation = ++request.current;
    void invoke<AccountResourceCounts>("get_account_resource_counts")
      .then(value => { if (live && generation === request.current) setResult({ scope, version: reload, snapshot: value ?? null, error: "" }); })
      .catch(reason => { if (live && generation === request.current) setResult({ scope, version: reload, snapshot: null, error: String(reason) }); });
    return () => { live = false; };
  }, [scope, enabled, reload]);
  const current = enabled && result?.scope === scope && result.version === reload ? result : null;
  return { snapshot: current?.snapshot ?? null, error: current?.error ?? "", loading: enabled && current == null, refresh };
}
