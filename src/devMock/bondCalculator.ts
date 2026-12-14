// Browser-only UI fixtures. Never retain the supplied text or a real account.
import type { BondOptions, BondRequest, BondRow } from "../types/bondCalculator";
import type { ChaldeaAccountSnapshot } from "../types/chaldeaAccount";
import type { CaptureHistoryState } from "../types/packetCapture";
import { clone, type InvokeArgs } from "./shared";
import { devState } from "./state";

export const preview: { snapshot: ChaldeaAccountSnapshot | null; history: CaptureHistoryState } = {
  snapshot: null, history: { records: [], defaultRecordId: null },
};

const options: BondOptions = {
  presets: [
    ["grand-7", "冠位钻研战 Ⅶ", 4748], ["grand-6", "冠位钻研战 Ⅵ", 4438],
    ["oc-90ss", "白纸化地球 90★★", 3797], ["oc-90s", "白纸化地球 90★", 3164],
    ["oc-90", "白纸化地球常规本", 2636], ["event-90pp", "活动 90++", 1318],
    ["event-90p", "活动 90+", 1098], ["free-part2", "第二部/奏章常规自由本", 855],
  ].map(([id, label, baseBond]) => ({ id: String(id), label: String(label), baseBond: Number(baseBond), ap: id === "free-part2" ? 21 : 40 })),
  servants: devState.servants.map((s, i) => ({ atlasId: [800100, 100100, 500100, 503900, 201300, 504400][i], name: s.name_cn, collectionNo: s.id, rarity: s.rarity })),
  quests: [{ questId: 93000001, label: "特异点F · 冬木", baseBond: 25 }],
};

function sampleRow(id: number, slot: number | null): BondRow {
  const s = options.servants.find(s => s.collectionNo === id) ?? options.servants[1];
  const target = { level: 9, remaining: 30000, runs: 5, sq: 3 };
  return { ...s, slot, level: 8, points: 1240000, cap: 10, capped: false, estimated: true, ceBonusBps: 1000, guidanceBps: 0,
    positionPct: 124, perRunBond: 6476, next: target, nine: target, ten: { level: 10, remaining: 400000, runs: 62, sq: 0 },
    currentCap: { level: 10, remaining: 400000, runs: 62, sq: 0 }, fifteen: { level: 15, remaining: 7220000, runs: 1115, sq: 30 },
    nextSq: target, sqToCap: 3, sqToFifteen: 153, nearDreamfire: false, target };
}

export function mockBondCommand(cmd: string, args: InvokeArgs) {
  switch (cmd) {
    case "pick_manual_capture_file": return "模拟登录响应.har";
    case "import_manual_capture_file":
    case "import_manual_capture_text": {
      const recordId = "00000000-0000-5000-8000-000000000001";
      const confirmationToken = [recordId, preview.snapshot?.revision, devState.server].join(":");
      if (preview.snapshot && args.expectedConfirmationToken !== confirmationToken) return {
        confirmationToken,
        status: "needsConfirmation", needsConfirmation: true, message: "导入数据缺少采集时间，请确认覆盖导入", recordId, warnings: [], snapshot: null, capturedAt: null,
      };
      const capturedAt = Date.now();
      preview.snapshot = {
        schemaVersion: 1, revision: (preview.snapshot?.revision ?? 0) + 1, server: devState.server, accountId: "10001",
        master: { name: "模拟御主", level: 150, exp: null, qp: 123456, freeStone: null, paidStone: null, stone: 90, mana: 30, rarePrism: 0, friendCode: null },
        source: { captureId: recordId, capturedAt, capturedAtTrusted: false, syncedAt: capturedAt },
        sections: [], cards: [], collections: [], appendUnlocks: [], appendLevels: [], coins: [], grandServants: [], items: [], mysticCodes: [], quests: [], warnings: [],
      };
      preview.history = { records: [{ id: recordId, capturedAt, serial: null }], defaultRecordId: recordId };
      return { status: "imported", needsConfirmation: false, confirmationToken: null, recordId, capturedAt, message: "已加载模拟账号，未读取实际抓包", warnings: [], snapshot: preview.snapshot };
    }
    case "get_bond_calculator_presets": return options;
    case "calculate_bond_plan": {
      const req = args.request as BondRequest;
      const project = devState.projects.find(p => p.id === req.projectId);
      const rows = project ? project.slots.flatMap((s, i) => s.type === "servant" && s.servantId ? [sampleRow(s.servantId, i)] : [])
        : [sampleRow(options.servants.find(s => s.atlasId === req.manual?.atlasId)?.collectionNo ?? 2, null)];
      return { rows, hasSnapshot: !!preview.snapshot, startingSupport: req.bonuses.startingSupport ?? !!project, warnings: ["预览模式展示模拟结果，实际数值由桌面端计算。"] };
    }
    case "suggest_bond_rotation_candidates":
    case "apply_suggested_bond_rotation_candidates": {
      const project = devState.projects.find(p => p.id === args.projectId);
      const rotation = project?.bondRotation ?? { enabled: false, slots: [] };
      const target = Number(args.targetBondLevel ?? rotation.targetBondLevel ?? 15);
      const rows = preview.snapshot ? [sampleRow(4, null)].filter(r => !r.capped && r.level < target
        && !project?.slots.some(s => s.type === "servant" && s.servantId === r.collectionNo)) : [];
      if (cmd === "suggest_bond_rotation_candidates") return rows;
      if (!project) throw new Error("队伍不存在");
      const slot = project.slots.find(s => s.id === args.slotId);
      if (!slot?.servantId || slot.type !== "servant" || slot.ownedGrandMode) throw new Error("轮换槽位已锁定");
      const existing = rotation.slots.find(s => s.slotId === slot.id);
      const edit = args.edit as { moveUp?: number; moveDown?: number; remove?: number } | undefined;
      if (edit) {
        const id = edit.moveUp ?? edit.moveDown ?? edit.remove;
        const index = existing?.candidates.findIndex(n => n === id) ?? -1;
        if (!existing || index < 0) throw new Error("候补名单已变化");
        if (edit.remove != null) {
          existing.candidates.splice(index, 1);
          if (!existing.candidates.length) rotation.slots = rotation.slots.filter(s => s !== existing);
        } else {
          const next = index + (edit.moveUp != null ? -1 : 1);
          if (next < 0 || next >= existing.candidates.length) throw new Error("候补顺序已变化");
          [existing.candidates[next], existing.candidates[index]] = [existing.candidates[index], existing.candidates[next]];
        }
        return clone(project);
      }
      const eligible = rows.filter(r => r.level < (rotation.targetBondLevel ?? 15)).map(r => r.collectionNo);
      const requested = (args.candidateIds as number[] | undefined) ?? eligible;
      if (!requested.length || requested.some(id => !eligible.includes(id))) throw new Error("没有符合条件的候补，请先同步迦勒底或手动导入抓包");
      const merged = new Set([...(existing?.candidates ?? []), ...requested].filter(id => eligible.includes(id)));
      const candidates = [...merged].slice(0, Number(args.limit ?? merged.size));
      if (!candidates.length) throw new Error("未选择要加入的候补");
      if (existing) existing.candidates = candidates;
      else rotation.slots.push({ slotId: slot.id, candidates });
      project.bondRotation = rotation;
      return clone(project);
    }
  }
}
