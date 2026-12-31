// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { QueueItem, RemoteState } from "../lib/api";
import { RemoteActions } from "./actions.svelte";
import type { RemoteApi } from "./api";
import QueuePanel from "./components/QueuePanel.svelte";
import Sheet from "./components/Sheet.svelte";
import { FRAME_KEY, REMOTE_KEY } from "./context";
import { choose } from "./pageFixture";
import { openFrame } from "./playerFixture";
import { RemoteError } from "./rpc";
import { RemoteStore } from "./store.svelte";

function item(id: number): QueueItem {
  return {
    track_id: `tidal:${id}`,
    title: `Song ${id}`,
    artist: "Artist",
    album: "Album",
    duration_secs: 200,
    artist_refs: [{ ref: "tidal:7", name: "Artist" }],
    album_id: "tidal:9",
  };
}

function state(patch: Partial<RemoteState> = {}): RemoteState {
  return {
    loggedIn: true,
    playing: true,
    buffering: false,
    current: { trackId: "tidal:3", title: "Song 3", artist: "Artist", album: "Album", cover: null, durationSecs: 200 },
    currentIndex: 2,
    positionMs: 0,
    durationMs: 200_000,
    volume: 0.5,
    shuffle: false,
    repeat: "off",
    queueLen: 5,
    queueRev: 1,
    stream: null,
    bitPerfect: false,
    dspStages: [],
    ...patch,
  };
}

function setup(calls: Partial<RemoteApi> = {}) {
  const items = [1, 2, 3, 4, 5].map(item);
  const store = new RemoteStore({
    call: (async (method: string) => {
      if (method !== "get_queue_page") throw new Error(`unexpected ${method}`);
      return { items, total: 5, offset: 0, limit: 100, currentIndex: 2, queueRev: 1 };
    }) as never,
  });
  store.applyState(state(), true);
  const api = calls as RemoteApi;
  const actions = new RemoteActions(api);
  const context = new Map<unknown, unknown>([
    [REMOTE_KEY, { api, store, actions }],
    [FRAME_KEY, openFrame()],
  ]);
  return { store, actions, context };
}

// jsdom has no layout, so nothing to watch.
vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    unobserve() {}
    disconnect() {}
  },
);

afterEach(cleanup);

describe("phone queue", () => {
  it("marks the playing row and fades the played ones", async () => {
    const { context } = setup();
    render(QueuePanel, { context });
    await screen.findByText("Song 5");
    const rows = screen.getAllByRole("listitem");
    const current = rows.find((row) => row.getAttribute("aria-current") === "true");
    expect(current?.textContent).toContain("Song 3");
    expect(current?.querySelector(".now")).not.toBeNull();
    const played = rows.filter((row) => row.classList.contains("played")).map((row) => row.textContent);
    expect(played).toHaveLength(2);
    expect(played.join(" ")).toContain("Song 1");
    expect(played.join(" ")).toContain("Song 2");
  });

  it("stops the disc while the PC is paused", async () => {
    const { store, context } = setup();
    store.applyState(state({ playing: false }), false);
    render(QueuePanel, { context });
    await screen.findByText("Song 5");
    const now = document.querySelector(".now");
    expect(now?.classList.contains("spinning")).toBe(false);
  });

  it("puts a row back where it was, with its links, when that is undone", async () => {
    const queueRemove = vi.fn(async (_index: number) => {});
    const queueInsert = vi.fn(async (_index: number, _items: QueueItem[]) => {});
    const { actions, context } = setup({ queueRemove, queueInsert });
    render(QueuePanel, { context });
    await fireEvent.click(await screen.findByRole("button", { name: "Remove Song 4" }));
    expect(queueRemove.mock.calls).toEqual([[3]]);
    await waitFor(() => expect(actions.toast).toBe("Taken out of the queue"));
    expect(actions.toastKey?.label).toBe("Undo");
    await actions.runToast();
    expect(queueInsert.mock.calls).toEqual([[3, [item(4)]]]);
  });

  it("offers nothing to undo when the row could not be taken out", async () => {
    const { actions, context } = setup({ queueRemove: vi.fn().mockRejectedValue(new Error("busy")) });
    render(QueuePanel, { context });
    await fireEvent.click(await screen.findByRole("button", { name: "Remove Song 4" }));
    await waitFor(() => expect(actions.toast).toBe("busy"));
    expect(actions.toastKey).toBeNull();
  });
});

describe("saving the queue", () => {
  const field = () => screen.getByRole("textbox", { name: "Playlist name" }) as HTMLInputElement;
  const save = () => screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;

  async function name(saveQueue: RemoteApi["saveQueue"]) {
    const { actions, context } = setup({ saveQueue });
    actions.go = vi.fn();
    render(Sheet, { context });
    actions.openQueue(true);
    await choose({ actions }, "Save as playlist…");
    await screen.findByRole("dialog", { name: "Save queue as playlist" });
    return actions;
  }

  it("asks for a name, with one to begin with that a key replaces, and offers to open it", async () => {
    const saveQueue = vi.fn(async (as: string) => ({ id: "oxitide:pl7", name: as }) as never);
    const actions = await name(saveQueue);
    expect(field().value).toMatch(/^Queue, /);
    expect([document.activeElement, field().selectionStart, field().selectionEnd]).toEqual([field(), 0, field().value.length]);
    await fireEvent.input(field(), { target: { value: "   " } });
    expect(save().disabled).toBe(true);
    await fireEvent.input(field(), { target: { value: " Sunday " } });
    await fireEvent.click(save());
    expect(saveQueue.mock.calls).toEqual([["Sunday"]]);
    await waitFor(() => expect(actions.toast).toBe("Saved as Sunday"));
    expect([actions.sheet, actions.playlistsRev]).toEqual([null, 1]);
    await actions.runToast();
    expect(actions.go).toHaveBeenCalledWith("#/oxitide/pl7");
  });

  it("says why it could not", async () => {
    const actions = await name(vi.fn().mockRejectedValue(new RemoteError("failed", "disk full")));
    await fireEvent.submit(field().form!);
    await waitFor(() => expect(actions.toast).toContain("disk full"));
    expect([actions.toastKey, actions.playlistsRev]).toEqual([null, 0]);
  });
});
