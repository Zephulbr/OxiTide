import type { CollectionFolder, Playlist } from "./api";
import type { Favorites } from "./favorites.svelte";
import type { MenuItem } from "./menu.svelte";
import type { TrackRow } from "./rows";
import { t } from "./i18n.svelte";

/// "Show in folder" for a local track: what the item runs, and why it is off (`null` while it
/// is on). The reason is shown under the label.
export interface ShowInFolderAction {
  run(): void;
  unavailable: string | null;
}

function showInFolderItem(action: ShowInFolderAction): MenuItem {
  return {
    id: "show-in-folder",
    label: t("menu.showInFolder"),
    icon: "folder",
    disabled: action.unavailable !== null,
    detail: action.unavailable ?? undefined,
    run: () => action.run(),
  };
}

/// "Edit tags…" for a local track (V2-D39): opens the tag editor.
function editTagsItem(run: () => void): MenuItem {
  return { id: "edit-tags", label: t("menu.editTags"), icon: "pencil", run: () => run() };
}

/// *Similar vibe* for a local track (V2-D15): opens the mix seeded by it, where radio sits for
/// a TIDAL track. Never disabled: the page itself says why a mix is empty.
function similarVibeItem(run: () => void): MenuItem {
  return { id: "similar-vibe", label: t("menu.similarVibe"), icon: "sparkles", run: () => run() };
}

export interface TrackMenuContext {
  track: TrackRow;
  index: number;
  favorites: Favorites;
  play(): void | Promise<void>;
  /// Opens the track's radio page (a table without navigation plays it). Absent
  /// where the track has no radio: another source's track.
  startRadio?: () => void;
  /// Opens the *Similar vibe* mix seeded by the track; a local track only.
  similarVibe?: () => void;
  /// Inserts the track right after the playing one.
  playNext(): void;
  addToQueue(): void;
  /// Absent where the row cannot join a playlist (another source's track).
  addToPlaylist?: () => void;
  copyTitle(): void;
  /// Opens the track info modal. Absent where no source can answer for the track.
  trackInfo?: () => void;
  /// Reveals a local track's file; absent for other sources' tracks.
  showInFolder?: ShowInFolderAction;
  /// Opens the tag editor (V2-D39); absent for other sources' tracks.
  editTags?: () => void;
  /// Opens the track's album; absent when it has none or it is the current
  /// page (name-links spec NL-D6).
  goToAlbum?: () => void;
  /// Artists to offer "Go to" entries for, already filtered (`menuArtists`).
  goToArtists?: { name: string; open(): void }[];
  /// True when the active content filters hide this track.
  blocked?: boolean;
  /// Save for Later state; absent where the surface does not offer it.
  later?: LaterToggle;
  playlist?: {
    onRemove(index: number): void;
    busy: boolean;
    disabled: boolean;
  };
}

/// Track row items, grouped playback / library / utility with the playlist
/// Remove last. The playlist block is present only while the list is editable
/// (reordering is drag-and-drop only).
export function trackMenuItems(ctx: TrackMenuContext): MenuItem[] {
  const playbackBlocked = ctx.blocked === true;
  const trackRef = ctx.track.track;
  const favorited = ctx.favorites.hasTrack(trackRef);
  const startRadio = ctx.startRadio;
  const trackInfo = ctx.trackInfo;
  const items: MenuItem[] = [
    {
      id: "play",
      label: t("menu.play"),
      icon: "play",
      disabled: playbackBlocked,
      run: () => void ctx.play(),
    },
  ];
  if (startRadio) {
    items.push({
      id: "radio",
      label: t("menu.trackRadio"),
      icon: "radio",
      disabled: playbackBlocked,
      run: () => startRadio(),
    });
  }
  if (ctx.similarVibe) items.push(similarVibeItem(ctx.similarVibe));
  items.push(
    {
      id: "play-next",
      label: t("menu.playNext"),
      icon: "skip-forward",
      disabled: playbackBlocked,
      run: () => ctx.playNext(),
    },
    {
      id: "add-queue",
      label: t("menu.addToQueue"),
      icon: "plus",
      disabled: playbackBlocked,
      run: () => ctx.addToQueue(),
    },
  );
  const addToPlaylist = ctx.addToPlaylist;
  if (addToPlaylist) {
    items.push({
      id: "add-playlist",
      label: t("menu.addToPlaylist"),
      icon: "list-plus",
      divider: true,
      run: () => addToPlaylist(),
    });
  }
  items.push(
    {
      id: "favorite",
      label: favorited ? t("menu.unfavorite") : t("menu.favorite"),
      icon: favorited ? "heart-crack" : "heart",
      run: () => void ctx.favorites.toggleTrack(trackRef),
    },
    ...laterItems(ctx.later),
    ...goToItems(ctx),
    {
      id: "copy-title",
      label: t("menu.copyTitle"),
      icon: "copy",
      divider: true,
      run: () => ctx.copyTitle(),
    },
  );
  if (trackInfo) {
    items.push({ id: "track-info", label: t("menu.trackInfo"), icon: "info", run: () => trackInfo() });
  }
  if (ctx.showInFolder) items.push(showInFolderItem(ctx.showInFolder));
  if (ctx.editTags) items.push(editTagsItem(ctx.editTags));
  const playlist = ctx.playlist;
  if (playlist && !playlist.busy && !playlist.disabled) {
    items.push({
      id: "remove",
      label: t("menu.remove"),
      icon: "trash-2",
      danger: true,
      divider: true,
      run: () => playlist.onRemove(ctx.index),
    });
  }
  return items;
}

