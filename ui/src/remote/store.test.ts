import { describe, expect, it, vi } from "vitest";
import type { QueueItem, RemoteState } from "../lib/api";
import { RemoteError } from "./rpc";
import { RemoteStore } from "./store.svelte";

function remoteState(patch: Partial<RemoteState> = {}): RemoteState {
  return {
    loggedIn: true,
    playing: true,
    buffering: false,
    current: {
      trackId: "tidal:1",
      title: "One",
      artist: "A",
      album: "B",
      cover: null,
      durationSecs: 200,
      explicit: false,
      audioQuality: "lossless",
    },
    currentIndex: 0,
    positionMs: 1000,
    durationMs: 200_000,
    volume: 0.5,
    volumeFixed: false,
    shuffle: false,
    repeat: "off",
    queueLen: 3,
    queueRev: 0,
    stream: null,
    bitPerfect: false,
    dspStages: [],
    ...patch,
  };
}

function item(id: number): QueueItem {
  return { track_id: `tidal:${id}`, title: `T${id}`, artist: "A", album: "B", duration_secs: 100 };
}

class FakeSource {
  static last: FakeSource | null = null;
  listeners = new Map<string, (event: { data: string }) => void>();
  onerror: (() => void) | null = null;
  closed = false;
  constructor(readonly url: string) {
    FakeSource.last = this;
  }
  addEventListener(name: string, fn: (event: { data: string }) => void) {
    this.listeners.set(name, fn);
  }
  close() {
    this.closed = true;
  }
  emit(name: string, data: unknown) {
    this.listeners.get(name)?.({ data: JSON.stringify(data) });
  }
}

