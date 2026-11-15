import { describe, expect, it, vi } from "vitest";
import type { SourceInfo } from "./api";
import { createSources, type SourcesDeps } from "./sources.svelte";

function info(key: string, overrides: Partial<SourceInfo> = {}): SourceInfo {
  return {
    key,
    kind: key === "tidal" ? "tidal" : "local",
    name: key === "tidal" ? "TIDAL" : "Local",
    state: "ready",
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false },
    ...overrides,
  };
}

/// A store whose load answers `loaded` and whose listener the test can call.
function fakeDeps(loaded: SourceInfo[] = []) {
  let handler: ((info: SourceInfo) => void) | null = null;
  const deps: SourcesDeps = {
    load: vi.fn(async () => loaded),
    listen: vi.fn(async (next: (info: SourceInfo) => void) => {
      handler = next;
      return () => {};
    }),
  };
  return {
    deps,
    emit(next: SourceInfo) {
      if (handler === null) throw new Error("not listening");
      handler(next);
    },
  };
}

/// Lets the load's promise and its follow-up run.
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("the source list", () => {
  it("keeps the registry order it loads and reorders when applied", async () => {
    const { deps } = fakeDeps([info("tidal"), info("local")]);
    const sources = createSources(deps);
    sources.start();
    await settle();
    expect(sources.list.map((s) => s.key)).toEqual(["tidal", "local"]);

    sources.apply([info("local"), info("tidal")]);
    expect(sources.list.map((s) => s.key)).toEqual(["local", "tidal"]);
  });

  it("starts once, and a failing load leaves the list empty without throwing", async () => {
    const { deps } = fakeDeps();
    deps.load = vi.fn(async () => {
      throw new Error("offline");
    });
    const sources = createSources(deps);
    sources.start();
    sources.start();
    await settle();
    expect(deps.listen).toHaveBeenCalledTimes(1);
    expect(deps.load).toHaveBeenCalledTimes(1);
    expect(sources.list).toEqual([]);
  });

  it("appends a source it has not seen and replaces one it has", async () => {
    const { deps, emit } = fakeDeps([info("tidal")]);
    const sources = createSources(deps);
    sources.start();
    await settle();
    emit(info("local"));
    expect(sources.list.map((s) => s.key)).toEqual(["tidal", "local"]);
    emit(info("local", { state: "unavailable" }));
    expect(sources.get("local")?.state).toBe("unavailable");
    expect(sources.list.map((s) => s.key)).toEqual(["tidal", "local"]);
  });

  it("keeps an unchanged entry's object, so readers of the list do not re-run", async () => {
    const { deps, emit } = fakeDeps([info("tidal"), info("local")]);
    const sources = createSources(deps);
    sources.start();
    await settle();
    const before = sources.get("local");
    emit(info("local", { activity: { kind: "scanning", done: 3, total: 10 } }));
    expect(sources.get("local")).toBe(before);
  });

  it("keeps background activity apart from the list", async () => {
    const { deps, emit } = fakeDeps([info("local")]);
    const sources = createSources(deps);
    sources.start();
    await settle();
    const list = sources.list;
    emit(info("local", { activity: { kind: "scanning", done: 3, total: 10 } }));
    expect(sources.activity("local")).toEqual({ kind: "scanning", done: 3, total: 10 });
    expect(sources.list).toBe(list);
    expect(sources.activity("missing")).toEqual({ kind: "none" });
  });

  it("notifies listeners with the state and activity a change replaces", async () => {
    const { deps, emit } = fakeDeps([info("local", { activity: { kind: "scanning", done: 1, total: 4 } })]);
    const sources = createSources(deps);
    sources.start();
    await settle();
    const seen: unknown[] = [];
    sources.onChange((change) => seen.push(change));
    emit(info("local", { activity: { kind: "none" } }));
    expect(seen).toHaveLength(1);
    expect(seen[0]).toMatchObject({
      info: { key: "local", activity: { kind: "none" } },
      previousState: "ready",
      previousActivity: { kind: "scanning", done: 1, total: 4 },
    });
  });

  it("stops notifying a listener once it unsubscribes", async () => {
    const { deps, emit } = fakeDeps([info("local")]);
    const sources = createSources(deps);
    sources.start();
    await settle();
    const listener = vi.fn();
    const stop = sources.onChange(listener);
    stop();
    emit(info("local", { state: "error", message: "boom" }));
    expect(listener).not.toHaveBeenCalled();
  });

  it("counts each settled report (ready and idle), not the busy ones", async () => {
    const { deps, emit } = fakeDeps([info("local")]);
    const sources = createSources(deps);
    sources.start();
    await settle();
    const first = sources.settled;
    emit(info("local", { activity: { kind: "scanning", done: 1, total: 2 } }));
    expect(sources.settled).toBe(first);
    emit(info("local", { activity: { kind: "none" } }));
    expect(sources.settled).toBe(first + 1);
  });

  it("passes the disabled state through for the sidebar to hide", async () => {
    const { deps, emit } = fakeDeps([info("local")]);
    const sources = createSources(deps);
    sources.start();
    await settle();
    emit(info("local", { state: "disabled" }));
    expect(sources.get("local")?.state).toBe("disabled");
  });
});