/// A track table's multi-row selection (right-click inside a selection of
/// two or more). Remove is present only while the playlist is editable.
export function selectionMenuItems(ctx: {
  count: number;
  playNext(): void;
  addToQueue(): void;
  /// Absent where the table has no playlist picker.
  addToPlaylist?: () => void;
  /// Opens the tag editor for the selection; absent unless every row is a local track.
  editTags?: () => void;
  remove?: () => void;
}): MenuItem[] {
  const n = ctx.count;
  const items: MenuItem[] = [
    { id: "play-next", label: t("menu.selection.playNext", { count: n }), icon: "skip-forward", run: () => ctx.playNext() },
    { id: "add-queue", label: t("menu.selection.addToQueue", { count: n }), icon: "plus", run: () => ctx.addToQueue() },
  ];
  const addToPlaylist = ctx.addToPlaylist;
  if (addToPlaylist) {
    items.push({
      id: "add-playlist",
      label: t("menu.selection.addToPlaylist", { count: n }),
      icon: "list-plus",
      divider: true,
      run: () => addToPlaylist(),
    });
  }
  const editTags = ctx.editTags;
  if (editTags) {
    items.push({
      id: "edit-tags",
      label: t("menu.editTags"),
      icon: "pencil",
      divider: true,
      run: () => editTags(),
    });
  }
  const remove = ctx.remove;
  if (remove) {
    items.push({
      id: "remove",
      label: t("menu.selection.remove", { count: n }),
      icon: "trash-2",
      danger: true,
      divider: true,
      run: () => remove(),
    });
  }
  return items;
}

interface GoToTargets {
  goToAlbum?: () => void;
  goToArtists?: { name: string; open(): void }[];
}

/// Whether the item is in Save for Later, and the toggle.
export interface LaterToggle {
  active: boolean;
  toggle(): void;
}

/// The Save for Later entry, labelled by state (spec SL-D4); none when the
/// surface has no toggle.
export function laterItems(later: LaterToggle | undefined): MenuItem[] {
  if (!later) return [];
  return [
    {
      id: "later",
      label: later.active ? t("menu.laterRemove") : t("menu.laterAdd"),
      icon: later.active ? "bookmark-minus" : "bookmark",
      run: () => later.toggle(),
    },
  ];
}

/// The navigation group: album, then one "Go to artist" or a "Go to {name}"
/// per artist when there are several.
function goToItems(ctx: GoToTargets): MenuItem[] {
  const items: MenuItem[] = [];
  const goToAlbum = ctx.goToAlbum;
  if (goToAlbum) items.push({ id: "go-album", label: t("menu.goToAlbum"), icon: "disc-3", run: () => goToAlbum() });
  const artists = ctx.goToArtists ?? [];
  artists.forEach((artist, i) => {
    items.push({
      id: artists.length === 1 ? "go-artist" : `go-artist-${i}`,
      label: artists.length === 1 ? t("menu.goToArtist") : t("menu.goToNamed", { name: artist.name }),
      icon: "user",
      run: () => artist.open(),
    });
  });
  if (items.length > 0) items[0].divider = true;
  return items;
}

