// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import type { OxitidePlaylist, Playlist } from "../api";
import { t } from "../i18n.svelte";
import type { PlaylistActions } from "../playlists.svelte";
import PlaylistPicker from "./PlaylistPicker.svelte";

const getUserPlaylists = vi.hoisted(() => vi.fn());
vi.mock("../api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api")>()),
  api: { getUserPlaylists },
}));

const own = vi.hoisted(() => ({ list: [] as unknown[], loaded: true }));
vi.mock("../oxitidePlaylists.svelte", () => ({ oxitidePlaylists: own }));

function mine(id: string, name: string, count: number): OxitidePlaylist {
  return { id: `oxitide:${id}`, name, description: "", created_at: 1, updated_at: 1, count, covers: [] };
}

function tidalPlaylist(uuid: string, title: string): Playlist {
  return { uuid, title, description: null, numberOfTracks: 3, duration: 0, image: null, owned: true };
}

/// The picker's actions with its list step open over `rows` (`ids` of them TIDAL tracks).
function listing(rows: number, ids: number[]): PlaylistActions {
  return {
    open: true,
    step: "list",
    busy: false,
    savingQueue: false,
    fromPicker: true,
    pendingRows: Array.from({ length: rows }, (_, i) => ({ track: `x:${i}` })),
    pendingTrackIds: ids,
    addToOxitide: vi.fn(async () => {}),
    addTo: vi.fn(async () => {}),
    openCreateOxitide: vi.fn(),
    startCreate: vi.fn(),
    close: vi.fn(),
  } as unknown as PlaylistActions;
}

