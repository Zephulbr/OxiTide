// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { DeletedPlaylist } from "../lib/api";
import { menu } from "../lib/menu.svelte";
import { parseRoute } from "../lib/nav.svelte";
import type { PlaylistRef } from "../lib/refs";
import type { Toasts } from "../lib/toasts.svelte";

const mocks = vi.hoisted(() => ({
  api: {
    oxitidePlaylistsDeleted: vi.fn(),
    oxitidePlaylistUndelete: vi.fn(),
    oxitidePlaylistDeleteForGood: vi.fn(),
  },
}));
vi.mock("../lib/api", async (original) => ({ ...(await original<object>()), api: mocks.api }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

import { createDeletedPlaylists } from "../lib/deletedPlaylists.svelte";
import DeletedPlaylists from "./DeletedPlaylists.svelte";

const trip: DeletedPlaylist = {
  id: "oxitide:a" as PlaylistRef,
  name: "Road trip",
  count: 5,
  covers: [],
  deleted_at: new Date(2020, 11, 16).getTime(),
  until: new Date(2021, 0, 15).getTime(),
};
const toasts = { show: vi.fn() } as unknown as Toasts;

afterEach(() => {
  menu.close(false);
  cleanup();
  vi.clearAllMocks();
});

describe("Recently deleted", () => {
  it("lists what was deleted and brings it back", async () => {
    mocks.api.oxitidePlaylistsDeleted.mockResolvedValue([trip]);
    mocks.api.oxitidePlaylistUndelete.mockResolvedValue({});
    render(DeletedPlaylists, { toasts });
    expect(await screen.findByText("5 tracks · deleted Dec 16, 2020 · until Jan 15, 2021")).toBeTruthy();
    mocks.api.oxitidePlaylistsDeleted.mockResolvedValue([]);
    await fireEvent.click(screen.getByRole("button", { name: "Bring back" }));
    expect(mocks.api.oxitidePlaylistUndelete).toHaveBeenCalledWith("oxitide:a");
    expect(await screen.findByText("There are no deleted playlists.")).toBeTruthy();
    expect(toasts.show).toHaveBeenCalledWith("Road trip is back.", { severity: "success" });
  });

  it("asks before it deletes one for good", async () => {
    mocks.api.oxitidePlaylistsDeleted.mockResolvedValue([trip]);
    mocks.api.oxitidePlaylistDeleteForGood.mockResolvedValue(undefined);
    render(DeletedPlaylists, { toasts });
    const more = await screen.findByRole("button", { name: "More for Road trip" });
    await fireEvent.click(more);
    expect(menu.open?.opener).toBe(more);
    menu.open?.items[0].run();
    const dialog = within(await screen.findByRole("dialog", { name: "Delete Road trip for good?" }));
    expect(mocks.api.oxitidePlaylistDeleteForGood).not.toHaveBeenCalled();
    await fireEvent.click(dialog.getByRole("button", { name: "Delete now" }));
    await waitFor(() => expect(mocks.api.oxitidePlaylistDeleteForGood).toHaveBeenCalledWith("oxitide:a"));
  });

  it("follows the playlists' change event, and keeps its list when a read fails", async () => {
    let changed = () => {};
    const load = vi.fn().mockResolvedValue([trip]);
    const store = createDeletedPlaylists({
      load,
      listen: async (handler) => {
        changed = handler;
        return () => {};
      },
    });
    store.start();
    store.start();
    await waitFor(() => expect(store.list).toHaveLength(1));
    expect(load).toHaveBeenCalledTimes(1);
    load.mockRejectedValue("closed");
    changed();
    await waitFor(() => expect(store.error).toMatch(/closed/));
    expect(store.list).toHaveLength(1);
  });

  it("is a page of its own that a restart comes back to", () => {
    expect(parseRoute({ name: "deleted-playlists" })).toEqual({ name: "deleted-playlists" });
  });
});
