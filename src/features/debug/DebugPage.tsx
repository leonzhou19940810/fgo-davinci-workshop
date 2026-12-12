import { useEffect, useState } from "react";
import { invoke } from "../../tauri";
import { DebugPageView } from "./DebugPageView";
import {
  readLegacyDebugPrefs,
  type DebugPagePrefs
} from "./debugPageHelpers";
import type { DebugPageProps } from "./debugPageModel";
import { useDebugPage } from "./useDebugPage";

export function DebugPage(props: DebugPageProps) {
  const [settings, setSettings] = useState<{ preferences: DebugPagePrefs; writable: boolean } | null>(null);
  useEffect(() => {
    let mounted = true;
    void invoke<{ saved: DebugPagePrefs | null; useLegacyPreferences: boolean }>("load_debug_page_preferences")
      .then((data) => {
        if (mounted) setSettings({
          preferences: data?.saved ?? (data?.useLegacyPreferences ? readLegacyDebugPrefs() : {}),
          writable: true,
        });
      }).catch((error: unknown) => {
        console.error("Failed to load debug preferences", error);
        if (mounted) setSettings({ preferences: {}, writable: false });
      });
    return () => { mounted = false; };
  }, []);

  if (settings === null) return null;
  return <DebugPageContent {...props} initialPrefs={settings.preferences} savePrefs={settings.writable} />;
}

function DebugPageContent(props: DebugPageProps & { initialPrefs: DebugPagePrefs; savePrefs: boolean }) {
  const model = useDebugPage(props);
  return <DebugPageView {...model} />;
}