beforeEach(() => {
  own.list = [mine("a", "Road trip", 4), mine("b", "Focus", 0)];
  getUserPlaylists.mockResolvedValue([tidalPlaylist("t1", "TIDAL mix")]);
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("PlaylistPicker: the list step", () => {
  it("lists OxiTide playlists first, then TIDAL's for a TIDAL track", async () => {
    render(PlaylistPicker, { actions: listing(1, [7]), onnavigate: vi.fn() });
    await waitFor(() => expect(screen.getByText("TIDAL mix")).toBeTruthy());

    const names = screen.getAllByRole("button").map((b) => b.textContent ?? "");
    const at = (text: string) => names.findIndex((name) => name.includes(text));
    expect(at("Road trip")).toBeGreaterThan(-1);
    expect(at("Road trip")).toBeLessThan(at("Focus"));
    expect(at("Focus")).toBeLessThan(at("TIDAL mix"));
    expect(screen.getByText(t("nav.oxitidePlaylists"))).toBeTruthy();
    expect(screen.getByText(t("picker.groupTidal"))).toBeTruthy();
    expect(screen.getByRole("button", { name: t("picker.newTidalPlaylist") })).toBeTruthy();
  });

  it("adds to an OxiTide playlist from its row", async () => {
    const actions = listing(1, [7]);
    render(PlaylistPicker, { actions, onnavigate: vi.fn() });
    await fireEvent.click(screen.getByRole("button", { name: /Road trip/ }));
    expect(actions.addToOxitide).toHaveBeenCalledWith({ id: "oxitide:a", name: "Road trip" });
  });

  it("adds to a TIDAL playlist from its row", async () => {
    const actions = listing(1, [7]);
    render(PlaylistPicker, { actions, onnavigate: vi.fn() });
    await fireEvent.click(await screen.findByRole("button", { name: /TIDAL mix/ }));
    expect(actions.addTo).toHaveBeenCalledWith(expect.objectContaining({ uuid: "t1" }));
  });

  it("offers no TIDAL playlist for a local track, and says why", async () => {
    render(PlaylistPicker, { actions: listing(1, []), onnavigate: vi.fn() });
    expect(screen.getByRole("button", { name: /Road trip/ })).toBeTruthy();
    expect(screen.queryByText(t("picker.groupTidal"))).toBeNull();
    expect(screen.getByText(t("picker.notTidalTrack"))).toBeTruthy();
    expect(getUserPlaylists).not.toHaveBeenCalled();
  });

  it("says how many tracks TIDAL's playlists leave out when the rows are mixed", async () => {
    render(PlaylistPicker, { actions: listing(3, [7]), onnavigate: vi.fn() });
    await screen.findByText("TIDAL mix");
    expect(screen.getByText(t("picker.tidalLeftOut", { count: 2 }))).toBeTruthy();
  });

  it("keeps OxiTide's playlists when TIDAL's list fails", async () => {
    getUserPlaylists.mockRejectedValue("offline");
    render(PlaylistPicker, { actions: listing(1, [7]), onnavigate: vi.fn() });
    await screen.findByText("offline");
    expect(screen.getByRole("button", { name: /Road trip/ })).toBeTruthy();
  });

  it("starts a new OxiTide playlist with the pending rows", async () => {
    const actions = listing(2, [7]);
    render(PlaylistPicker, { actions, onnavigate: vi.fn() });
    await fireEvent.click(screen.getByRole("button", { name: t("picker.newPlaylist") }));
    expect(actions.openCreateOxitide).toHaveBeenCalledWith(actions.pendingRows);
  });

  it("says when there is no OxiTide playlist yet", () => {
    own.list = [];
    render(PlaylistPicker, { actions: listing(1, []), onnavigate: vi.fn() });
    expect(screen.getByText(t("picker.noOxitidePlaylists"))).toBeTruthy();
  });
});

describe("PlaylistPicker: the OxiTide create step", () => {
  function creating(savingQueue: boolean, rows: number): PlaylistActions {
    return {
      open: true,
      step: "create-oxitide",
      busy: false,
      savingQueue,
      fromPicker: rows > 0,
      pendingRows: Array.from({ length: rows }, (_, i) => ({ track: `x:${i}` })),
      pendingTrackIds: [],
      createOxitide: vi.fn(async () => mine("n", "Fresh", rows)),
      close: vi.fn(),
    } as unknown as PlaylistActions;
  }

  it("creates the playlist from a name and a description and opens it", async () => {
    const actions = creating(false, 2);
    const onnavigate = vi.fn();
    render(PlaylistPicker, { actions, onnavigate });
    expect(screen.getByText(t("picker.createWith", { count: 2 }))).toBeTruthy();

    const save = screen.getByRole("button", { name: t("common.save") }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    await fireEvent.input(screen.getByLabelText(t("picker.titleLabel")), { target: { value: "  Fresh  " } });
    await fireEvent.input(screen.getByLabelText(t("picker.descriptionLabel")), { target: { value: "Notes" } });
    await fireEvent.click(save);

    await waitFor(() => expect(actions.createOxitide).toHaveBeenCalledWith("Fresh", "Notes"));
    await waitFor(() => expect(onnavigate).toHaveBeenCalledWith("oxitide:n"));
  });

  it("does not navigate for an empty new playlist made from the sidebar", async () => {
    const actions = creating(false, 0);
    const onnavigate = vi.fn();
    render(PlaylistPicker, { actions, onnavigate });
    await fireEvent.input(screen.getByLabelText(t("picker.titleLabel")), { target: { value: "Empty" } });
    await fireEvent.click(screen.getByRole("button", { name: t("common.save") }));
    await waitFor(() => expect(actions.createOxitide).toHaveBeenCalledWith("Empty", ""));
    expect(onnavigate).not.toHaveBeenCalled();
  });

  it("starts the name field with a suggested name (a mix saved as a playlist), which stays editable", async () => {
    const actions = { ...creating(false, 3), initialName: "Jazz mix" } as unknown as PlaylistActions;
    render(PlaylistPicker, { actions, onnavigate: vi.fn() });
    const field = screen.getByLabelText(t("picker.titleLabel")) as HTMLInputElement;
    await waitFor(() => expect(field.value).toBe("Jazz mix"));
    await fireEvent.input(field, { target: { value: "Jazz, my way" } });
    await fireEvent.click(screen.getByRole("button", { name: t("common.save") }));
    await waitFor(() => expect(actions.createOxitide).toHaveBeenCalledWith("Jazz, my way", ""));
  });

  it("names the dialog for the saved queue", () => {
    render(PlaylistPicker, { actions: creating(true, 5), onnavigate: vi.fn() });
    expect(screen.getByText(t("picker.saveQueueTitle"))).toBeTruthy();
  });
});
