import { useEffect, useMemo, useState } from "react";
import type {
  OperationLogEntry
} from "../../operationLog";
import { convertFileSrc, invoke } from "../../tauri";
import type { Servant } from "../../types/servant";

export function useOperationLogFaces(
  operationLogs: OperationLogEntry[],
  servantById: Map<number, Servant>
): Record<number, string | null> {
  const [faces, setFaces] = useState<Record<number, string | null>>({});
  const requests = useMemo(() => {
    const ids = new Set<number>();
    for (const entry of operationLogs) {
      const attack = entry.attack;
      if (attack) {
        attack.frontServantIds.forEach((id) => {
          if (id != null) ids.add(id);
        });
        attack.candidateServantIds?.forEach((id) => ids.add(id));
        attack.commandCards?.forEach((card) => {
          if (card.servantId != null) ids.add(card.servantId);
        });
        if (attack.selectedPick?.servantId != null) ids.add(attack.selectedPick.servantId);
      }
      const action = entry.action;
      if (!action) continue;
      if (action.kind === "servantSkill" && action.servantId != null) {
        ids.add(action.servantId);
      }
      if (
        (action.kind === "servantSkill"
          || action.kind === "equipmentSkill"
          || action.kind === "commandSpell")
        && action.targetServantId != null
      ) {
        ids.add(action.targetServantId);
      }
      if (action.kind === "orderChange") {
        if (action.frontServantId != null) ids.add(action.frontServantId);
        if (action.backServantId != null) ids.add(action.backServantId);
      }
      if (action.kind === "skippedAction" && action.servantId != null) {
        ids.add(action.servantId);
      }
    }
    return Array.from(ids)
      .map((servantId) => {
        const servant = servantById.get(servantId);
        return {
          servantId,
          faceId: servant?.faceId ?? null,
        };
      })
      .sort((a, b) => a.servantId - b.servantId);
  }, [operationLogs, servantById]);
  const key = JSON.stringify(requests);

  useEffect(() => {
    const parsed = JSON.parse(key) as typeof requests;
    const missing = parsed.filter(({ servantId }) => !(servantId in faces));
    if (missing.length === 0) return;
    let cancelled = false;
    Promise.all(
      missing.map((request) =>
        invoke<string | null>("get_servant_face_path", {
          servantId: request.servantId,
          faceId: request.faceId,
        })
          .then((path) => [request.servantId, path ? convertFileSrc(path) : null] as const)
          .catch(() => [request.servantId, null] as const)
      )
    ).then((results) => {
      if (cancelled) return;
      setFaces((prev) => {
        const next = { ...prev };
        for (const [servantId, src] of results) next[servantId] = src;
        return next;
      });
    });
    return () => {
      cancelled = true;
    };
    // Keep this effect keyed by the request set; including `faces`
    // would refetch after every cache fill.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  return faces;
}
