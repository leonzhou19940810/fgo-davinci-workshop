export type OperationKeys = string | readonly string[];

/** Transient IPC coordination only; persisted state remains backend-owned. */
export class PendingProjectWrites {
  private sequence = 0;
  private pending = new Map<string, Set<Promise<unknown>>>();
  private latest = new Map<string, number>();
  private failures = new Map<string, Map<string, unknown>>();
  private tails = new Map<string, Promise<void>>();

  // Register even queued edits immediately so wait() includes them. A failed
  // write stays visible to track(), but must not prevent the next edit.
  enqueue(projectId: string, operations: OperationKeys, action: () => Promise<void>): Promise<void> {
    const previous = this.tails.get(projectId);
    const task = this.track(projectId, operations, async () => {
      await previous;
      await action();
    });
    const finish = () => {
      if (this.tails.get(projectId) === tail) this.tails.delete(projectId);
    };
    const tail = task.then(finish, finish);
    this.tails.set(projectId, tail);
    return task;
  }

  track<T>(projectId: string, operations: OperationKeys, action: () => Promise<T>): Promise<T> {
    const sequence = ++this.sequence;
    // A single IPC can commit multiple fields. A later retry may cover only one.
    const keys = typeof operations === "string" ? [operations] : operations;
    for (const operation of keys) this.latest.set(`${projectId}:${operation}`, sequence);
    const task = Promise.resolve().then(action);
    const pending = this.pending.get(projectId) ?? new Set();
    this.pending.set(projectId, pending);
    pending.add(task);
    const finish = (failed: boolean, error?: unknown) => {
      pending.delete(task);
      if (pending.size === 0) this.pending.delete(projectId);
      for (const operation of keys) {
        const key = `${projectId}:${operation}`;
        if (this.latest.get(key) !== sequence) continue;
        this.latest.delete(key);
        if (failed) {
          const failures = this.failures.get(projectId) ?? new Map();
          failures.set(operation, error);
          this.failures.set(projectId, failures);
        } else {
          this.failures.get(projectId)?.delete(operation);
        }
      }
      if (this.failures.get(projectId)?.size === 0) this.failures.delete(projectId);
    };
    void task.then(() => finish(false), (error: unknown) => finish(true, error));
    return task;
  }

  async wait(projectId: string): Promise<void> {
    while (this.pending.get(projectId)?.size) {
      await Promise.allSettled([...this.pending.get(projectId)!]);
    }
    if (this.failures.get(projectId)?.size) {
      throw new Error("编队尚有保存失败的修改，请重新编辑保存后再分享。");
    }
  }
}
