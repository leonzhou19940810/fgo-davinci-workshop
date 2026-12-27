import { useEffect, useState } from "react";
import { invoke, listen } from "../../tauri";
import type { ServantFeed } from "../../types/servantFeed";
import { formatInvokeError } from "../../utils/formatInvokeError";

/** Backend-owned queue and progress of the home page's servant enhancement. */
export function useServantFeed(enabled: boolean) {
  const [feed, setFeed] = useState<ServantFeed | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    let events = 0;
    const unlisten = listen<ServantFeed>("cn-servant-feed", event => {
      events += 1;
      if (live) setFeed(event.payload);
    });
    // An event that arrives first is newer than this reading.
    void unlisten
      .then(() => invoke<ServantFeed | null>("get_cn_servant_feed"))
      .then(value => { if (live && events === 0) setFeed(value); })
      .catch(e => { if (live) setError(formatInvokeError(e)); });
    return () => {
      live = false;
      void unlisten.then(stop => stop()).catch(() => {});
    };
  }, [enabled]);
  return { feed, setFeed, error };
}