/// The player bar's playing track (right-click its title, artist or "From"
/// line): what a track row offers, minus playing it again or queueing it.
export function nowPlayingMenuItems(ctx: GoToTargets & {
  favorited: boolean;
  /// Absent when only TIDAL's favorites list exists and the track is not TIDAL.
  toggleFavorite?: () => void;
  /// Opens the track's radio page.
  startRadio?: () => void;
  /// Opens the *Similar vibe* mix seeded by the track; a local track only.
  similarVibe?: () => void;
  /// Absent where the bar has no playlist picker.
  addToPlaylist?: () => void;
  later?: LaterToggle;
  copyTitle(): void;
  /// Absent when no source can answer for the track.
  trackInfo?: () => void;
  /// Reveals a local track's file; absent for other sources' tracks.
  showInFolder?: ShowInFolderAction;
  /// Opens the tag editor; absent for other sources' tracks.
  editTags?: () => void;
}): MenuItem[] {
  const items: MenuItem[] = [];
  const startRadio = ctx.startRadio;
  if (startRadio) items.push({ id: "radio", label: t("menu.trackRadio"), icon: "radio", run: () => startRadio() });
  if (ctx.similarVibe) items.push(similarVibeItem(ctx.similarVibe));
  const addToPlaylist = ctx.addToPlaylist;
  if (addToPlaylist) {
    items.push({ id: "add-playlist", label: t("menu.addToPlaylist"), icon: "list-plus", run: () => addToPlaylist() });
  }
  const toggleFavorite = ctx.toggleFavorite;
  if (toggleFavorite) {
    items.push({
      id: "favorite",
      label: ctx.favorited ? t("menu.unfavorite") : t("menu.favorite"),
      icon: ctx.favorited ? "heart-crack" : "heart",
      divider: items.length > 0,
      run: () => toggleFavorite(),
    });
  }
  items.push(...laterItems(ctx.later), ...goToItems(ctx), {
    id: "copy-title",
    label: t("menu.copyTitle"),
    icon: "copy",
    divider: true,
    run: () => ctx.copyTitle(),
  });
  const trackInfo = ctx.trackInfo;
  if (trackInfo) items.push({ id: "track-info", label: t("menu.trackInfo"), icon: "info", run: () => trackInfo() });
  if (ctx.showInFolder) items.push(showInFolderItem(ctx.showInFolder));
  if (ctx.editTags) items.push(editTagsItem(ctx.editTags));
  return items;
}

/// Queue rows: playback, then the library group a track row has, the "Go to"
/// group (the keyboard path to the row's nested name links, name-links spec
/// NL-D10), and Remove last. Radio, the playlist picker and Favorite are
/// present only where the rail has what they need.
export function queueMenuItems(ctx: GoToTargets & {
  index: number;
  playNow(): void;
  /// Opens the track's radio page; absent where the rail cannot navigate.
  startRadio?: () => void;
  /// Opens the *Similar vibe* mix seeded by the track; a local track where the surface can
  /// navigate.
  similarVibe?: () => void;
  /// Move the row to right after the current track; absent when it is the
  /// current or already the next track.
  playNext?: () => void;
  /// Absent where the rail has no playlist picker.
  addToPlaylist?: () => void;
  favorite?: { active: boolean; toggle(): void };
  later?: LaterToggle;
  copyTitle(): void;
  remove(): void;
}): MenuItem[] {
  const items: MenuItem[] = [
    { id: "play-now", label: t("menu.playNow"), icon: "play", run: () => ctx.playNow() },
  ];
  const startRadio = ctx.startRadio;
  if (startRadio) items.push({ id: "radio", label: t("menu.trackRadio"), icon: "radio", run: () => startRadio() });
  if (ctx.similarVibe) items.push(similarVibeItem(ctx.similarVibe));
  const playNext = ctx.playNext;
  if (playNext) {
    items.push({ id: "play-next", label: t("menu.playNext"), icon: "skip-forward", run: () => playNext() });
  }
  const library: MenuItem[] = [];
  const addToPlaylist = ctx.addToPlaylist;
  if (addToPlaylist) {
    library.push({ id: "add-playlist", label: t("menu.addToPlaylist"), icon: "list-plus", run: () => addToPlaylist() });
  }
  const favorite = ctx.favorite;
  if (favorite) {
    library.push({
      id: "favorite",
      label: favorite.active ? t("menu.unfavorite") : t("menu.favorite"),
      icon: favorite.active ? "heart-crack" : "heart",
      run: () => favorite.toggle(),
    });
  }
  library.push(...laterItems(ctx.later));
  if (library.length > 0) library[0].divider = true;
  items.push(...library, ...goToItems(ctx));
  items.push(
    { id: "copy-title", label: t("menu.copyTitle"), icon: "copy", divider: true, run: () => ctx.copyTitle() },
    { id: "remove", label: t("menu.remove"), icon: "trash-2", danger: true, divider: true, run: () => ctx.remove() },
  );
  return items;
}

