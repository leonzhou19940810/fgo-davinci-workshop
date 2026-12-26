import type { Project } from "../../types/project";

export type OperationKeys = string | readonly string[];
export type ProjectChange = (latest: Project) => Partial<Project> & { id?: never };
export type ProjectPatch = (id: string, keys: OperationKeys, edit: ProjectChange) => Promise<void>;
export type ProjectCommand = (
  id: string, keys: OperationKeys, run: (latest: Project) => Promise<Project>,
) => Promise<Project>;

interface PendingEdit {
  edit?: ProjectChange;
}

/** One ordered IPC stream per team. Only server replies become a write baseline. */
export class ProjectSaveQueue {
  private acknowledged: Project[] = [];
  private view: Project[] = [];
  private listeners = new Set<() => void>();
  private pending = new Map<string, Set<PendingEdit>>();
  private tails = new Map<string, Promise<void>>();
  private failures = new Map<string, Map<string, unknown>>();
  private changed = new Map<string, number>();
  private revision = 0;

  constructor(private readonly persist: (project: Project) => Promise<Project>) {}

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };
  snapshot = () => this.view;
  checkpoint = () => this.revision;

  overlay(id: string, acknowledged: Project): Project {
    let visible = acknowledged;
    for (const { edit } of this.pending.get(id) ?? []) {
      if (edit) visible = { ...visible, ...edit(visible) };
    }
    return visible;
  }

  private notify() {
    this.view = this.acknowledged.map(p => this.overlay(p.id, p));
    for (const listener of this.listeners) listener();
  }

  /** A list request may race newer replies, creations and deletions. Never
   * replay an optimistic toggle on a refresh that already contains it. */
  refresh(list: Project[], since = this.revision) {
    const current = new Map(this.acknowledged.map(p => [p.id, p]));
    const keep = (id: string) => this.pending.has(id) || (this.changed.get(id) ?? 0) > since;
    const next = new Map<string, Project>();
    for (const item of list) {
      const row = keep(item.id) ? current.get(item.id) : item;
      if (row) next.set(item.id, row);
    }
    for (const [id, row] of current) if (keep(id) && !next.has(id)) next.set(id, row);
    this.acknowledged = [...next.values()];
    this.notify();
  }

  add(project: Project) {
    this.changed.set(project.id, ++this.revision);
    this.acknowledged = [...this.acknowledged.filter(p => p.id !== project.id), project];
    this.notify();
  }

  remove(id: string) {
    this.changed.set(id, ++this.revision);
    this.acknowledged = this.acknowledged.filter(p => p.id !== id);
    this.failures.delete(id);
    this.notify();
  }

  private latest(id: string) {
    const project = this.acknowledged.find(p => p.id === id);
    if (!project) throw new Error("当前队伍已变更，请重新选择。");
    return project;
  }

  patch: ProjectPatch = async (id, keys, edit) => {
    await this.serialize(id, keys, latest => this.persist({ ...latest, ...edit(latest) }), edit);
  };

  command: ProjectCommand = (id, keys, run) => this.serialize(id, keys, run);

  /** The scene writes stay inside the same barrier even after the backend
   * accepted the formation. A failed scene write must not revert that reply. */
  formation(id: string, keys: OperationKeys, plan: (latest: Project) => {
    fields: Pick<Project, "slots" | "grandCardStrategy" | "grandServants">;
    relocate: () => Promise<void>;
  }) {
    let relocate: (() => Promise<void>) | undefined;
    return this.serialize(id, keys, latest => {
      const update = plan(latest);
      relocate = update.relocate;
      return this.persist({ ...latest, ...update.fields });
    }, undefined, () => relocate!());
  }

  private serialize(id: string, keys: OperationKeys, run: (latest: Project) => Promise<Project>,
    edit?: ProjectChange, after?: () => Promise<void>): Promise<Project> {
    const prior = this.tails.get(id);
    const entry: PendingEdit = { edit };
    const pending = this.pending.get(id) ?? new Set<PendingEdit>();
    this.pending.set(id, pending);
    pending.add(entry);
    const fields = typeof keys === "string" ? [keys] : keys;

    const task = (async () => {
      await prior;
      try {
        const saved = await run(this.latest(id));
        if (saved.id !== id) throw new Error("保存返回了其他队伍，请重新读取。");
        this.changed.set(id, ++this.revision);
        this.acknowledged = this.acknowledged.map(p => p.id === id ? saved : p);
        if (after) await after();
        const failures = this.failures.get(id);
        for (const field of fields) failures?.delete(field);
        if (!failures?.size) this.failures.delete(id);
        return saved;
      } catch (error) {
        const failures = this.failures.get(id) ?? new Map<string, unknown>();
        for (const field of fields) failures.set(field, error);
        this.failures.set(id, failures);
        throw error;
      } finally {
        pending.delete(entry);
        if (!pending.size) this.pending.delete(id);
        this.notify();
      }
    })();
    const settle = () => { if (this.tails.get(id) === tail) this.tails.delete(id); };
    const tail = task.then(settle, settle);
    this.tails.set(id, tail);
    if (edit) this.notify();
    return task;
  }

  async drain(id: string) {
    while (this.tails.has(id)) await this.tails.get(id);
  }

  /** Why the latest edit of a field is not on disk, until that field is saved. */
  failure(id: string | null): string | null {
    const failed = id == null ? undefined : this.failures.get(id);
    return failed?.size ? String(failed.values().next().value) : null;
  }

  async wait(id: string): Promise<Project> {
    do { await this.drain(id); } while (this.tails.has(id));
    const failed = this.failure(id);
    if (failed) throw new Error(`编队尚有保存失败的修改，请重新编辑保存后再试。 ${failed}`);
    return this.latest(id);
  }
}
