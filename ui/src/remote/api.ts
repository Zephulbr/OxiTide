import type {
  Album,
  AlbumDetail,
  AlbumQuery,
  AlbumSummary,
  Artist,
  ArtistDetail,
  ArtistQuery,
  ArtistSummary,
  CoverPalette,
  ArtistDiscography,
  CollectionEntry,
  FavoriteIds,
  FavoriteRefs,
  FavoriteTarget,
  HistoryPage,
  LocalMixPage,
  LocalMixShelf,
  LocalSoundMixes,
  LyricsDto,
  Mix,
  MixDetail,
  OxitidePlaylist,
  OxitidePlaylistDetail,
  Page,
  PageSection,
  PageTrackInput,
  Paged,
  Playlist,
  QueueItem,
  RemoteCastDevice,
  RemoteOutput,
  RemoteQueuePage,
  RemoteState,
  RepeatMode,
  SearchHits,
  SearchResults,
  SleepTimerDto,
  SourceInfo,
  Track,
  TrackPage,
  TrackQuery,
  TrackSummary,
} from "../lib/api";
import type { AlbumRef, ArtRef, ArtistRef, PlaylistRef, TrackRef } from "../lib/refs";
import type { Call } from "./rpc";

/// Typed wrappers over the remote allowlist (`remote/rpc.rs`). Params are
/// camelCase like `invoke`.
export function remoteApi(call: Call) {
  return {
    getState: () => call<RemoteState>("get_remote_state"),
    playPause: () => call<void>("play_pause"),
    next: () => call<void>("next"),
    prev: () => call<void>("prev"),
    seek: (positionMs: number) => call<void>("seek", { positionMs: Math.round(positionMs) }),
    setVolume: (volume: number) => call<void>("set_volume", { volume }),
    setShuffle: (enabled: boolean) => call<void>("set_shuffle", { enabled }),
    setRepeat: (mode: RepeatMode) => call<void>("set_repeat", { mode }),
    fadeAndPause: (durationMs: number) => call<void>("fade_and_pause", { durationMs }),
    retry: () => call<void>("retry"),
    /// The PC's one sleep timer: minutes, the end of the track, or neither to turn it off. `RemoteState.sleep` says
    /// what it does.
    setSleepTimer: (request: { minutes?: number; endOfTrack?: boolean }) =>
      call<SleepTimerDto>("set_sleep_timer", request),
    /// What the PC can play on, the one in use included (RM2-D27).
    outputs: () => call<RemoteOutput[]>("remote_outputs"),
    /// Refused as `louder` when it would play louder than now and `fullVolume` does not say that this was asked.
    setOutput: (id: string, fullVolume: boolean) => call<void>("remote_set_output", { id, fullVolume }),
    /// TIDAL Connect (TC-D12). The devices the PC has cast to, after a browse of at most
    /// 5 s that marks each found or not; empty with "Show Connect devices" off.
    castDevices: () => call<RemoteCastDevice[]>("remote_cast_devices"),
    /// Casts to a known device (the PC refuses any other as `forbidden`).
    castTo: (deviceId: string) => call<void>("remote_cast_to", { deviceId }),
    /// Ends the cast: the PC is left paused on the device's track.
    stopCast: () => call<void>("remote_stop_cast"),
    playPageItems: (items: PageTrackInput[], start: number, shuffle = false) =>
      call<void>("play_page_items", { items, start, shuffle }),
    playTrackIds: (ids: number[], start: number, shuffle = false) =>
      call<void>("play_track_ids", { ids, start, shuffle }),
    /// Ready-made queue items (a Local list); TIDAL lists go through `playPageItems`.
    playTracks: (items: QueueItem[], start: number, shuffle = false) =>
      call<void>("play_tracks", { items, start, shuffle }),
    /// The sources and their states (V2-D25): which of TIDAL and Local the phone can use.
    getSources: () => call<SourceInfo[]>("get_sources"),
    /// The Local library's reads (V2-D26). The PC clamps every page to 200 rows.
    libraryAlbums: (query: AlbumQuery) =>
      call<Paged<AlbumSummary>>("library_albums", { source: "local", query }),
    libraryArtists: (query: ArtistQuery) =>
      call<Paged<ArtistSummary>>("library_artists", { source: "local", query }),
    libraryTracks: (query: TrackQuery) =>
      call<Paged<TrackSummary>>("library_tracks", { source: "local", query }),
    libraryAlbum: (album: AlbumRef) => call<AlbumDetail>("library_album", { album }),
    libraryArtist: (artist: ArtistRef) => call<ArtistDetail>("library_artist", { artist }),
    /// Local's mixes (V2-D15): the shelves, and one mix's rows (the PC clamps a page to 200).
    localMixes: () => call<LocalMixShelf[]>("local_mixes"),
    localMix: (id: string, page: Page) => call<LocalMixPage>("local_mix", { id, page }),
    /// The mixes made from how the library sounds (*Similar vibe* and the flow mixes).
    localSoundMixes: () => call<LocalSoundMixes>("local_sound_mixes"),
    queueAdd: (items: QueueItem[]) => call<void>("queue_add", { items }),
    queuePlayNext: (items: QueueItem[]) => call<void>("queue_play_next", { items }),
    queueRemove: (index: number) => call<void>("queue_remove", { index }),
    queueReorder: (from: number, to: number) => call<void>("queue_reorder", { from, to }),
    /// Puts rows back where they were (*Undo*).
    queueInsert: (index: number, items: QueueItem[]) => call<void>("queue_insert", { index, items }),
    /// Only what comes after the track that plays.
    queueClearNext: () => call<void>("queue_clear_next"),
    /// Makes one of OxiTide's playlists of the whole queue.
    saveQueue: (name: string) => call<OxitidePlaylist>("remote_save_queue", { name }),
    queueJump: (index: number) => call<void>("queue_jump", { index }),
    getQueuePage: (offset: number, limit: number) =>
      call<RemoteQueuePage>("get_queue_page", { offset, limit }),
    search: (query: string) => call<SearchResults>("search", { query }),
    /// The same in the PC's own files.
    searchLocal: (query: string, limit: number) =>
      call<SearchHits>("search_source", { source: "local", query, limit }),
    getHome: () => call<PageSection[]>("get_home"),
    getExplore: () => call<PageSection[]>("get_explore"),
    getPage: (path: string) => call<PageSection[]>("get_page", { path }),
    getForYou: () => call<PageSection[]>("get_for_you"),
    getFavoriteMixes: () => call<Mix[]>("get_favorite_mixes"),
    getMix: (id: string) => call<MixDetail>("get_mix", { id }),
    getTrackRadio: (trackId: number) => call<Track[]>("get_track_radio", { trackId }),
    getArtistRadio: (artistId: number) => call<Track[]>("get_artist_radio", { artistId }),
    getSimilarArtists: (artistId: number) => call<Artist[]>("get_similar_artists", { artistId }),
    getAlbum: (id: number) => call<Album>("get_album", { id }),
    getAlbumTracks: (id: number) => call<Track[]>("get_album_tracks", { id }),
    getPlaylist: (id: string) => call<Playlist>("get_playlist", { id }),
    getPlaylistTracksPage: (id: string, offset: number, limit: number) =>
      call<TrackPage>("get_playlist_tracks_page", { id, offset, limit }),
    getArtist: (id: number) => call<Artist>("get_artist", { id }),
    getArtistTopTracksPage: (artistId: number, offset: number, limit: number) =>
      call<TrackPage>("get_artist_top_tracks_page", { artistId, offset, limit }),
    getArtistAlbumsAll: (artistId: number, filter: ArtistDiscography) =>
      call<Album[]>("get_artist_albums_all", { artistId, filter }),
    getTrack: (id: number) => call<Track>("get_track", { id }),
    getLyrics: (trackId: TrackRef, title: string, artist: string, album: string, durationSecs: number) =>
      call<LyricsDto | null>("get_lyrics", { trackId, title, artist, album, durationSecs }),
    analyzeCover: (art: ArtRef, theme: "dark" | "light") =>
      call<CoverPalette>("analyze_cover", { uuid: art, theme }),
    getFavoriteTracksPage: (offset: number, limit: number) =>
      call<TrackPage>("get_favorite_tracks_page", { offset, limit }),
    getFavoriteAlbums: () => call<Album[]>("get_favorite_albums"),
    getFavoriteArtists: () => call<Artist[]>("get_favorite_artists"),
    getFavoriteIds: () => call<FavoriteIds>("get_favorite_ids"),
    getUserPlaylists: () => call<Playlist[]>("get_user_playlists"),
    getCollectionItems: (folderId: string) =>
      call<CollectionEntry[]>("get_collection_items", { folderId, order: null }),
    getHistoryPage: (offset: number, limit: number) =>
      call<HistoryPage>("get_history_page", { offset, limit }),
    setFavoriteTrack: (trackId: number, favorite: boolean) =>
      call<void>("set_favorite_track", { trackId, favorite }),
    setFavoriteAlbum: (albumId: number, favorite: boolean) =>
      call<void>("set_favorite_album", { albumId, favorite }),
    setFavoriteArtist: (artistId: number, favorite: boolean) =>
      call<void>("set_favorite_artist", { artistId, favorite }),
    /// The hearts of a source that keeps its own (Local); TIDAL's have the calls above.
    getFavoriteRefs: (source: string) => call<FavoriteRefs>("get_favorite_refs", { source }),
    setFavorite: (item: FavoriteTarget, favorite: boolean) => call<void>("set_favorite", { item, favorite }),
    /// Songs by ref, in the order asked for; null where the PC knows none.
    getTrackSummaries: (refs: TrackRef[]) => call<(TrackSummary | null)[]>("get_track_summaries", { refs }),
    /// OxiTide's own playlists (V2-D21), which hold songs from anywhere.
    oxitidePlaylists: () => call<OxitidePlaylist[]>("oxitide_playlists"),
    oxitidePlaylist: (id: PlaylistRef, page: Page) => call<OxitidePlaylistDetail>("oxitide_playlist", { id, page }),
    oxitidePlaylistAdd: (id: PlaylistRef, items: QueueItem[]) =>
      call<OxitidePlaylist>("oxitide_playlist_add", { id, items, position: null }),
    addPlaylistTracks: (id: string, trackIds: number[]) =>
      call<number[]>("add_playlist_tracks", { id, trackIds, allowDuplicates: false }),
  };
}

export type RemoteApi = ReturnType<typeof remoteApi>;
