import { useCallback, useEffect, useState } from "react";
import { invoke, listen } from "../../tauri";
import type { ChaldeaAccountSnapshot, ChaldeaWorkspace } from "../../types/chaldeaAccount";

export const DREAMFIRE_ITEM_ID = 1000;

export interface SnapshotEmberStock {
  /** 8x5 matrix in FGO order: [剑, 弓, 枪, 骑, 术, 暗, 狂, ALL] × [5★..1★], holding only. */
  rows: number[][];
  heldTotal: number;
  storageTotal: number;
}

export interface OwnedCatalogSummary {
  ownedServantIds: Set<number>;
  bondByServantId: Map<number, { level: number; cap: number | null; canUseDreamfire: boolean }>;
  ownedCeIds: Set<number>;
  itemQuantities: Map<number, number | null>;
  dreamfireCount: number | null;
  capturedAt: number;
}

/**
 * Decode standard Atlas Academy ember card svtId (970[1-7][1-5]00 or 9770[1-5]00)
 * into its [rowIndex (0..7), colIndex (0..4 for 5★..1★)] position.
 */
export function decodeEmberSvtId(svtId: number): { classIndex: number; rarityIndex: number; classLabel: string; stars: number } | null {
  const classLabels = ["剑", "弓", "枪", "骑", "术", "杀", "狂", "ALL"];
  if (svtId % 100 !== 0) return null;
  const body = Math.floor(svtId / 100);
  const stars = body % 10;
  if (stars < 1 || stars > 5) return null;
  const prefix = Math.floor(body / 10);
  let classIndex: number;
  if (prefix >= 9701 && prefix <= 9707) {
    classIndex = prefix - 9701;
  } else if (prefix === 9770) {
    classIndex = 7;
  } else {
    return null;
  }
  return {
    classIndex,
    rarityIndex: 5 - stars,
    classLabel: classLabels[classIndex],
    stars,
  };
}

export function emberStockFromSnapshot(snapshot: ChaldeaAccountSnapshot | null): SnapshotEmberStock | null {
  if (!snapshot) return null;
  const rows = Array.from({ length: 8 }, () => Array<number>(5).fill(0));
  let heldTotal = 0;
  let storageTotal = 0;
  for (const card of snapshot.cards) {
    if (card.kind !== "ember") continue;
    const decoded = decodeEmberSvtId(card.svtId);
    if (!decoded) continue;
    if (card.inStorage) {
      storageTotal += 1;
    } else {
      rows[decoded.classIndex][decoded.rarityIndex] += 1;
      heldTotal += 1;
    }
  }
  if (heldTotal === 0 && storageTotal === 0) return null;
  return { rows, heldTotal, storageTotal };
}

export function isDreamfireCandidate(bondLevel: number | null, bondLimitExtensions: number | null): boolean {
  if (bondLevel == null || bondLevel < 10 || bondLevel >= 15) return false;
  const cap = 10 + (bondLimitExtensions ?? 0);
  return bondLevel === cap;
}

export function ownedCatalogSummary(snapshot: ChaldeaAccountSnapshot | null): OwnedCatalogSummary | null {
  if (!snapshot) return null;
  const ownedServantIds = new Set<number>();
  const ownedCeIds = new Set<number>();
  const svtIdToCollectionNo = new Map<number, number>();
  for (const card of snapshot.cards) {
    if (card.kind === "servant" && card.collectionNo != null) {
      ownedServantIds.add(card.collectionNo);
      svtIdToCollectionNo.set(card.svtId, card.collectionNo);
    } else if (card.kind === "craftEssence" && card.collectionNo != null) {
      ownedCeIds.add(card.collectionNo);
    }
  }
  const bondByServantId = new Map<number, { level: number; cap: number | null; canUseDreamfire: boolean }>();
  for (const col of snapshot.collections) {
    const collectionNo = svtIdToCollectionNo.get(col.svtId);
    if (collectionNo == null || col.bondLevel == null) continue;
    const cap = col.bondLevel >= 10 ? 10 + (col.bondLimitExtensions ?? 0) : null;
    bondByServantId.set(collectionNo, {
      level: col.bondLevel,
      cap,
      canUseDreamfire: isDreamfireCandidate(col.bondLevel, col.bondLimitExtensions),
    });
  }
  const itemQuantities = new Map<number, number | null>();
  for (const item of snapshot.items) {
    itemQuantities.set(item.itemId, item.quantity);
  }
  const dreamfireCount = itemQuantities.get(DREAMFIRE_ITEM_ID) ?? null;
  return {
    ownedServantIds,
    bondByServantId,
    ownedCeIds,
    itemQuantities,
    dreamfireCount,
    capturedAt: snapshot.source.capturedAt,
  };
}

export function useChaldeaAccountSnapshot(enabled = true) {
  const [snapshot, setSnapshot] = useState<ChaldeaAccountSnapshot | null>(null);
  const [loading, setLoading] = useState(enabled);

  const refresh = useCallback(async () => {
    if (!enabled) {
      setSnapshot(null);
      setLoading(false);
      return;
    }
    try {
      const workspace = await invoke<ChaldeaWorkspace | null>("get_chaldea_workspace");
      setSnapshot(workspace?.snapshot ?? null);
    } catch {
      setSnapshot(null);
    } finally {
      setLoading(false);
    }
  }, [enabled]);

  useEffect(() => {
    if (!enabled) {
      setSnapshot(null);
      setLoading(false);
      return;
    }
    let alive = true;
    async function load() {
      try {
        const workspace = await invoke<ChaldeaWorkspace | null>("get_chaldea_workspace");
        if (alive) setSnapshot(workspace?.snapshot ?? null);
      } catch {
        if (alive) setSnapshot(null);
      } finally {
        if (alive) setLoading(false);
      }
    }
    void load();
    const unlistenProfile = listen("profile-changed", () => { void load(); });
    const unlistenCapture = listen("packet-capture-context-changed", () => { void load(); });
    return () => {
      alive = false;
      void unlistenProfile.then((stop) => stop()).catch(() => {});
      void unlistenCapture.then((stop) => stop()).catch(() => {});
    };
  }, [enabled]);

  return { snapshot, loading, refresh };
}
