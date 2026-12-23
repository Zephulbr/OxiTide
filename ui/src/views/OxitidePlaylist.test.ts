// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { OxitidePlaylist as PlaylistDto, OxitidePlaylistEntry } from "../lib/api";
import { t } from "../lib/i18n.svelte";
import { M3U8_CONTEXT, type M3u8Transfer } from "../lib/m3u8Transfer.svelte";
import { menu } from "../lib/menu.svelte";
import type { Nav } from "../lib/nav.svelte";
import { oxitidePlaylists } from "../lib/oxitidePlaylists.svelte";
import { playSource } from "../lib/playSource.svelte";
import { sidebarLayout } from "../lib/sidebarLayout.svelte";
import { fakePlayer } from "../lib/test/fakes";

const api = vi.hoisted(() => ({
  oxitidePlaylist: vi.fn(),
  oxitidePlaylistRemove: vi.fn(),
  oxitidePlaylistMove: vi.fn(),
  oxitidePlaylistUpdate: vi.fn(),
  oxitidePlaylistDelete: vi.fn(),
  getTrackSummaries: vi.fn(),
  playTracks: vi.fn(),
  setPlaySource: vi.fn(async () => {}),
}));

/// The commands under test are the test's; anything else the page touches answers
/// with an empty list, so nothing reaches Tauri.
vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: new Proxy(api as Record<string, unknown>, {
      get: (target, name: string) => (name in target ? target[name] : async () => []),
    }),
  };
});

// The table is its own component with its own tests; here it is a probe that lists the
// rows the page hands it and exposes the callbacks the page gives the table.
vi.mock("../lib/components/TrackTable.svelte", async () => ({
  default: (await import("../lib/test/TrackTableProbe.svelte")).default,
}));

let emit: ((event: { payload: string | null }) => void) | null = null;
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (_name: string, handler: (event: { payload: string | null }) => void) => {
    emit = handler;
    return () => {};
  }),
}));

import OxitidePlaylist from "./OxitidePlaylist.svelte";

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  Element.prototype.animate ??= function () {
    return { cancel() {}, finish() {}, finished: Promise.resolve(), playState: "finished" } as unknown as Animation;
  };
});

const ID = "oxitide:11111111-1111-4111-8111-111111111111" as const;

function playlist(count: number, overrides: Partial<PlaylistDto> = {}): PlaylistDto {
  return { id: ID, name: "Road trip", description: "For the car", created_at: 1, updated_at: 2, count, covers: [], ...overrides };
}

function entry(position: number, track = `tidal:${position + 1}`, title = `Song ${position + 1}`): OxitidePlaylistEntry {
  return {
    position,
    track: track as OxitidePlaylistEntry["track"],
    snapshot: { track_id: track as OxitidePlaylistEntry["track"], title, artist: "Artist", album: "Album", duration_secs: 60 },
    added_at: 1_700_000_000_000,
  };
}

/// What `oxitide_playlist` answers: `items` as one page of a list that holds `total`.
function page(items: OxitidePlaylistEntry[], total = items.length, overrides: Partial<PlaylistDto> = {}) {
  return { playlist: playlist(total, overrides), entries: { items, total } };
}

/// Every ref answers as available unless named in `missing`.
function summaries(missing: string[] = []) {
  api.getTrackSummaries.mockImplementation(async (refs: string[]) =>
    refs.map((track) =>
      missing.includes(track) ? null : { track, title: "x", artist: "y", duration_secs: 1, available: true },
    ),
  );
}

const toasts = { show: vi.fn(), toasts: [] };
const playlistActions = { openPicker: vi.fn() };

function setup(canBack = true, transfer?: M3u8Transfer) {
  const nav = { goto: vi.fn(), back: vi.fn(), canBack, route: { name: "playlist", id: ID } } as unknown as Nav & {
    goto: ReturnType<typeof vi.fn>;
    back: ReturnType<typeof vi.fn>;
  };
  render(OxitidePlaylist, {
    props: {
      nav,
      id: ID,
      player: fakePlayer(),
      favorites: {} as never,
      playlistActions: playlistActions as never,
      toasts: toasts as never,
    },
    context: new Map(transfer ? [[M3U8_CONTEXT, transfer]] : []),
  });
  return nav;
}

const titles = () => screen.getAllByTestId("row").map((row) => row.textContent?.split(" play ")[0].trim());

