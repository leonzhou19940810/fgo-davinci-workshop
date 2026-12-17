import { useEffect, useState } from "react";
import { invoke } from "../../tauri";
import type { MainStoryCatalog, MainStoryPlan } from "../../types/chapterClear";
import { formatInvokeError } from "../../utils/formatInvokeError";

export function useMainStory(enabled: boolean, chapterId?: number | null, reload = 0) {
  const [catalog, setCatalog] = useState<MainStoryCatalog | null>(null);
  const [catalogError, setCatalogError] = useState("");
  const [result, setResult] = useState<{ id: number; plan?: MainStoryPlan; error?: string }>();

  useEffect(() => {
    if (!enabled) return;
    let live = true;
    void invoke<MainStoryCatalog>("list_cn_main_story_chapters")
      .then(value => {
        if (!live) return;
        setCatalog(value);
        setCatalogError("");
      })
      .catch(error => { if (live) setCatalogError(formatInvokeError(error)); });
    return () => { live = false; };
  }, [enabled, reload]);

  const chapter = catalog?.chapters.find(item => item.id === chapterId);
  const planId = chapter?.routeMode === "manualOnly" ? undefined : chapter?.id;
  useEffect(() => {
    if (!enabled || !planId) return;
    let live = true;
    void invoke<MainStoryPlan>("get_cn_main_story_plan", { chapterId: planId })
      .then(plan => { if (live) setResult({ id: planId, plan }); })
      .catch(error => { if (live) setResult({ id: planId, error: formatInvokeError(error) }); });
    return () => { live = false; };
  }, [enabled, planId, reload]);

  const current = result?.id === planId ? result : undefined;
  return { catalog, catalogError, chapter, plan: current?.plan, planError: current?.error };
}
