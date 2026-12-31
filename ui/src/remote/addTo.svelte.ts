import type { OxitidePlaylist, Playlist } from "../lib/api";
import { tidalId } from "../lib/refs";
import type { RemoteActions, SheetItem } from "./actions.svelte";
import { toQueueItem, type RowTrack } from "./convert";
import { t } from "./i18n.svelte";

/// *Add to playlist* for both kinds (RM2-D26): OxiTide's playlists take a song from anywhere, TIDAL's only TIDAL's own.
export class AddTo {
  /// The TIDAL playlists that are yours. They take a while to come, so they are asked for once.
  private tidal = $state.raw<Playlist[] | null>(null);

  constructor(private readonly actions: RemoteActions) {}

  async open(rows: RowTrack[]) {
    const { actions } = this;
    const ids = rows.flatMap((row) => tidalId(row.trackId) ?? []);
    const onTidal = ids.length > 0 && actions.sources.tidal;
    // A PC that cannot read its own playlists still has TIDAL's.
    const own = await actions.api.oxitidePlaylists().catch((): OxitidePlaylist[] => []);
    const items = () => [
      ...own.map((playlist, i) => this.item(playlist.name, i === 0 && t("picker.oxitide"), () => this.keep(playlist, rows))),
      ...(onTidal ? this.tidalItems(ids, rows.length - ids.length) : []),
    ];
    const sheet = {
      title: t("menu.addToPlaylistTitle"),
      subtitle: rows.length === 1 ? rows[0].title : t("common.trackCount", { count: rows.length }),
      get items() {
        return items();
      },
    };
    if (items().length > 0) actions.sheet = sheet;
    if (onTidal && !this.tidal) {
      try {
        this.tidal = (await actions.api.getUserPlaylists()).filter((playlist) => playlist.owned);
      } catch (e) {
        if (actions.sheet === sheet) actions.sheet = null;
        return actions.fail(e);
      }
    }
    if (items().length > 0) return;
    if (actions.sheet === sheet) actions.sheet = null;
    actions.notify(t("toast.noPlaylists"));
  }

  private item(label: string, group: string | false, run: () => Promise<void>): SheetItem {
    return { label, group: group || undefined, icon: "plus", run };
  }

  private tidalItems(ids: number[], leftOut: number): SheetItem[] {
    const group = t("picker.tidal");
    if (!this.tidal) return [{ group, label: t("common.loading"), icon: null, disabled: true, run: () => {} }];
    return this.tidal.map((playlist, i) =>
      this.item(playlist.title, i === 0 && group, async () => {
        const { api } = this.actions;
        const to = { playlist: playlist.title };
        // A song that is in it already is left out by the PC.
        await this.say(api.addPlaylistTracks(playlist.uuid, ids), () =>
          leftOut > 0 ? t("toast.addedSome", { ...to, count: leftOut }) : t("toast.addedTo", to),
        );
      }),
    );
  }

  private async keep(playlist: OxitidePlaylist, rows: RowTrack[]) {
    const adding = this.actions.api.oxitidePlaylistAdd(playlist.id, rows.map(toQueueItem));
    await this.say(adding, () => t("toast.addedTo", { playlist: playlist.name }));
    this.actions.playlistsRev += 1;
  }

  private async say(adding: Promise<unknown>, done: () => string) {
    try {
      await adding;
      this.actions.notify(done());
    } catch (e) {
      this.actions.fail(e);
    }
  }
}
