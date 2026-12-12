import { useEffect } from "react";
import { invoke, listen } from "../../tauri";
import type { AssetBundleStatus } from "../../types/assets";
import type { CraftEssence } from "../../types/craftEssence";
import type { MysticCode } from "../../types/mysticCode";
import type { RuntimeStatus } from "../../types/runtime";
import type { Servant } from "../../types/servant";
import type { Server } from "../../types/server";

export function useAppCatalogs({
  assetsRefreshKey,
  server,
  setAssetsRefreshKey,
  setCraftEssences,
  setError,
  setHomeMasterFigureId,
  setLoading,
  setMysticCodes,
  setServants,
  setSetupChecking,
  setSetupReady,
  setupReady,
  startupReady
}: {
  assetsRefreshKey: number;
  server: Server | null;
  setAssetsRefreshKey: React.Dispatch<React.SetStateAction<number>>;
  setCraftEssences: React.Dispatch<React.SetStateAction<CraftEssence[]>>;
  setError: React.Dispatch<React.SetStateAction<string | null>>;
  setHomeMasterFigureId: React.Dispatch<React.SetStateAction<number>>;
  setLoading: React.Dispatch<React.SetStateAction<boolean>>;
  setMysticCodes: React.Dispatch<React.SetStateAction<MysticCode[]>>;
  setServants: React.Dispatch<React.SetStateAction<Servant[]>>;
  setSetupChecking: React.Dispatch<React.SetStateAction<boolean>>;
  setSetupReady: React.Dispatch<React.SetStateAction<boolean>>;
  setupReady: boolean;
  startupReady: boolean;
}) {
  useEffect(() => {
    let cancelled = false;
    let request = 0;
    let refreshCatalogs = false;
    const refreshResources = (assetsChanged = false) => {
      refreshCatalogs ||= assetsChanged;
      const currentRequest = ++request;
      void Promise.all([
        invoke<RuntimeStatus>("get_runtime_status"),
        invoke<AssetBundleStatus>("get_asset_bundle_status"),
      ])
        .then(([runtime, assets]) => {
          if (cancelled || currentRequest !== request) return;
          setSetupReady(runtime.installed && assets.installed);
          if (refreshCatalogs) {
            refreshCatalogs = false;
            setAssetsRefreshKey((key) => key + 1);
          }
        })
        .catch((err) => {
          if (cancelled || currentRequest !== request) return;
          setError(String(err));
          setSetupReady(false);
        })
        .finally(() => {
          if (!cancelled && currentRequest === request) setSetupChecking(false);
        });
    };
    const unlisten = listen("catalogs-updated", () => refreshResources(true));
    const unlistenRuntime = listen("runtime-updated", () => refreshResources());
    refreshResources();
    return () => {
      cancelled = true;
      void unlisten.then((stop) => stop());
      void unlistenRuntime.then((stop) => stop());
    };
  }, [setAssetsRefreshKey, setError, setSetupChecking, setSetupReady]);

  useEffect(() => {
    if (!setupReady || !server) return;
    let active = true;
    void invoke<MysticCode[]>("get_mystic_codes")
      .then((value) => {
        if (active) setMysticCodes(value ?? []);
      })
      .catch((err) => {
        if (!active) return;
        console.warn("御主礼装资源不可用", err);
        setMysticCodes([]);
      });
    return () => {
      active = false;
    };
  }, [setupReady, assetsRefreshKey, server, setMysticCodes]);

  useEffect(() => {
    if (!startupReady) return;
    void invoke<number>("get_home_master_figure_id")
      .then((id) => setHomeMasterFigureId(id))
      .catch((error) => console.warn("无法读取主页立绘设置", error));
  }, [setHomeMasterFigureId, startupReady]);

  // Catalogs are supplied by the installed resource pack.
  useEffect(() => {
    if (!startupReady || !setupReady || !server) return;
    let active = true;
    void Promise.all([
      invoke<Servant[]>("get_servants"),
      invoke<CraftEssence[]>("get_craft_essences"),
    ])
      .then(([s, ce]) => {
        if (!active) return;
        setServants(s);
        setCraftEssences(ce);
        setError(null);
      })
      .catch((err) => {
        if (active) setError(String(err));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [startupReady, setupReady, assetsRefreshKey, server, setServants, setCraftEssences, setError, setLoading]);
  return {};
}