beforeEach(() => {
  vi.clearAllMocks();
  // clearAllMocks keeps queued once-answers; a test that did not use them must not leak them.
  for (const fn of Object.values(api)) fn.mockReset();
  api.setPlaySource.mockResolvedValue(undefined);
  oxitidePlaylists.drop(ID);
  summaries();
  api.playTracks.mockResolvedValue(undefined);
  playSource.set(null);
});
afterEach(() => {
  cleanup();
  menu.close(false);
});

describe("an OxiTide playlist's page", () => {
  it("shows its header and the rows of its snapshots, in the playlist's order", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1), entry(2)]));
    setup();

    await screen.findByText("Song 3");
    expect(screen.getByRole("heading", { name: "Road trip" })).toBeTruthy();
    expect(screen.getByText("For the car")).toBeTruthy();
    expect(screen.getByText(/3 tracks/)).toBeTruthy();
    expect(titles()).toEqual(["Song 1", "Song 2", "Song 3"]);
    // The first page asks 200 rows, and the sources are asked once about that page.
    expect(api.oxitidePlaylist).toHaveBeenCalledWith(ID, { offset: 0, limit: 200 });
    expect(api.getTrackSummaries).toHaveBeenCalledTimes(1);
  });

  it("says so when the playlist is empty", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([]));
    setup();
    await screen.findByText(t("oxitide.empty"));
  });

  it("shows an error with a retry when the playlist cannot be read", async () => {
    api.oxitidePlaylist.mockRejectedValueOnce("no playlist oxitide:x");
    setup();
    await screen.findByText("no playlist oxitide:x");
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    await fireEvent.click(screen.getByRole("button", { name: t("common.retry") }));
    await screen.findByText("Song 1");
  });

  it("loads the rest of a long playlist in the background, 200 rows a call", async () => {
    const first = Array.from({ length: 200 }, (_, i) => entry(i));
    api.oxitidePlaylist
      .mockResolvedValueOnce(page(first, 250))
      .mockResolvedValueOnce(page(Array.from({ length: 50 }, (_, i) => entry(200 + i)), 250));
    setup();
    await screen.findByText("Song 200");
    await screen.findByText("Song 250");
    expect(api.oxitidePlaylist).toHaveBeenNthCalledWith(1, ID, { offset: 0, limit: 200 });
    expect(api.oxitidePlaylist).toHaveBeenNthCalledWith(2, ID, { offset: 200, limit: 200 });
    // Editing waits for the whole list, which is now loaded.
    expect(document.querySelector("ul")?.getAttribute("data-disabled")).toBe("false");
  });
});

