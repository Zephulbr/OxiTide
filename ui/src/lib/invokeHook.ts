/// Every backend call in `api.ts` runs through `observed`, so the preview's
/// field log (`fieldLog.svelte.ts`) can time it and see it fail. Without an
/// observer (release builds, and before the field log starts) it is a plain
/// call. Kept apart from `fieldLog` so `api.ts` imports nothing that imports it.

/// `error` is `undefined` when the call succeeded.
export type InvokeObserver = (command: string, ms: number, error: unknown) => void;

let observer: InvokeObserver | null = null;

export function setInvokeObserver(next: InvokeObserver | null) {
  observer = next;
}

export function observed<T>(command: string, run: () => Promise<T>): Promise<T> {
  const watch = observer;
  if (!watch) return run();
  const started = performance.now();
  const report = (error: unknown) => {
    try {
      watch(command, performance.now() - started, error);
    } catch {
      /* the observer never breaks a call */
    }
  };
  return run().then(
    (value) => {
      report(undefined);
      return value;
    },
    (error: unknown) => {
      report(error ?? new Error("unknown error"));
      throw error;
    },
  );
}
