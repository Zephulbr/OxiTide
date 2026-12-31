import { SvelteSet } from "svelte/reactivity";
import type { FavoriteChange, FavoriteRefs, FavoriteTarget } from "../lib/api";
import { LOCAL_SOURCE, refSource, tidalDtoRef, tidalId, type Ref } from "../lib/refs";
import type { RemoteApi } from "./api";
import type { Source, Sources } from "./sources.svelte";

type Kind = FavoriteTarget["kind"];

/// What is hearted, on TIDAL and in the PC's own files, by ref (RM2-D26).
export class Hearts {
  readonly tracks = new SvelteSet<Ref>();
  readonly albums = new SvelteSet<Ref>();
  readonly artists = new SvelteSet<Ref>();
  private readonly read = new Set<Source>();
  /// Counts what changed, here or on the PC. An answer that was asked for before that is out of date.
  private changes = 0;

  constructor(
    private readonly api: RemoteApi,
    private readonly sources: Pick<Sources, "tidal" | "local">,
  ) {}

  of(kind: Kind): SvelteSet<Ref> {
    return kind === "album" ? this.albums : kind === "artist" ? this.artists : this.tracks;
  }

  /// Reads every source there is, once. In an effect it reads another one when it comes.
  async ensure() {
    const { tidal, local } = this.sources;
    await Promise.all([
      tidal &&
        this.ask("tidal", async () => {
          const ids = await this.api.getFavoriteIds();
          return {
            tracks: ids.tracks.map(tidalDtoRef),
            albums: ids.albums.map(tidalDtoRef),
            artists: ids.artists.map(tidalDtoRef),
          };
        }),
      local && this.ask("local", () => this.api.getFavoriteRefs(LOCAL_SOURCE)),
    ]);
  }

  /// The phone did not hear of anything for a while: what was read is read again.
  async again() {
    if (this.read.size === 0) return;
    this.read.clear();
    await this.ensure();
  }

  private async ask(source: Source, load: () => Promise<FavoriteRefs>) {
    if (this.read.has(source)) return;
    this.read.add(source);
    try {
      let before: number;
      let refs: FavoriteRefs;
      do {
        before = this.changes;
        refs = await load();
      } while (before !== this.changes);
      this.take(source, this.tracks, refs.tracks);
      this.take(source, this.albums, refs.albums);
      this.take(source, this.artists, refs.artists);
    } catch {
      this.read.delete(source);
    }
  }

  private take(source: Source, set: SvelteSet<Ref>, refs: readonly Ref[]) {
    const now = new Set(refs);
    for (const ref of [...set]) if (refSource(ref) === source && !now.has(ref)) set.delete(ref);
    for (const ref of now) set.add(ref);
  }

  private show({ kind, ref }: FavoriteTarget, favorite: boolean) {
    this.changes += 1;
    const set = this.of(kind);
    if (favorite) set.add(ref);
    else set.delete(ref);
  }

  /// A heart changed elsewhere: on the PC, on another phone, or here, told back.
  heard({ kind, id, favorite }: FavoriteChange) {
    this.show({ kind, ref: id }, favorite);
  }

  /// Turns it over at once, and back again when the PC could not. Answers what it is now.
  async toggle(target: FavoriteTarget): Promise<boolean> {
    const favorite = !this.of(target.kind).has(target.ref);
    this.show(target, favorite);
    try {
      await this.write(target, favorite);
    } catch (e) {
      this.show(target, !favorite);
      throw e;
    }
    return favorite;
  }

  /// TIDAL's hearts have commands of their own, as on the PC's page.
  private write(target: FavoriteTarget, favorite: boolean): Promise<void> {
    const id = tidalId(target.ref);
    if (id === null) return this.api.setFavorite(target, favorite);
    if (target.kind === "album") return this.api.setFavoriteAlbum(id, favorite);
    if (target.kind === "artist") return this.api.setFavoriteArtist(id, favorite);
    return this.api.setFavoriteTrack(id, favorite);
  }
}
