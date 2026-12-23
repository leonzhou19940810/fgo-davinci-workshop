import { describe, expect, it } from "vitest";
import { ProjectSaveQueue } from "../projectSaveQueue";
import type { Project } from "../../../types/project";

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => { resolve = done; });
  return { promise, resolve };
}

const first: Project = { id: "p1", name: "甲", slots: [], useTeapot: false };
const second: Project = { id: "p2", name: "乙", slots: [] };
function create(persist: (p: Project) => Promise<Project> = async p => p) {
  const queue = new ProjectSaveQueue(persist);
  queue.refresh([first, second]);
  return queue;
}

describe("project save queue", () => {
  it("renders A→B→A without a stale intermediate flash and replays against server-normalized values", async () => {
    const gate = deferred();
    const sent: Project[] = [];
    const queue = create(async p => { sent.push(p); await gate.promise; return { ...p, name: "规范化" }; });
    const toggle = () => queue.patch("p1", "useTeapot", p => ({ useTeapot: !p.useTeapot }));
    const one = toggle();
    expect(queue.snapshot()[0].useTeapot).toBe(true);
    const two = toggle();
    expect(queue.snapshot()[0].useTeapot).toBe(false);
    const states: boolean[] = [];
    const unsubscribe = queue.subscribe(() => states.push(Boolean(queue.snapshot()[0].useTeapot)));
    await Promise.resolve();
    expect(sent).toHaveLength(1);
    gate.resolve();
    await Promise.all([one, two]);
    unsubscribe();
    expect(sent[1]).toMatchObject({ name: "规范化", useTeapot: false });
    expect(states).toEqual([false, false]);
  });

  it("merges nested recognition changes and serializes candidate commands with maintenance edits", async () => {
    const gate = deferred();
    const queue = create();
    const threshold = queue.command("p1", "threshold", async latest => {
      await gate.promise;
      return { ...latest, recognitionSettings: { verifySkillActivation: false } };
    });
    const change = queue.patch("p1", "recognition:skip", p => ({
      recognitionSettings: { ...p.recognitionSettings, skipTeamVerification: true },
    }));
    const candidates = queue.command("p1", "bondRotation:s1", async p => ({
      ...p, bondRotation: { enabled: false, slots: [{ slotId: "s1", candidates: [3, 2] }] },
    }));
    const enable = queue.patch("p1", "bondRotation:enabled", p => ({
      bondRotation: { slots: [], ...p.bondRotation, enabled: true },
    }));
    await queue.patch("p2", "name", () => ({ name: "已保存" }));
    expect((await queue.wait("p2")).name).toBe("已保存");
    gate.resolve();
    await Promise.all([threshold, change, candidates, enable]);
    expect(await queue.wait("p1")).toMatchObject({
      recognitionSettings: { verifySkillActivation: false, skipTeamVerification: true },
      bondRotation: { enabled: true, slots: [{ slotId: "s1", candidates: [3, 2] }] },
    });
  });

  it("drains every scene relocation and edits enqueued while sharing is waiting", async () => {
    const gate = deferred(), later = deferred();
    const queue = create();
    const one = queue.formation("p1", "formation", () => ({
      fields: { slots: [{ id: "s1", type: "servant", servantId: 4 }] },
      relocate: () => gate.promise,
    }));
    let finished = false;
    const shared = queue.wait("p1").then(p => { finished = true; return p; });
    const two = queue.command("p1", "name", async latest => { await later.promise; return { ...latest, name: "更新" }; });
    gate.resolve();
    await one;
    expect(finished).toBe(false);
    later.resolve();
    await two;
    expect(await shared).toMatchObject({ name: "更新", slots: [{ servantId: 4 }] });
  });

  it("rolls back only failed optimistic fields and blocks stale start until each failed key is retried", async () => {
    const gate = deferred();
    let fail = true;
    const queue = create(async p => {
      if (fail) { fail = false; await gate.promise; throw new Error("磁盘错误"); }
      return p;
    });
    const edit = queue.patch("p1", ["tea", "limit"], () => ({ useTeapot: true }));
    const rename = queue.patch("p1", "name", () => ({ name: "乙" }));
    const wait = queue.wait("p1");
    gate.resolve();
    await expect(edit).rejects.toThrow("磁盘错误");
    await rename;
    await expect(wait).rejects.toThrow("保存失败");
    expect(queue.snapshot()[0]).toMatchObject({ useTeapot: false, name: "乙" });
    await queue.patch("p1", "tea", () => ({ useTeapot: true }));
    await expect(queue.wait("p1")).rejects.toThrow("磁盘错误");
    await queue.patch("p1", "limit", () => ({ repeatCount: 1 }));
    await expect(queue.wait("p1")).resolves.toMatchObject({ useTeapot: true, repeatCount: 1 });
  });

  it("does not replay a pending toggle or regress a save, creation or deletion on slow refresh", async () => {
    const gate = deferred();
    const queue = create(async p => { await gate.promise; return p; });
    const since = queue.checkpoint();
    const change = queue.patch("p1", "tea", p => ({ useTeapot: !p.useTeapot }));
    queue.refresh([{ ...first, useTeapot: true }, second], since);
    expect(queue.snapshot()[0].useTeapot).toBe(true);
    gate.resolve();
    await change;
    queue.remove("p2");
    queue.add({ ...second, id: "p3" });
    queue.refresh([first, second], since);
    expect(queue.snapshot().map(p => p.id)).toEqual(["p1", "p3"]);
    expect(queue.snapshot()[0].useTeapot).toBe(true);
  });

  it("rejects a reply for a different team and keeps a successful lineup if its scene relocation fails", async () => {
    const queue = create();
    await expect(queue.command("p1", "other", async () => second)).rejects.toThrow("其他队伍");
    await expect(queue.formation("p1", "formation", () => ({
      fields: { slots: [{ id: "s1", type: "servant", servantId: 4 }] },
      relocate: async () => { throw new Error("场景未写入"); },
    }))).rejects.toThrow("场景未写入");
    await queue.patch("p1", "other", () => ({ name: "保留编队" }));
    await expect(queue.wait("p1")).rejects.toThrow("场景未写入");
    expect(queue.snapshot()[0]).toMatchObject({ name: "保留编队", slots: [{ servantId: 4 }] });
  });
});
