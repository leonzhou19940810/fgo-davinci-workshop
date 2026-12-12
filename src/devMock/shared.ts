

export type InvokeArgs = Record<string, unknown>;

export function clone<T>(value: T): T {
  return structuredClone(value);
}