describe("unavailable rows", () => {
  it("dims a row whose track its source no longer resolves, and counts it", async () => {
    summaries(["tidal:2"]);
    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1), entry(2)]));
    setup();
    await screen.findByText("Song 2");
    await waitFor(() =>
      expect(screen.getAllByTestId("row").map((row) => row.dataset.available)).toEqual(["true", "false", "true"]),
    );
    expect(screen.getByText(new RegExp(`${t("local.unavailable")}: 1`))).toBeTruthy();
  });

  it("shows the rows at once while a source has not answered, and dims them when it does", async () => {
    let answer: (found: unknown[]) => void = () => {};
    api.getTrackSummaries.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1)]));
    setup();
    await screen.findByText("Song 2");
    expect(screen.getAllByTestId("row").every((row) => row.dataset.available === "true")).toBe(true);
    // A row can be played before any source has answered.
    await fireEvent.click(screen.getByRole("button", { name: "play Song 2" }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));

    answer([null, { track: "tidal:2", title: "x", artist: "y", duration_secs: 1, available: true }]);
    await waitFor(() => expect(screen.getAllByTestId("row")[0].dataset.available).toBe("false"));
  });

  it("keeps a row as the snapshot says when its source could not answer", async () => {
    api.getTrackSummaries.mockRejectedValue("signed out");
    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1)]));
    setup();
    await screen.findByText("Song 2");
    await waitFor(() => expect(api.getTrackSummaries).toHaveBeenCalled());
    expect(screen.getAllByTestId("row").every((row) => row.dataset.available === "true")).toBe(true);
  });

  it("skips them in Play all, and records the play source as the oxitide: ref", async () => {
    summaries(["tidal:1"]);
    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1), entry(2)]));
    setup();
    await screen.findByText("Song 3");
    await waitFor(() => expect(screen.getAllByTestId("row")[0].dataset.available).toBe("false"));

    await fireEvent.click(screen.getByRole("button", { name: t("menu.play") }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
    const [items, start, shuffle] = api.playTracks.mock.calls[0];
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["tidal:2", "tidal:3"]);
    expect(start).toBe(0);
    expect(shuffle).toBe(false);
    expect(playSource.playlistId).toBe(ID);
    // The session keeps the oxitide: ref as the play source.
    expect(api.setPlaySource).toHaveBeenLastCalledWith(ID, expect.objectContaining({ kind: "playlist", name: "Road trip" }));
    expect(playSource.from).toMatchObject({ kind: "playlist", name: "Road trip", route: { name: "playlist", id: ID } });
  });

  it("starts a row play at the next playable row, and shuffles from the start", async () => {
    summaries(["tidal:2"]);
    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1), entry(2)]));
    setup();
    await screen.findByText("Song 3");
    await waitFor(() => expect(screen.getAllByTestId("row")[1].dataset.available).toBe("false"));

    await fireEvent.click(screen.getByRole("button", { name: "play Song 2" }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(1));
    const [items, start] = api.playTracks.mock.calls[0];
    expect(items.map((item: { track_id: string }) => item.track_id)).toEqual(["tidal:1", "tidal:3"]);
    expect(start).toBe(1);

    await fireEvent.click(screen.getByRole("button", { name: t("menu.shuffle") }));
    await waitFor(() => expect(api.playTracks).toHaveBeenCalledTimes(2));
    expect(api.playTracks.mock.calls[1][1]).toBe(0);
    expect(api.playTracks.mock.calls[1][2]).toBe(true);
  });

  it("tells the user when nothing can play, and plays nothing", async () => {
    summaries(["tidal:1", "tidal:2"]);
    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1)]));
    setup();
    await screen.findByText("Song 2");
    await waitFor(() => expect(screen.getAllByTestId("row").every((row) => row.dataset.available === "false")).toBe(true));
    await fireEvent.click(screen.getByRole("button", { name: t("menu.play") }));
    await waitFor(() => expect(toasts.show).toHaveBeenCalledWith(t("oxitide.playable.none"), { severity: "info" }));
    expect(api.playTracks).not.toHaveBeenCalled();
  });
});