/// Album / playlist / mix cards: playback, then library, the artists, and
/// the link. Favorite is present for albums only (playlists and mixes have no
/// favorite toggle here).
export function collectionCardMenuItems(ctx: GoToTargets & {
  play(): void;
  shuffle(): void;
  playNext(): void;
  addToQueue(): void;
  /// Absent when the collection has no catalogue this build can read (another
  /// source's album until M2).
  addToPlaylist?: () => void;
  favorite?: { active: boolean; toggle(): void };
  later?: LaterToggle;
  /// Absent when the collection has no TIDAL web link (another source's album).
  copyLink?: () => void;
}): MenuItem[] {
  const items: MenuItem[] = [
    { id: "play", label: t("menu.play"), icon: "play", run: () => ctx.play() },
    { id: "shuffle", label: t("menu.shuffle"), icon: "shuffle", run: () => ctx.shuffle() },
    { id: "play-next", label: t("menu.playNext"), icon: "skip-forward", run: () => ctx.playNext() },
    { id: "add-queue", label: t("menu.addToQueue"), icon: "plus", run: () => ctx.addToQueue() },
  ];
  const addToPlaylist = ctx.addToPlaylist;
  if (addToPlaylist) {
    items.push({
      id: "add-playlist",
      label: t("menu.addToPlaylist"),
      icon: "list-plus",
      divider: true,
      run: () => addToPlaylist(),
    });
  }
  const favorite = ctx.favorite;
  if (favorite) {
    items.push({
      id: "favorite",
      label: favorite.active ? t("menu.unfavorite") : t("menu.favorite"),
      icon: favorite.active ? "heart-crack" : "heart",
      run: () => favorite.toggle(),
    });
  }
  items.push(...laterItems(ctx.later), ...goToItems(ctx));
  const copyLink = ctx.copyLink;
  if (copyLink) {
    items.push({ id: "copy-link", label: t("menu.copyLink"), icon: "link", divider: true, run: () => copyLink() });
  }
  return items;
}

/// History rows: play plus the "Go to" group, the keyboard path to the row's
/// nested name links (name-links spec NL-D10). `play` is absent where the row
/// cannot be played yet (a stats row from another source has no duration).
export function historyMenuItems(
  ctx: GoToTargets & { play?: () => void; similarVibe?: () => void },
): MenuItem[] {
  const play = ctx.play;
  const items: MenuItem[] = play
    ? [{ id: "play", label: t("menu.play"), icon: "play", run: () => play() }]
    : [];
  if (ctx.similarVibe) items.push(similarVibeItem(ctx.similarVibe));
  return [...items, ...goToItems(ctx)];
}

export function libraryPlaylistMenuItems(ctx: {
  playlist: Playlist;
  editable: boolean;
  open(): void;
  rename(): void;
  remove(): void;
}): MenuItem[] {
  const items: MenuItem[] = [
    { id: "open", label: t("menu.open"), icon: "external-link", run: () => ctx.open() },
  ];
  if (ctx.editable) {
    items.push(
      { id: "rename", label: t("menu.rename"), icon: "pencil", run: () => ctx.rename() },
      { id: "delete", label: t("menu.delete"), icon: "trash-2", danger: true, divider: true, run: () => ctx.remove() },
    );
  }
  return items;
}

export function collectionFolderMenuItems(ctx: {
  folder: CollectionFolder;
  open(): void;
  rename(): void;
  remove(): void;
}): MenuItem[] {
  return [
    { id: "open", label: t("menu.open"), icon: "external-link", run: () => ctx.open() },
    // Name and the (local) description edit together.
    { id: "rename", label: t("menu.editFolder"), icon: "pencil", run: () => ctx.rename() },
    { id: "remove", label: t("menu.remove"), icon: "trash-2", danger: true, divider: true, run: () => ctx.remove() },
  ];
}

export function collectionPlaylistMenuItems(ctx: {
  playlist: Playlist;
  open(): void;
  rename(): void;
  remove(): void;
  move(): void;
  later?: LaterToggle;
  /// Opens the Collaborators dialog; offered on owned playlists only (CO-D1).
  collaborators?: () => void;
}): MenuItem[] {
  const items: MenuItem[] = [
    { id: "open", label: t("menu.open"), icon: "external-link", run: () => ctx.open() },
    { id: "move", label: t("menu.moveToFolder"), icon: "folder", run: () => ctx.move() },
    ...laterItems(ctx.later),
  ];
  const collaborators = ctx.collaborators;
  if (ctx.playlist.owned && collaborators) {
    items.push({ id: "collaborators", label: t("menu.collaborators"), icon: "users", run: () => collaborators() });
  }
  if (ctx.playlist.owned) {
    items.push(
      { id: "rename", label: t("menu.rename"), icon: "pencil", run: () => ctx.rename() },
      { id: "delete", label: t("menu.delete"), icon: "trash-2", danger: true, divider: true, run: () => ctx.remove() },
    );
  } else {
    items.push({
      id: "remove",
      label: t("menu.removeFromCollection"),
      icon: "trash-2",
      danger: true,
      divider: true,
      run: () => ctx.remove(),
    });
  }
  return items;
}