function setup(call: (method: string, params?: Record<string, unknown>) => Promise<unknown>) {
  const timers: (() => void)[] = [];
  let clock = 10_000;
  const store = new RemoteStore({
    call: call as never,
    openEvents: (url) => new FakeSource(url) as never,
    now: () => clock,
    setTimer: (fn) => {
      timers.push(fn);
      return timers.length;
    },
    clearTimer: () => {},
  });
  return {
    store,
    timers,
    advance: (ms: number) => (clock += ms),
  };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("a skip on the phone", () => {
  async function three(patch: Partial<RemoteState> = {}) {
    const made = setup(async () => ({
      items: [item(1), item(2), item(3)],
      total: 3,
      offset: 0,
      limit: 100,
      currentIndex: 1,
      queueRev: 0,
    }));
    made.store.applyState(remoteState({ currentIndex: 1, ...patch }), true);
    await made.store.ensureQueue(0, 3);
    return made;
  }

  it("knows the rows on either side, and the queue's ends", async () => {
    const { store } = await three();
    expect([store.beside(1), store.beside(-1)]).toEqual([2, 0]);
    store.applyState(remoteState({ currentIndex: 2 }), false);
    expect(store.beside(1)).toBeNull();
    store.applyState(remoteState({ currentIndex: 2, repeat: "all" }), false);
    expect(store.beside(1)).toBe(0);
    store.applyState(remoteState({ currentIndex: 0, repeat: "all" }), false);
    expect(store.beside(-1)).toBeNull();
    store.applyState(remoteState({ current: null, currentIndex: null }), false);
    expect([store.beside(1), store.beside(-1)]).toEqual([null, null]);
  });

  // The engine's `Queue::peek_next_index`.
  it("knows what plays next by the engine's rule, which is not always where a skip goes", async () => {
    const { store } = await three();
    const next = (currentIndex: number, repeat: RemoteState["repeat"]) => {
      store.applyState(remoteState({ currentIndex, repeat }), false);
      return store.comesNext();
    };
    expect([next(1, "off"), next(2, "off")]).toEqual([2, null]);
    expect([next(1, "one"), next(2, "one")]).toEqual([1, 2]);
    expect([next(1, "all"), next(2, "all")]).toEqual([2, 0]);
    store.applyState(remoteState({ current: null, currentIndex: null }), false);
    expect(store.comesNext()).toBeNull();
  });

  it("is shown before the PC has done it, from the start of the track", async () => {
    const { store, advance } = await three({ positionMs: 90_000 });
    store.expect(2);
    expect(store.state).toMatchObject({ currentIndex: 2, positionMs: 0, durationMs: 100_000, playing: true });
    expect(store.state?.current).toMatchObject({ trackId: "tidal:3", title: "T3" });
    advance(400);
    // What the PC sent before it took the skip still speaks of the old track.
    store.applyPosition({ positionMs: 91_000, durationMs: 200_000 });
    store.applyState(remoteState({ currentIndex: 1, positionMs: 91_000 }), false);
    expect(store.state?.current?.trackId).toBe("tidal:3");
    expect(store.positionAt()).toBe(400);
  });

  it("ends with the PC's own word for it", async () => {
    const { store } = await three();
    store.expect(2);
    const current = { ...remoteState().current!, trackId: "tidal:3" as const, title: "Three" };
    store.applyState(remoteState({ currentIndex: 2, current, positionMs: 20 }), false);
    expect(store.state?.current?.title).toBe("Three");
    store.applyPosition({ positionMs: 1020, durationMs: 100_000 });
    expect(store.state?.positionMs).toBe(1020);
  });

  it("is taken back when the PC refuses, says nothing, or changes the queue", async () => {
    const refused = await three();
    refused.store.expect(2);
    refused.store.expect(null);
    expect(refused.store.state?.currentIndex).toBe(1);

    const silent = await three();
    silent.store.expect(0);
    silent.timers[silent.timers.length - 1]();
    expect(silent.store.state?.currentIndex).toBe(1);

    const moved = await three();
    moved.store.expect(2);
    moved.store.applyState(remoteState({ currentIndex: 0, queueRev: 1 }), false);
    expect(moved.store.state?.currentIndex).toBe(0);
  });

  it("waits for the PC when the row is not known", async () => {
    const { store } = setup(async () => remoteState());
    store.applyState(remoteState({ currentIndex: 1 }), true);
    store.expect(2);
    expect(store.state?.currentIndex).toBe(1);
  });
});

describe("remote store", () => {
  it("probes, opens the stream, and applies snapshot then deltas", async () => {
    const { store } = setup(async () => remoteState());
    store.start();
    await flush();
    const source = FakeSource.last!;
    expect(source.url).toBe("/api/events");
    source.emit("snapshot", remoteState({ positionMs: 5000 }));
    expect(store.phase).toBe("live");
    expect(store.state?.positionMs).toBe(5000);
    source.emit("state", remoteState({ playing: false, volume: 0.9 }));
    expect(store.state?.playing).toBe(false);
    expect(store.state?.volume).toBe(0.9);
    source.emit("position", { positionMs: 7000, durationMs: 200_000 });
    expect(store.state?.positionMs).toBe(7000);
  });

  it("interpolates the position while playing", async () => {
    const { store, advance } = setup(async () => remoteState());
    store.applyState(remoteState({ positionMs: 1000 }), true);
    advance(1500);
    expect(store.positionAt()).toBe(2500);
    store.applyState(remoteState({ positionMs: 1000, playing: false }), false);
    advance(1500);
    expect(store.positionAt()).toBe(1000);
  });

  it("marks an unknown phone as unpaired", async () => {
    const { store } = setup(async () => {
      throw new RemoteError("unauthorized", "x", 401);
    });
    store.start();
    await flush();
    expect(store.phase).toBe("unpaired");
  });

  it("reconnects with backoff and resyncs with a fresh probe", async () => {
    let up = true;
    const call = vi.fn(async () => {
      if (!up) throw new RemoteError("offline", "down", 0);
      return remoteState();
    });
    const { store, timers } = setup(call);
    store.start();
    await flush();
    FakeSource.last!.emit("snapshot", remoteState());
    up = false;
    const first = FakeSource.last!;
    first.onerror?.();
    expect(first.closed).toBe(true);
    expect(store.phase).toBe("reconnecting");
    timers.shift()!();
    await flush();
    expect(store.phase).toBe("reconnecting");
    up = true;
    timers.shift()!();
    await flush();
    expect(FakeSource.last).not.toBe(first);
    FakeSource.last!.emit("snapshot", remoteState({ queueRev: 4 }));
    expect(store.phase).toBe("live");
  });

  it("goes back to pairing after a revoke", async () => {
    let paired = true;
    const { store } = setup(async () => {
      if (!paired) throw new RemoteError("unauthorized", "x", 401);
      return remoteState();
    });
    store.start();
    await flush();
    const source = FakeSource.last!;
    source.emit("snapshot", remoteState());
    paired = false;
    source.emit("revoked", {});
    await flush();
    expect(source.closed).toBe(true);
    expect(store.phase).toBe("unpaired");
  });

  it("invalidates queue pages when queueRev moves", async () => {
    const pages: Record<string, unknown>[] = [];
    let rev = 0;
    const call = vi.fn(async (method: string, params?: Record<string, unknown>) => {
      if (method === "get_queue_page") {
        pages.push(params!);
        return {
          items: [item(1), item(2), item(3)],
          total: 3,
          offset: 0,
          limit: 100,
          currentIndex: 0,
          queueRev: rev,
        };
      }
      return remoteState();
    });
    const { store } = setup(call);
    store.applyState(remoteState(), true);
    await store.ensureQueue(0, 3);
    expect(store.queueItem(2)?.track_id).toBe("tidal:3");
    await store.ensureQueue(0, 3);
    expect(pages).toHaveLength(1);

    store.applyState(remoteState({ queueRev: 0 }), false);
    expect(store.queueItem(0)?.track_id).toBe("tidal:1");

    rev = 1;
    store.applyState(remoteState({ queueRev: 1 }), false);
    expect(store.queueItem(0)).toBeUndefined();
    await store.ensureQueue(0, 3);
    expect(pages).toHaveLength(2);
    expect(store.queueItem(0)?.track_id).toBe("tidal:1");
  });

  it("forwards favorite events and shows a new volume at once", async () => {
    const { store } = setup(async () => remoteState());
    const seen: unknown[] = [];
    store.onFavorite = (change) => seen.push(change);
    store.handle("favorite", JSON.stringify({ kind: "track", id: 4, favorite: true }));
    expect(seen).toEqual([{ kind: "track", id: 4, favorite: true }]);
    store.applyState(remoteState({ volume: 0.5 }), true);
    store.noteVolume(0.8);
    expect(store.state?.volume).toBe(0.8);
  });

  it("notes session changes", () => {
    const { store } = setup(async () => remoteState());
    store.handle("session", JSON.stringify("loggedOut"));
    expect(store.session).toBe("Signed out on the PC.");
    store.applyState(remoteState({ loggedIn: true }), false);
    expect(store.session).toBe("");
    store.applyState(remoteState({ loggedIn: false, current: null }), true);
    expect(store.session).toContain("Sign in on the PC");
  });
});