describe("editing the order and the rows", () => {
  /// After a write the page reads the playlist again; the reload answers in `order`.
  function reloadAs(order: number[]) {
    api.oxitidePlaylist.mockResolvedValue(page(order.map((n, at) => entry(at, `tidal:${n}`, `Song ${n}`))));
  }

  it("removes a row by its position and shows the list the backend answers with", async () => {
    api.oxitidePlaylist.mockResolvedValueOnce(page([entry(0), entry(1), entry(2)]));
    api.oxitidePlaylistRemove.mockResolvedValue(playlist(2));
    setup();
    await screen.findByText("Song 3");

    reloadAs([1, 3]);
    await fireEvent.click(screen.getByRole("button", { name: "remove Song 2" }));
    await waitFor(() => expect(titles()).toEqual(["Song 1", "Song 3"]));
    expect(api.oxitidePlaylistRemove).toHaveBeenCalledWith(ID, [1]);
    expect(toasts.show).toHaveBeenCalledWith(t("playlist.removedOne"), { severity: "success" });
  });

  it("removes a selection in one request", async () => {
    api.oxitidePlaylist.mockResolvedValueOnce(page([entry(0), entry(1), entry(2)]));
    api.oxitidePlaylistRemove.mockResolvedValue(playlist(1));
    setup();
    await screen.findByText("Song 3");

    reloadAs([2]);
    await fireEvent.click(screen.getByRole("button", { name: "remove many" }));
    await waitFor(() => expect(titles()).toEqual(["Song 2"]));
    expect(api.oxitidePlaylistRemove).toHaveBeenCalledWith(ID, [0, 2]);
  });

  it("reports a refused removal and reads the list again", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1)]));
    api.oxitidePlaylistRemove.mockRejectedValue("position 5 is not in the playlist");
    setup();
    await screen.findByText("Song 2");
    await fireEvent.click(screen.getByRole("button", { name: "remove Song 1" }));
    await waitFor(() =>
      expect(toasts.show).toHaveBeenCalledWith(expect.stringContaining("position 5"), { severity: "error" }),
    );
    await waitFor(() => expect(api.oxitidePlaylist).toHaveBeenCalledTimes(2));
  });

  it("moves one dragged row with one move, and the order follows the backend's answer", async () => {
    api.oxitidePlaylist.mockResolvedValueOnce(page([entry(0), entry(1), entry(2)]));
    api.oxitidePlaylistMove.mockResolvedValue(playlist(3));
    setup();
    await screen.findByText("Song 3");

    reloadAs([2, 3, 1]);
    await fireEvent.click(screen.getByRole("button", { name: "drop one" }));
    // The table drops row 0 at index 2; nothing moves on screen until the backend has answered.
    await waitFor(() => expect(titles()).toEqual(["Song 2", "Song 3", "Song 1"]));
    expect(api.oxitidePlaylistMove.mock.calls).toEqual([[ID, 0, 2]]);
  });

  it("moves a dragged selection once per row, in order", async () => {
    api.oxitidePlaylist.mockResolvedValueOnce(page([0, 1, 2, 3, 4].map((n) => entry(n))));
    api.oxitidePlaylistMove.mockResolvedValue(playlist(5));
    setup();
    await screen.findByText("Song 5");

    reloadAs([3, 4, 1, 2, 5]);
    // Rows 0 and 1 are dropped on the gap before row 4: each goes to just before it, in turn.
    await fireEvent.click(screen.getByRole("button", { name: "drop many" }));
    await waitFor(() => expect(titles()).toEqual(["Song 3", "Song 4", "Song 1", "Song 2", "Song 5"]));
    expect(api.oxitidePlaylistMove.mock.calls).toEqual([
      [ID, 0, 3],
      [ID, 0, 3],
    ]);
  });

  it("stops at the first refused move and shows what the backend has", async () => {
    api.oxitidePlaylist.mockResolvedValueOnce(page([0, 1, 2, 3, 4].map((n) => entry(n))));
    api.oxitidePlaylistMove.mockResolvedValueOnce(playlist(5)).mockRejectedValueOnce("library is busy");
    setup();
    await screen.findByText("Song 5");

    reloadAs([2, 3, 4, 1, 5]);
    await fireEvent.click(screen.getByRole("button", { name: "drop many" }));
    await waitFor(() =>
      expect(toasts.show).toHaveBeenCalledWith(expect.stringContaining("library is busy"), { severity: "error" }),
    );
    expect(api.oxitidePlaylistMove).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(titles()).toEqual(["Song 2", "Song 3", "Song 4", "Song 1", "Song 5"]));
  });

  it("reloads when another surface wrote to this playlist, and for a null report, but not another playlist's", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    oxitidePlaylists.start();
    setup();
    await screen.findByText("Song 1");
    expect(api.oxitidePlaylist).toHaveBeenCalledTimes(1);

    emit?.({ payload: "oxitide:22222222-2222-4222-8222-222222222222" });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(api.oxitidePlaylist).toHaveBeenCalledTimes(1);

    api.oxitidePlaylist.mockResolvedValue(page([entry(0), entry(1)]));
    emit?.({ payload: ID });
    await screen.findByText("Song 2");

    api.oxitidePlaylist.mockResolvedValue(page([entry(1)]));
    emit?.({ payload: null });
    await waitFor(() => expect(titles()).toEqual(["Song 2"]));
  });
});

