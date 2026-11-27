import { describe, expect, it, vi } from "vitest";
import type { AnalysisStatus } from "./api";
import { createAnalysisStatus, type AnalysisStatusDeps } from "./analysisStatus.svelte";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

function status(overrides: Partial<AnalysisStatus> = {}): AnalysisStatus {
  return { analysed: 0, failed: 0, total: 10, away: 0, missing: 0, running: false, paused_reason: null, ...overrides };
}

/// A store whose first read answers `first` (after `release` when given) and whose event the
/// test sends.
function rig(first: AnalysisStatus, gate?: Promise<void>) {
  let send: ((next: AnalysisStatus) => void) | null = null;
  const deps: AnalysisStatusDeps = {
    load: vi.fn(async () => {
      await gate;
      return first;
    }),
    listen: vi.fn(async (handler) => {
      send = handler;
      return () => {};
    }),
  };
  return { store: createAnalysisStatus(deps), deps, send: (next: AnalysisStatus) => send?.(next) };
}

describe("the analysis status", () => {
  it("reads nothing before start, then the status, then each change", async () => {
    const { store, deps, send } = rig(status({ analysed: 3 }));
    expect(store.status).toBeNull();
    expect(deps.load).not.toHaveBeenCalled();
    store.start();
    store.start();
    await settle();
    expect(deps.load).toHaveBeenCalledOnce();
    expect(store.status?.analysed).toBe(3);
    send(status({ analysed: 4, running: true }));
    expect(store.status).toMatchObject({ analysed: 4, running: true });
  });

  it("keeps an event that arrives before the first read answers", async () => {
    let release = () => {};
    const gate = new Promise<void>((resolve) => (release = resolve));
    const { store, send } = rig(status({ analysed: 1 }), gate);
    store.start();
    await settle();
    send(status({ analysed: 7 }));
    release();
    await settle();
    expect(store.status?.analysed).toBe(7);
  });
});
