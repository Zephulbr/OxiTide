import { getContext, setContext } from "svelte";
import { api, trackToQueueItem, type Track } from "./api";
import { copyText } from "./clipboard";
import { loadTracks } from "./collectionTracks";
import { errorMessage } from "./errors";
import type { Favorites } from "./favorites.svelte";
import { later } from "./later.svelte";
import type { MenuItem } from "./menu.svelte";
import { collectionCardMenuItems, type LaterToggle } from "./menus";
import type { CardRow } from "./cardRows";
import type { Nav } from "./nav.svelte";
import { playSource, type PlayFrom } from "./playSource.svelte";
import type { PlaylistActions } from "./playlists.svelte";
import { tidalDtoRef, tidalId, type AlbumRef, type ArtistRef } from "./refs";
import { trackRows } from "./rows";
import { shareUrl } from "./share";
import type { Toasts } from "./toasts.svelte";
import { trackFlags } from "./trackFlags.svelte";
import { t } from "./i18n.svelte";

/// What a collection card (album, playlist, mix) opens and plays. `title`
/// names it in the player bar's "From …" line.
export type CardTarget =
  | { kind: "album"; id: AlbumRef; title?: string }
  | { kind: "playlist"; id: string; title?: string }
  | { kind: "mix"; id: string; title?: string };

/// The play source a card's collection credits.
export function cardPlayFrom(target: CardTarget): PlayFrom {
  const name = target.title ?? "";
  if (target.kind === "album") return { kind: "album", name, route: { name: "album", id: target.id } };
  if (target.kind === "playlist") return { kind: "playlist", name, route: { name: "playlist", id: target.id } };
  return { kind: "mix", name, route: { name: "mix", id: target.id } };
}

export interface CardActions {
  play(target: CardTarget, shuffle?: boolean): Promise<void>;
  openArtist(ref: ArtistRef): void;
  menu(card: CardRow, target: CardTarget): MenuItem[];
}

export interface CardDeps {
  nav: Nav;
  toasts: Toasts;
  favorites: Favorites;
  playlistActions: PlaylistActions;
}

/// Card play/queue/menu behaviour, shared by every page through context so
/// cards stay self-contained (no per-view wiring).
export function createCardActions({ nav, toasts, favorites, playlistActions }: CardDeps): CardActions {

  /// The collection's playable tracks, or null after telling the user why not.
  async function playable(target: CardTarget): Promise<Track[] | null> {
    // Only TIDAL has a catalogue this build can read; another source's album
    // has no track list yet (M2).
    if (target.kind === "album" && tidalId(target.id) === null) {
      toasts.show("This source's albums can't be played yet.", { severity: "info" });
      return null;
    }
    try {
      const prepared = await trackFlags.filterPlayable(await loadTracks(target), 0);
      if (!prepared) {
        toasts.show(t("queue.dropHidden"), { severity: "info" });
        return null;
      }
      return prepared.items;
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
      return null;
    }
  }

  async function play(target: CardTarget, shuffle = false) {
    const tracks = await playable(target);
    if (!tracks) return;
    playSource.set(cardPlayFrom(target), tracks.map((t) => tidalDtoRef(t.id)));
    try {
      await api.playTracks(tracks.map(trackToQueueItem), 0, shuffle);
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    }
  }

  async function queue(target: CardTarget, title: string, next: boolean) {
    const tracks = await playable(target);
    if (!tracks) return;
    const items = tracks.map(trackToQueueItem);
    try {
      await (next ? api.queuePlayNext(items) : api.queueAdd(items));
      toasts.show(next ? t("table.onePlaysNext", { title }) : t("table.oneQueued", { title }));
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    }
  }

  async function addToPlaylist(target: CardTarget) {
    try {
      const tracks = await loadTracks(target);
      if (tracks.length > 0) playlistActions.openPicker(trackRows(tracks));
    } catch (e) {
      toasts.show(errorMessage(e), { severity: "error" });
    }
  }

  async function copyLink(target: CardTarget) {
    const url = shareTarget(target);
    if (url === null) return;
    const copied = await copyText(url);
    toasts.show(copied ? t("card.linkCopied") : t("card.linkCopyFailed"), {
      severity: copied ? "success" : "error",
    });
  }

  function openArtist(ref: ArtistRef) {
    nav.goto({ name: "artist", id: ref });
  }

  function menu(card: CardRow, target: CardTarget): MenuItem[] {
    const album = target.kind === "album" ? target.id : null;
    const albumId = album === null ? null : tidalId(album);
    return collectionCardMenuItems({
      play: () => void play(target),
      shuffle: () => void play(target, true),
      playNext: () => void queue(target, card.title, true),
      addToQueue: () => void queue(target, card.title, false),
      // Only TIDAL has a catalogue and a playlist write path: another
      // source's album offers neither until its source is wired (M2).
      addToPlaylist: album === null || albumId !== null ? () => void addToPlaylist(target) : undefined,
      favorite:
        album === null || albumId === null
          ? undefined
          : { active: favorites.hasAlbum(album), toggle: () => void favorites.toggleAlbum(album) },
      later: laterToggleFor(target),
      goToArtists: card.artists.map((artist) => ({
        name: artist.name,
        open: () => openArtist(artist.ref),
      })),
      copyLink: shareTarget(target) === null ? undefined : () => void copyLink(target),
    });
  }

  return { play, openArtist, menu };
}

/// The canonical TIDAL web link for a collection, or null when it has none
/// (another source's album has no TIDAL page). A TIDAL album's route id is a
/// ref, so the URL takes its numeric id.
function shareTarget(target: CardTarget): string | null {
  if (target.kind !== "album") return shareUrl(target.kind, target.id);
  const id = tidalId(target.id);
  return id === null ? null : shareUrl("album", id);
}

/// The Save for Later entry for a card: TIDAL's list keys its own ids, so an
/// album from another source has no entry (the item is left out).
function laterToggleFor(target: CardTarget): LaterToggle | undefined {
  if (target.kind === "album") {
    const id = tidalId(target.id);
    if (id === null) return undefined;
    return { active: later.has("album", id), toggle: () => void later.toggle("album", id) };
  }
  return { active: later.has(target.kind, target.id), toggle: () => void later.toggle(target.kind, target.id) };
}

const KEY = Symbol("card-actions");

/// Provided once per routed page; cards outside a provider keep the plain
/// single-click behaviour.
export function setCardActions(actions: CardActions) {
  setContext(KEY, actions);
}

export function getCardActions(): CardActions | undefined {
  return getContext<CardActions | undefined>(KEY);
}