describe("renaming and deleting", () => {
  it("renames and re-describes through one update", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    api.oxitidePlaylistUpdate.mockResolvedValue(playlist(1, { name: "Highway", description: "Faster" }));
    setup();
    await screen.findByText("Song 1");

    await fireEvent.click(screen.getByTitle(t("playlist.edit")));
    await fireEvent.input(screen.getByLabelText(t("playlist.nameLabel")), { target: { value: "  Highway " } });
    await fireEvent.input(screen.getByLabelText(t("picker.descriptionLabel")), { target: { value: "Faster" } });
    await fireEvent.click(screen.getByRole("button", { name: t("common.save") }));

    await waitFor(() => expect(api.oxitidePlaylistUpdate).toHaveBeenCalledWith(ID, "Highway", "Faster"));
    await screen.findByRole("heading", { name: "Highway" });
  });

  async function openDelete() {
    await fireEvent.click(screen.getByTitle(t("detail.moreActions")));
    const item = menu.open?.items.find((entry) => entry.id === "delete");
    expect(item?.label).toBe(t("playlist.delete"));
    item?.run();
    await screen.findByText(t("collection.deletePlaylist"));
  }

  it("asks first, says how long it can be brought back, then deletes and goes back", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    api.oxitidePlaylistDelete.mockResolvedValue("20261123-playlist-delete");
    sidebarLayout().setPinned(ID, true);
    const nav = setup();
    await screen.findByText("Song 1");

    await openDelete();
    expect(screen.getByText(/stays in Recently deleted for 30 days/)).toBeTruthy();
    expect(api.oxitidePlaylistDelete).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: t("menu.delete") }));

    await waitFor(() => expect(api.oxitidePlaylistDelete).toHaveBeenCalledWith(ID));
    await waitFor(() => expect(nav.back).toHaveBeenCalledTimes(1));
    expect(toasts.show).toHaveBeenCalledWith(t("playlist.deleted"), { severity: "success" });
    // Its pin goes with it.
    expect(sidebarLayout().prefs.own.pinned).not.toContain(ID);
  });

  it("leaves the playlist and the page alone when the backup cannot be taken", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    api.oxitidePlaylistDelete.mockRejectedValue("no backup could be taken, so nothing was deleted");
    const nav = setup();
    await screen.findByText("Song 1");

    await openDelete();
    await fireEvent.click(screen.getByRole("button", { name: t("menu.delete") }));
    await waitFor(() =>
      expect(toasts.show).toHaveBeenCalledWith(expect.stringContaining("nothing was deleted"), { severity: "error" }),
    );
    expect(nav.back).not.toHaveBeenCalled();
    expect(screen.getByRole("heading", { name: "Road trip" })).toBeTruthy();
  });

  it("goes to Explore after a delete when there is no page to go back to", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    api.oxitidePlaylistDelete.mockResolvedValue("set");
    const nav = setup(false);
    await screen.findByText("Song 1");
    await openDelete();
    await fireEvent.click(screen.getByRole("button", { name: t("menu.delete") }));
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith({ name: "explore" }));
  });
});

describe("exporting as M3U8", () => {
  function transfer(busy = false) {
    return { busy, exportPlaylist: vi.fn(async () => {}) } as unknown as M3u8Transfer & {
      exportPlaylist: ReturnType<typeof vi.fn>;
    };
  }

  it("offers the export in the More menu, above Delete, and exports this playlist", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    const exporter = transfer();
    setup(true, exporter);
    await screen.findByText("Song 1");

    await fireEvent.click(screen.getByTitle(t("detail.moreActions")));
    const items = menu.open?.items ?? [];
    expect(items.map((item) => item.id)).toEqual(["pin", "export-m3u8", "delete"]);
    expect(items[1].label).toBe(t("m3u8.export"));
    items[1].run();
    expect(exporter.exportPlaylist).toHaveBeenCalledWith(ID);
  });

  it("is disabled while a transfer is running", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    setup(true, transfer(true));
    await screen.findByText("Song 1");
    await fireEvent.click(screen.getByTitle(t("detail.moreActions")));
    expect(menu.open?.items.find((item) => item.id === "export-m3u8")?.disabled).toBe(true);
  });

  it("leaves the pin and Delete outside the app", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    setup();
    await screen.findByText("Song 1");
    await fireEvent.click(screen.getByTitle(t("detail.moreActions")));
    expect(menu.open?.items.map((item) => item.id)).toEqual(["pin", "delete"]);
  });

  it("pins the playlist to the top of the sidebar, then unpins it", async () => {
    api.oxitidePlaylist.mockResolvedValue(page([entry(0)]));
    setup();
    await screen.findByText("Song 1");
    const more = screen.getByTitle(t("detail.moreActions"));
    await fireEvent.click(more);
    const pin = menu.open?.items.find((item) => item.id === "pin");
    expect(pin?.label).toBe(t("nav.own.pin"));
    pin?.run();
    expect(sidebarLayout().prefs.own.pinned).toContain(ID);
    menu.close(false);
    await fireEvent.click(more);
    const unpin = menu.open?.items.find((item) => item.id === "pin");
    expect(unpin?.label).toBe(t("nav.own.unpin"));
    expect(unpin?.icon).toBe("pin-off");
    unpin?.run();
    expect(sidebarLayout().prefs.own.pinned).not.toContain(ID);
  });
});
