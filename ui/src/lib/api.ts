import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import type { HotkeyAction } from "./hotkeys";
import { observed } from "./invokeHook";
import {
  artRefFromLegacy,
  tidalDtoRef,
  type AlbumRef,
  type ArtRef,
  type ArtistRef,
  type PlaylistRef,
  type Ref,
  type TrackRef,
} from "./refs";
export type { AlbumRef, ArtRef, ArtistRef, PlaylistRef, TrackRef } from "./refs";
import { claimPlay } from "./playClaims";
import { userTrackChange } from "./trackIntent";

/// Tauri's `invoke`, passed through `observed` so the preview's field log can
/// time every backend call (a plain call when it is off). The arguments go on
/// unchanged, so mocks see exactly what the caller passed.
function invoke<T>(...args: Parameters<typeof tauriInvoke>): Promise<T> {
  return observed(args[0], () => tauriInvoke<T>(...args));
}

/// A play the user asked for: announced (A-4), and the newest play, so a
/// page's play still waiting for its list gives way to it (`playClaims.ts`).
function userPlay<T>(run: () => Promise<T>): Promise<T> {
  claimPlay();
  return userTrackChange(run);
}

/** Mirrors `hotkeys::HotkeyStatus`: who registers the global hotkeys. `direct` is OxiTide itself
 * (Windows, X11); in a Wayland session the desktop's portal does, or nobody (`commands`). `keys`
 * and `commands` are by action. */
export interface HotkeyStatus {
  way: "direct" | "portal" | "commands";
  phase: "idle" | "waiting" | "ready";
  keys: Partial<Record<HotkeyAction, string>>;
  can_change: boolean;
  commands: Partial<Record<HotkeyAction, string>>;
}
export const HOTKEY_STATUS_EVENT = "hotkey_status";

/// The maximize button's box in CSS px; `right` is measured from the window's
/// right edge to the button's left edge (mirrors `titlebar::SnapTarget`).
export interface SnapTarget { right: number; top: number; width: number; height: number }
/// A TIDAL catalogue artist as TIDAL's own DTOs carry it (V2-D20: TIDAL-only
/// pages keep numeric ids). Shared surfaces use `ArtistLink` instead.
export interface TidalArtistRef { id: number; name: string }
export interface TidalAlbumRef {
  id: number; title: string; cover?: string | null;
  /// `YYYY-MM-DD`; embedded only in playlist track payloads.
  releaseDate?: string;
}
export interface Track {
  id: number; title: string; duration: number;
  artists: TidalArtistRef[]; album?: TidalAlbumRef | null;
  audioQuality?: string | null; trackNumber: number; volumeNumber: number;
  explicit: boolean;
  mediaMetadata?: { tags: string[] } | null;
  /// When the track joined the playlist / favorites (TIDAL timestamp).
  dateAdded?: string;
  /// TIDAL's global popularity, 0–100.
  popularity?: number;
}
/// `get_play_counts` answers in refs (V2-D20): history is keyed by ref.
export interface PlayCount { track_id: TrackRef; plays: number }
export interface AlbumDate { album_id: number; release_date: string | null }
export interface TrackFlag {
  track_id: number;
  explicit: boolean | null;
  ai: boolean | null;
}
export interface Album {
  id: number; title: string; artists: TidalArtistRef[]; cover?: string | null;
  numberOfTracks: number; duration: number; releaseDate?: string | null;
  audioQuality?: string | null;
  /// Release type: `ALBUM` / `EP` / `SINGLE`.
  type?: string | null;
  /// When it joined the favorites (favorite albums only).
  dateAdded?: string | null;
}
export interface AlbumInfo {
  releaseDate?: string | null;
  copyright?: string | null;
  barcodeId?: string | null;
  numberOfVolumes?: number | null;
  numberOfItems?: number | null;
}
export interface CreditContributor { name: string; artistId?: number | null }
export interface CreditRole { role: string; contributors: CreditContributor[] }
export interface TrackCredits { roles: CreditRole[] }
export interface Artist {
  id: number;
  name: string;
  picture?: string | null;
  /// Album cover shown when the artist has no picture (album sizes only).
  cover_fallback?: string | null;
  mixes?: ArtistMixes | null;
  /// The TIDAL user who owns this artist (a user's profile is an artist);
  /// their public playlists are the profile's.
  user_id?: number | null;
}
export interface ArtistMixes {
  ARTIST_MIX?: string | null;
  MASTER_ARTIST_MIX?: string | null;
}
/// A TIDAL artist's external profile link (`models::ArtistLink`).
export interface ArtistExternalLink { site: string; url: string }
/// An artist credited on a shared-surface item (core's `ArtistLink`): the
/// artist's ref, not the TIDAL DTO's numeric id.
export interface ArtistLink { ref: ArtistRef; name: string }
export interface BioSegment { text: string; artistId?: number | null }
export interface ArtistProfile {
  /// Followers, shown as the hero's "fans".
  numberOfFollowers?: number | null;
  /// Listeners from TIDAL's web artist page; absent when that read failed.
  listeners?: number | null;
  externalLinks: ArtistExternalLink[];
  bio?: string | null;
  bioSegments?: BioSegment[] | null;
}
/// The signed-in account's TIDAL profile (`profiles::UserProfile`). A profile
/// is an artist: `artistId` is its page, absent when TIDAL has none.
export interface UserProfile {
  userId: number;
  name?: string | null;
  handle?: string | null;
  picture?: string | null;
  artistId?: number | null;
  numberOfFollowers?: number | null;
  numberOfFollows?: number | null;
}
/// One profile link (`profiles::ProfileLink`); `kind` is TIDAL's link type.
export interface ProfileLink { href: string; kind: string }
/// The profile editor's fields (`profiles::EditableProfile`).
export interface EditableProfile {
  artistId: number;
  name: string;
  handle?: string | null;
  bio?: string | null;
  /// Null when the profile has no biography yet: the bio is then read-only.
  bioId?: string | null;
  links: ProfileLink[];
  hasPicture: boolean;
  /// The current banner and logo (`profiles::ArtFile`), for previews.
  banner?: ArtFile | null;
  logo?: ArtFile | null;
}
/// A profile's artwork slots (`profiles::ProfileArt`).
export type ProfileArt = "picture" | "banner" | "logo";
/// One file TIDAL made from an artwork (`profiles::ArtFile`).
export interface ArtFile { href: string; width: number; height: number }
/// A save's changes (`profiles::ProfileEdit`); an absent field is unchanged.
export interface ProfileEdit {
  name?: string;
  handle?: string;
  links?: ProfileLink[];
}
export type ArtistDiscography = "albums" | "eps_and_singles" | "compilations";
export interface Playlist {
  uuid: string; title: string; description?: string | null;
  numberOfTracks: number; duration: number; image?: string | null;
  squareImage?: string | null;
  created?: string | null;
  lastItemAddedAt?: string | null; lastUpdated?: string | null;
  publicPlaylist?: boolean | null;
  numberOfFollowers?: number | null;
  owned: boolean;
}
export interface PageItem {
  id: string; title: string; subtitle?: string | null; item_type: string; artwork?: string | null;
  /// Embedded track metadata when the feed payload carries it (Track 9.3).
  artists?: string[] | null;
  duration?: number | null;
  explicit?: boolean | null;
  audio_quality?: string | null;
  album_title?: string | null;
  /// Album release type (`ALBUM` / `EP` / `SINGLE`) when known.
  release_type?: string | null;
  /// Page links: the TIDAL page they open (`pages/…`), validated in Rust.
  api_path?: string | null;
  /// Artists with ids, so cards can link them; absent when none carry an id.
  artist_refs?: TidalArtistRef[] | null;
  /// Featured promotions linking out (`EXTURL`): a `https://tidal.com/…`
  /// page to open in the browser, validated in Rust.
  url?: string | null;
}
export interface PageSection { title: string; items: PageItem[]; kind: string }
/// TIDAL's year-in-review site (`oxitide_tidal::home::RewindLink`): a
/// `https://rewind.tidal.com/…` page for the browser, validated in Rust.
export interface RewindLink {
  title: string;
  url: string;
  /// The year it reviews, from the link's path.
  year?: number | null;
  /// The matching yearly history mix's cover (the shortcut has no art).
  artwork?: string | null;
}
/// Home's parts of TIDAL's v2 home feed (`oxitide_tidal::home::HomeExtras`).
export interface HomeExtras {
  rewind?: RewindLink | null;
  /// "Your listening history": all-time, yearly and monthly mixes.
  history: PageItem[];
}
/// One release activity from an artist the user follows (v2 feed).
export interface FeedActivity {
  id: number;
  title: string;
  subtitle: string;
  artwork?: string | null;
  explicit: boolean;
  hires: boolean;
  occurredAt: string;
  seen: boolean;
  /// `ALBUM` / `EP` / `SINGLE`; empty when TIDAL omits it.
  releaseType: string;
  /// Credited artists with ids (main artists when present).
  artists: TidalArtistRef[];
}
export interface SearchGroup<T> {
  items: T[];
  /// Every match TIDAL has for the type, beyond this page.
  totalNumberOfItems?: number;
}
/// TIDAL's single best match for a query (absent when it names none, or a video).
export type TopHit =
  | { kind: "artist"; item: Artist }
  | { kind: "album"; item: Album }
  | { kind: "track"; item: Track }
  | { kind: "playlist"; item: Playlist };
export interface SearchResults {
  tracks: SearchGroup<Track>; albums: SearchGroup<Album>;
  artists: SearchGroup<Artist>; playlists: SearchGroup<Playlist>;
  topHit?: TopHit | null;
}
export type SearchKind = "tracks" | "albums" | "artists" | "playlists";
export interface TrackPage { items: Track[]; total: number; offset: number; limit: number }
export interface HistoryEntry {
  track_id: TrackRef; title: string; artist: string; album: string;
  duration_secs: number; cover?: ArtRef | null;
  started_at: number; listened_ms: number; completed: boolean;
  /// Name-link ids; absent on plays recorded before them.
  artist_refs?: ArtistLink[];
  album_id?: AlbumRef | null;
}
export interface HistoryPage { items: HistoryEntry[]; total: number; offset: number; limit: number }
/// `track_id`/`cover` come from the entry's newest play (ids resolve through it).
export interface StatsTopEntry {
  name: string; plays: number; listened_ms: number; track_id: TrackRef; cover?: ArtRef | null;
}
export interface StatsTopTrack {
  track_id: TrackRef; title: string; artist: string; album: string; cover?: ArtRef | null;
  plays: number; listened_ms: number;
}
export interface StatsDaily { date: string; plays: number; listened_ms: number }
export interface Stats {
  total_listened_ms: number; listened_ms_7d: number; listened_ms_30d: number;
  total_plays: number; plays_7d: number; plays_30d: number;
  top_artists: StatsTopEntry[]; top_tracks: StatsTopTrack[]; top_albums: StatsTopEntry[];
  daily: StatsDaily[];
  /// All-time plays by local hour (24) and weekday (7, Monday first).
  hourly: number[]; weekdays: number[];
  distinct_tracks: number; distinct_artists: number; distinct_albums: number;
  completed_plays: number;
  current_streak_days: number; longest_streak_days: number;
}
export interface SessionInfoDto { country_code: string; user_id: number }
export interface KeyringStatus { persistent: boolean; reason?: string | null }
export interface FavoriteIds { tracks: number[]; albums: number[]; artists: number[] }
/// Save for Later (spec 2026-10-22). Mirrors `oxitide_tidal::later`.
export type LaterKind = "track" | "album" | "artist" | "playlist" | "mix";
export interface LaterIds {
  tracks: number[]; albums: number[]; artists: number[]; playlists: string[]; mixes: string[];
  /// Saved videos, which OxiTide does not show.
  videos: number;
}
export type LaterEntry = { added_at?: string | null } & (
  | { kind: "track"; item: Track }
  | { kind: "album"; item: Album }
  | { kind: "artist"; item: Artist }
  | { kind: "playlist"; item: Playlist }
  | { kind: "mix"; item: Mix }
);
export interface LaterPage { items: LaterEntry[]; cursor?: string | null; videos: number }
/// A collaborator invitation (`oxitide_tidal::shares::PlaylistInvite`).
export interface PlaylistInvite { share_id: string; code: string; expires_at?: string | null; url: string }
export interface PlaylistMember { id: number; name: string; picture?: string | null; owner: boolean }
export interface Mix {
  id: string; title: string; subTitle?: string | null;
  mixType?: string | null; image?: string | null;
}
export interface CollectionFolder { id: string; name: string; totalNumberOfItems: number }
export type CollectionEntry =
  | ({ kind: "folder" } & CollectionFolder)
  | ({ kind: "playlist" } & Playlist);
export interface MixDetail { id: string; title: string; artwork?: string | null; tracks: Track[] }
export interface LyricWord { time_ms: number; text: string }
export interface LyricLine { time_ms: number | null; text: string; words?: LyricWord[] }
export interface LyricsDto {
  track_id: TrackRef;
  /** `embedded` (the file's own tags) and `file` (a sidecar `.lrc`) are a local track's. */
  source: "tidal" | "lrclib" | "embedded" | "file";
  synced: boolean;
  rtl: boolean;
  lines: LyricLine[];
}
export type ScrobbleServiceId = "lastfm" | "listenbrainz";
export interface ScrobbleServiceStatus {
  id: ScrobbleServiceId;
  enabled: boolean;
  connected: boolean;
  username: string | null;
  queued: number;
  needs_reconnect: boolean;
  last_error: string | null;
  configured: boolean;
}
export interface ScrobbleStatusDto {
  lastfm: ScrobbleServiceStatus;
  listenbrainz: ScrobbleServiceStatus;
}
export interface PerfMark { name: string; t_ms: number; unix_ms: number }
export interface PerfSnapshot {
  active: boolean;
  run_id: string;
  scenario: string;
  marks: PerfMark[];
  cache_hits: number;
  cache_misses: number;
  last_ttfs_ms: number | null;
  memory_mb: number | null;
}
export interface CoverPalette {
  primary: string;
  on_primary: string;
  secondary: string;
  tertiary: string;
  backdrop: string;
  ceiling_l: number;
}

/** Mirrors `config::AccentSource`. */
export type AccentSource = "cover" | "system" | "custom" | "oxitide";
/** What a chosen accent must stand out from. */
export interface AccentLook {
  theme: "dark" | "light";
  mode: "atmosphere" | "instrument" | "rack" | "glass";
  tone: InstrumentTone;
  /** The surface it lies on, where the look's own is not the backend's to know (the Desktop tone). */
  ground?: string;
}
/** Mirrors `desktop_tone::Tone`: the desktop's colours, fitted. */
export interface DeskTone {
  dark: boolean;
  background: string;
  surface_1: string;
  surface_2: string;
  surface_3: string;
  float: string;
  text: string;
  text_muted: string;
  line: string;
  error: string | null;
  success: string | null;
  warning: string | null;
}
/** Mirrors `desktop_tone::ColorSource`. */
export type ColorSource = "auto" | "gtk" | "kde" | "file";
/** Mirrors `desktop_tone::DesktopColors` (Linux). */
export interface DesktopColors {
  tone: DeskTone | null;
  sources: ColorSource[];
  chosen: ColorSource;
  file: string;
  problem: string | null;
}
export const DESKTOP_COLORS_EVENT = "desktop_colors";
export const SYSTEM_ACCENT_EVENT = "system_accent";

export interface QueueItem {
  track_id: TrackRef; title: string; artist: string; album: string;
  duration_secs: number; cover?: ArtRef | null;
  /// Name-link refs; absent when the source carried names only (page-feed
  /// tracks, sessions saved before them). `artist` stays the display string.
  artist_refs?: ArtistLink[];
  album_id?: AlbumRef | null;
  /** Appended by Autoplay when the queue ran out; absent on queued items. */
  autoplay?: boolean;
}
export interface PageTrackInput {
  id: number;
  title?: string | null;
  artists?: string[] | null;
  album?: string | null;
  duration?: number | null;
  cover?: string | null;
  explicit?: boolean | null;
}
export type RepeatMode = "off" | "all" | "one";
export type Quality = "low" | "high" | "lossless" | "max";
export interface StreamMeta {
  quality?: Quality | null;
  codec?: string | null;
  sample_rate: number;
  bit_depth: number;
  channels: number;
  bitrate_kbps?: number | null;
  /** ReplayGain applied to this track, in dB, while ReplayGain is on. */
  replay_gain_db?: number | null;
}
export interface PlaybackState {
  playing: boolean; buffering: boolean; current?: QueueItem | null;
  current_index?: number | null;
  position_ms: number; duration_ms: number;
  /** The user's slider; kept while `volume_fixed`. */
  volume: number;
  /** Exclusive output plays at 100% and the device sets the level: show
   *  100% and lock the control (the engine ignores volume commands). Always
   *  sent by Rust; optional so hand-built states in tests may omit it. */
  volume_fixed?: boolean;
  shuffle: boolean; repeat: RepeatMode;
  preferred_quality: Quality;
  output_mode: "shared" | "exclusive";
  bit_perfect: boolean;
  bit_perfect_notice?: string | null;
  /** True while a DSP stage alters samples (bit_perfect is then false). */
  dsp_active: boolean;
  /** The stages altering samples, e.g. ["ReplayGain", "EQ"]. */
  dsp_stages: string[];
  /** Configured crossfade length in ms (0 = off). */
  crossfade_ms: number;
  /** The most recent crossfade's report (AutoMix A/B readout). */
  last_transition?: TransitionReport | null;
  /** Always present from `get_playback_state`; see `StateEvent` for events. */
  queue: QueueItem[];
  /** Revision of `queue`; moves whenever its items change. */
  queue_rev: number;
  stream?: StreamMeta | null;
  /** The last track played out (not a pause or an error). Always sent by
   *  Rust; optional so hand-built states in tests may omit it. */
  ended?: boolean;
  /** The TIDAL Connect device playing the queue; absent while not casting. */
  cast?: CastInfo;
}
/** A `state` event: `queue` is omitted when `queue_rev` did not move since the
 *  previous event, and the UI keeps the copy it has. */
export type StateEvent = Omit<PlaybackState, "queue"> & { queue?: QueueItem[] };
export interface RestoredSession {
  queue: QueueItem[];
  current_index: number;
  position_ms: number;
  shuffle: boolean;
  repeat: RepeatMode;
  play_source: PlaylistRef | null;
  /** What started the queue (the player bar's "From …" line); absent in
   *  sessions saved before it. The UI validates it (`parseSavedPlayFrom`). */
  play_from?: PlayFromDto | null;
  stream?: StreamMeta | null;
}
/** A queue's source as persisted in the session; `route` is a UI `Route`. */
export interface PlayFromDto {
  kind: string;
  name: string;
  route: unknown;
  track_ids: TrackRef[];
}
/** Output picker (Rust `player::OutputDeviceListDto`, spec 2026-11-05). */
export type OutputMode = "shared" | "exclusive";
export type DeviceGroup = "wasapi" | "asio" | "alsa";
export type DeviceKind =
  | "speakers" | "headphones" | "headset" | "hdmi" | "spdif" | "line" | "bluetooth" | "usb" | "virtual" | "unknown";
export type DeviceTransport = "usb" | "bluetooth" | "hdmi" | "internal" | "virtual" | "unknown";
/** What a device can play (Rust `devices::DeviceCaps`). */
export interface DeviceCaps {
  exclusive: boolean;
  max_rate: number | null;
  max_bits: number | null;
  hw_volume: boolean | null;
  shared_rate: number | null;
  shared_bits: number | null;
  source: "probed" | "played" | "unknown";
}
export interface DevicePrefs {
  nickname: string;
  /** "" = from the device type, "none", or an icon name. */
  icon: string;
  pinned: boolean;
  hidden: boolean;
  mode: OutputMode;
}
export interface OutputDevice {
  id: string;
  name: string;
  system_name: string;
  group: DeviceGroup;
  kind: DeviceKind;
  transport: DeviceTransport;
  is_default: boolean;
  connected: boolean;
  wrapper: boolean;
  /** False for an output with nothing attached (an HDMI port without a monitor). */
  present: boolean;
  caps: DeviceCaps | null;
  prefs: DevicePrefs;
}
export interface OutputDeviceList {
  system_default: { now: string | null; mode: OutputMode };
  devices: OutputDevice[];
  pinned: string[];
  selected: string;
  /** `ui.device_icons`. */
  icons: boolean;
  /** [old id, new id]: a device back under a new id (`moveDevicePrefs`). */
  moved: [string, string][];
}
export interface DevicePrefsPatch {
  nickname?: string;
  icon?: string;
  pinned?: boolean;
  hidden?: boolean;
}
export interface AudioStatus {
  output_mode: "shared" | "exclusive";
  bit_perfect: boolean;
  notice?: string | null;
}
export type ReplayGainMode = "off" | "track" | "album";
export interface EqSettings {
  enabled: boolean;
  auto_preamp: boolean;
  preamp_db: number;
  bands_db: number[];
}
export interface ReplayGainSettings {
  mode: ReplayGainMode;
  preamp_db: number;
  untagged_db: number;
  prevent_clipping: boolean;
}
export interface CrossfadeSettings {
  duration_ms: number;
  skip_same_album: boolean;
  /** AutoMix: overlap audible audio, skipping silence at track edges. */
  trim_silence: boolean;
  /** AutoMix: overlap across sample-rate/channel changes by resampling. */
  resample: boolean;
  /** AutoMix: align the overlap beat-to-beat when tempos fit. */
  beat_match: boolean;
  /** Where the overlap sits and how the tracks trade places. */
  style: TransitionStyle;
}
/** Rust `dsp::TransitionStyle`. */
export type TransitionStyle = "classic" | "quick" | "blend" | "auto";
export type TransitionKind = "crossfade" | "beat_matched" | "fade_out" | "gapless";
/** What the most recent crossfade did (Rust `automix::TransitionReport`). */
export interface TransitionReport {
  kind: TransitionKind;
  overlap_ms: number;
  trimmed_out_ms: number;
  trimmed_in_ms: number;
  resampled: boolean;
  out_bpm?: number | null;
  in_bpm?: number | null;
  out_confidence?: number | null;
  in_confidence?: number | null;
  beats?: number | null;
  note?: string | null;
  style: TransitionStyle;
  /** Audible outgoing audio dropped after the overlap. */
  cut_out_ms: number;
  /** Incoming intro skipped beyond its leading silence. */
  cut_in_ms: number;
  /** Blend's level ride: dB the incoming track entered under its own level (0 = none). */
  ride_db?: number;
  /** Why Auto picked `style` (only when the setting is Auto). */
  auto_reason?: string | null;
  /** The outgoing track's end was planned from its stored analysis (V2 T42/T43). */
  stored_end?: boolean;
  /** The incoming track's start was planned from its stored analysis. */
  stored_start?: boolean;
  /** The outgoing track's stored length minus where its tail ended (ms, signed), when a stored end was looked at, used or not (T47). */
  stored_length_diff_ms?: number | null;
}
/** A transition re-rendered by the AutoMix replay lab (`automix_render`). */
export interface TransitionReplay {
  report: TransitionReport;
  overlap_start_ms: number;
  overlap_end_ms: number;
  wav: Blob;
}
export interface DspSettings {
  eq: EqSettings;
  replay_gain: ReplayGainSettings;
  crossfade: CrossfadeSettings;
}
export interface CacheStatus {
  dir: string;
  used_bytes: number;
  pending_bytes: number;
  max_bytes: number;
  usable: boolean;
  configured_dir: string;
  /// `configured_dir` changed since startup; it applies at the next start.
  restart_pending: boolean;
}
/// Why config.toml could not be read at startup (`ConfigProblem` in config.rs).
export interface ConfigProblem {
  message: string;
  line: number | null;
  backup: string | null;
}
/// The jamming cat's coat (`CatjamCoat` in config.rs; frames in catjamSprite.ts).
export type CatjamCoat = "white" | "black" | "ginger" | "grey" | "tuxedo" | "cream";
/// Player bar / queue placement in the default shell (`PanelStyle` in config.rs).
export type PanelStyle = "docked" | "floating";
/// One mode's text, layout and Dynamic color settings (`ModeLook` in
/// config.rs); each mode keeps its own.
export interface ModeLook {
  typeface: "auto" | "manrope" | "inter" | "system" | "custom";
  custom_typeface: string;
  density: "comfortable" | "compact";
  row_separators: boolean;
  cover_shape: "disc" | "sleeve";
  player_bar_style: PanelStyle;
  queue_style: PanelStyle;
  hover_panels: boolean;
  dynamic_color: "full" | "accent" | "off";
  accent?: AccentSource | null;
  accent_custom?: string;
}
/// The sidebar's playing record (`SidebarRecordSize` / `SidebarRecordFade` in
/// config.rs): one setting for every mode, not part of a look.
export type SidebarRecordSize = "medium" | "large";
export type SidebarRecordFade = "long" | "medium";
/// The floating panels' glass (`PanelGlassDto`): dim in percent, blur in px.
export interface PanelGlass {
  dim: number;
  blur: number;
}
/// Studio's dark surfaces (`InstrumentTone` in config.rs; Studio is the
/// `instrument` mode id).
export type InstrumentTone = "warm" | "neutral" | "black" | "desktop";
/// Instrument is Studio in the UI. Glass is Atmosphere over a window material (2.1).
export type UiMode = "instrument" | "atmosphere" | "rack" | "glass";
export type GlassMaterial = "acrylic" | "mica";
/** What lies behind the page in Glass: Windows' material, or on Linux the wallpaper. */
export type ShownMaterial = GlassMaterial | "wallpaper";
export type TintColor = "cover" | "vivid" | "room";
/// `[glass]`. The tints are slider positions, 0 to 100 (`lib/glassTint.ts`), one per material.
export interface GlassSettings {
  material: GlassMaterial;
  tint_color: TintColor;
  acrylic_tint: number;
  mica_tint: number;
  /** Linux: over the wallpaper. */
  wallpaper_tint: number;
}
/// Why Windows draws no material now (`NoMaterial` in material.rs).
export type NoMaterial = "transparency" | "energy-saver" | "contrast" | "failed" | "no-wallpaper";
export const WINDOW_MATERIAL_EVENT = "window_material";
/// Whether Glass can be offered on this system, and whether it would show its material now. Also
/// what `WINDOW_MATERIAL_EVENT` carries.
export interface WindowMaterial {
  supported: boolean;
  available: boolean;
  reason: NoMaterial | null;
}
/** Glass's wallpaper on Linux (`linux/wallpaper.rs`): `serial` is in its address, and `place` says
 * where the window lies on it, or null when it covers the window. */
export interface Wallpaper {
  serial: number;
  place: WallpaperPlace | null;
}
/** The page's corner as shares of the picture, and the picture's size in windows. */
export interface WallpaperPlace {
  x: number;
  y: number;
  width: number;
  height: number;
}
export const WALLPAPER_EVENT = "wallpaper";
export const WALLPAPER_PLACE_EVENT = "wallpaper_place";
export interface Config {
  audio: {
    output_device: string;
    exclusive_fallback: "shared" | "warn_only";
    volume: number;
    /** Ask before exclusive mode sets the in-app volume to 100%. */
    exclusive_volume_warning: boolean;
    pinned?: string[];
    devices?: Record<string, Partial<{ nickname: string; icon: string; hidden: boolean; mode: OutputMode }>>;
  };
  streaming: { quality: Quality; allow_fallback: boolean };
  ui: {
    quality_display: "compact" | "detailed";
    mode: UiMode;
    theme: "dark" | "light" | "system";
    instrument_tone: InstrumentTone;
    typeface: "auto" | "manrope" | "inter" | "system" | "custom";
    custom_typeface: string;
    density: "comfortable" | "compact";
    cover_shape: "disc" | "sleeve";
    dynamic_color: "full" | "accent" | "off";
    /** Unset in a config from before 2.1 (`resolveAccent`). */
    accent?: AccentSource | null;
    accent_custom?: string;
    queue_width: number;
    player_bar_style: PanelStyle;
    queue_style: PanelStyle;
    start_in_mini: boolean;
    oneko: boolean;
    catjam: boolean;
    catjam_coat: CatjamCoat;
    /// Percent of the 32 px sprite, 100–200.
    catjam_scale: number;
    hover_panels: boolean;
    /// Hairlines between track list rows (default on).
    row_separators?: boolean;
    /// The sidebar's playing record (defaults large, long fade).
    sidebar_record_size?: SidebarRecordSize;
    sidebar_record_fade?: SidebarRecordFade;
    /// Film grain (default on), and the floating panels' glass: dim in percent (10–90, default 40)
    /// and blur in px (10–60, default 28). One value for every look that has them.
    grain?: boolean;
    panel_dim?: number;
    panel_blur?: number;
    close_to_tray: boolean;
    /// Icons on the output picker rows and the quality menu (default on).
    device_icons?: boolean;
    /// "system" or a catalog code (`de`, `zh-Hant`…); see `lib/language.svelte.ts`.
    language?: string;
    /// Interface zoom in percent, 80–150 in steps of 10 (default 100); see `lib/zoom.svelte.ts`.
    zoom?: number;
    window_width: number;
    window_height: number;
    window_x?: number | null;
    window_y?: number | null;
    window_maximized: boolean;
    /// Onboarding is finished (V2-D37); false until `finish_onboarding`.
    onboarded?: boolean;
    /// The search scope picked last: "all" or a source key (UP-D1; `lib/searchTabs.ts`).
    search_scope?: string;
    /// Each mode's look as it was last left; the flat fields are the active mode's.
    looks?: Partial<Record<UiMode, ModeLook>>;
  };
  /** `[shortcuts]` (UP-D2): the in-app shortcuts the user changed, action id → keys. */
  shortcuts?: Record<string, string[]>;
  /** `[sources]` (V2-D2, V2-D11): the order, the switched-off sources and the start-up default. */
  sources: { order: string[]; disabled: string[]; default: string };
  /** `[local]` (V2-D7, V2-D30): the saved folders (the UI reads them with `localRoots()`) and the
   *  folder-art preference, which the next scan applies. */
  local: {
    roots: unknown[];
    prefer_folder_art: boolean;
    /** *Analyse library* (on by default). */
    analysis: boolean;
    /** *Pause analysis while playing* (off by default). */
    analysis_pause_while_playing: boolean;
    /** *Tracks analysed at once* while nothing plays: 1 (default), 2 or 4. One while something plays. */
    analysis_tracks_at_once: number;
    /** The hour (0 to 23, local time) the local mixes' day starts at; 4 by default. */
    mixes_day_start_hour: number;
    /** The drives (stored volume ids) the user marked to be read beside playback; empty by default. */
    read_beside_playback: string[];
    /** *Artist pictures from TIDAL* (V2-D44; off by default). */
    fetch_artist_pictures: boolean;
    /** *Missing covers from MusicBrainz* (V2-D44; off by default). */
    fetch_missing_covers: boolean;
  };
  integrations: {
    smtc: boolean;
    discord: boolean;
  };
  cache: { dir: string; max_size_mb: number; clear_on_exit: boolean };
  scrobbling: {
    lastfm_enabled: boolean;
    listenbrainz_enabled: boolean;
    lastfm_api_key: string;
    lastfm_api_secret: string;
  };
  history: { enabled: boolean; max_entries: number };
  content: { block_explicit: boolean; block_ai: boolean; show_labels: boolean };
  hotkeys: {
    play_pause: string;
    next: string;
    prev: string;
    volume_up: string;
    volume_down: string;
    show_hide: string;
    /** Linux, Wayland: the user's answer to the desktop's portal; absent until asked. */
    portal?: boolean | null;
  };
  dsp: DspSettings;
  rack: RackSettings;
  glass?: GlassSettings;
  /** Linux only. */
  linux?: { color_source: ColorSource; wallpaper: string };
  remote: RemoteSettings;
  updates: { check_on_start: boolean };
  /** Keep playing similar tracks when the queue ends (default on). */
  playback: { autoplay: boolean };
}
/** `get_update_support` (`updater.rs`). `reason` explains an unsupported install. */
export interface UpdateSupport {
  supported: boolean;
  reason: string | null;
  current_version: string;
  check_on_start: boolean;
}
/** A kind of change in a release's notes, in display order (`updater.rs`). */
export type ReleaseSectionKind = "new" | "improvements" | "fixes";
/** One change: inline Markdown (bold, code, links) plus GitHub issue numbers. */
export interface ReleaseItem { text: string; issues: number[] }
export interface ReleaseSection { kind: ReleaseSectionKind; items: ReleaseItem[] }
/** One release's notes, parsed by `scripts/release/notes.mjs` (manifest and bundle). */
export interface ReleaseEntry {
  version: string;
  summary: string;
  /** "Before you update" paragraphs; empty for most releases. */
  before: string[];
  sections: ReleaseSection[];
}
/** A newer release (`check_for_update`, the `update_available` event). */
export interface UpdateInfo {
  version: string;
  current_version: string;
  /** Plain-text notes (what builds before 1.2 showed). */
  notes: string | null;
  date: string | null;
  /** Every release after the installed one, up to `version`, newest first. */
  changelog: ReleaseEntry[];
  /** The user chose "Skip this version" for exactly this version. */
  skipped: boolean;
}
/** `update_progress` event while an update downloads. */
export interface UpdateProgress { downloaded: number; total: number | null }
/** `get_update_status`: the found update and where it stands. */
export interface UpdateStatus {
  update: UpdateInfo | null;
  phase: "available" | "downloading" | "ready" | null;
  progress: UpdateProgress | null;
}
/** `get_whats_new`: how What's new shows on this start (`update_state.rs`). */
export interface WhatsNew {
  mode: "toast" | "sheet";
  /** Notes newer than this are shown; null shows only `current`. */
  since: string | null;
  current: string;
}
export const UPDATE_AVAILABLE_EVENT = "update_available";
export const UPDATE_PROGRESS_EVENT = "update_progress";
/** `field_log_status`: the preview's field log (`field_log.rs`) and its folder. */
export interface FieldLogStatus { active: boolean; dir: string }
/** One UI row for the field log; Rust keeps only known kinds and fields. */
export interface FieldUiEvent {
  kind: "route" | "long_frame" | "js_error" | "rejection" | "invoke_slow" | "invoke_error";
  /** Unix ms when it happened (rows are sent in batches). */
  at: number;
  route?: string;
  script?: string;
  message?: string;
  source?: string;
  stack?: string;
  command?: string;
  ms?: number;
  blocking_ms?: number;
  count?: number;
}
export type FieldMarkerSource = "shortcut" | "settings";
/** Payload: the id of the marker the tray item just made. */
export const FIELD_MARK_REQUESTED_EVENT = "field_mark_requested";
export type GoingBackChoice = "put_back" | "start_fresh";
/** `get_going_back`: what OxiTide 2.0 left in the data root (`going_back.rs`, 1.2.1). */
export interface GoingBack {
  /** When 2.0 converted the data (RFC 3339); null when its record didn't read. */
  converted_at: string | null;
  /** 2.0 found no 1.x data and started with its own. */
  fresh: boolean;
  /** A 1.x copy that checks out: Put back, otherwise Start fresh. */
  has_backup: boolean;
  /** When that copy was taken (RFC 3339). */
  backup_at: string | null;
  /** The choice of a run that didn't finish; only finishing it is offered. */
  resume: GoingBackChoice | null;
  /** Why finishing that run failed at this start. */
  error: string | null;
}
/** Phone remote preferences (`[remote]`, Track 11). */
export interface RemoteSettings {
  enabled: boolean;
  port: number;
  /** QR address override; "" picks automatically. */
  interface: string;
  approve_new_devices: boolean;
}
export interface RemoteInterface { name: string; ip: string; virtual_adapter: boolean }
export interface RemotePairRequest { id: string; name: string; ip: string }
/** `get_remote_status` / the `remote_status` event (`remote/host.rs`). */
export interface RemoteStatus {
  enabled: boolean;
  listening: boolean;
  port: number | null;
  address: string | null;
  url: string | null;
  error: string | null;
  connected: number;
  interfaces: RemoteInterface[];
  settings: RemoteSettings;
  pending: RemotePairRequest[];
  pairing_expires_in_secs: number | null;
  /** Linux: an active host firewall that may block the port. */
  firewall: RemoteFirewall | null;
}
export interface RemoteFirewall {
  name: string;
  /** Whether its rules allow the port; null when they cannot be read without root. */
  port_open: boolean | null;
  command: string;
}
export interface RemotePairing { url: string; qr_svg: string; expires_in_secs: number }
export interface RemoteDevice {
  id: string;
  name: string;
  created_ms: number;
  last_seen_ms: number;
  connected: boolean;
}
export const REMOTE_STATUS_EVENT = "remote_status";
export const REMOTE_PAIR_REQUEST_EVENT = "remote_pair_request";

/* TIDAL Connect (V2 M6b; spec `2026-11-25-oxitide-tidal-connect-design.md`, plan
   `2026-11-28-v2-m6b-connect.md`, "T57 and T58: the shapes they share"). snake_case,
   serde's default; the Rust DTOs are the source of truth. */
/** `[connect] on_quit`: what quitting while casting does (TC-D3, TC-D9). */
export type ConnectOnQuit = "ask" | "stop" | "leave";
/** `get_connect_settings` / `set_connect_settings`. `cast_log` is the effective value
 *  (an unset config is on in a preview build, off in a release); setting it stores it. */
export interface ConnectSettingsDto {
  on_quit: ConnectOnQuit;
  show_devices: boolean;
  cast_log: boolean;
}
/** `get_known_cast_devices`, newest use first (TC-D8). `id` is the device's TXT `id`;
 *  only `name` is shown. `last_used` is unix seconds. */
export interface KnownCastDeviceDto {
  id: string;
  name: string;
  last_used: number;
}
/** `get_cast_devices` and the `cast_devices_changed` event's list. */
export interface CastDeviceDto {
  id: string;
  name: string;
  model: string | null;
}
/** `PlaybackState.cast` while a cast runs. */
export interface CastInfo {
  device_name: string;
  device_id: string;
}
/** Carries the full device list on each change while a `get_cast_devices` browse runs. */
export const CAST_DEVICES_CHANGED_EVENT = "cast_devices_changed";
export type CastDevicesChangedPayload = CastDeviceDto[];
/* The cast itself (plan 2026-11-28, "T63 and T64: the shapes they share"). Commands
   fail as "<code>: <message>"; the UI words the code and never shows the message. */
export type CastPhase = "idle" | "connecting" | "casting" | "reconnecting" | "stopping";
export type CastNoticeCode =
  | "lost"
  | "certificate_rejected"
  | "server_error"
  | "signed_out"
  | "load_failed"
  | "connect_changed"
  /** The device ended the session: a stop on it, or another app took it over (T66). */
  | "device_ended"
  | "not_responding"
  | "local_skipped"
  | "left_playing";
/** One-shot: only the `cast_changed` event that raises it carries it. */
export interface CastNoticeDto {
  code: CastNoticeCode;
  device_name: string;
  /** `local_skipped`: how many tracks were left out. */
  count: number | null;
}
/** The device of a cast. `id` is the device's TXT `id`; only `name` is shown. */
export interface CastTarget {
  id: string;
  name: string;
}
/** `get_cast_status` and the `cast_changed` event. `device` is set in every phase but `idle`. */
export interface CastStatusDto {
  phase: CastPhase;
  device: CastTarget | null;
  notice: CastNoticeDto | null;
  /// The device a reattach offer (TC-D11) waits on, by name, until `cast_reattach`
  /// answers it; lets a page that loads or reloads after `cast_reattach_offer` still ask.
  reattach_offer: string | null;
}
export type CastErrorCode =
  | "nothing_to_cast"
  | "devices_off"
  | "signed_out"
  | "not_found"
  | "certificate_rejected"
  | "already_casting"
  | "connect_changed"
  | "failed";
export type CastQuitChoice = "stop" | "leave" | "cancel";
/** The payload of `cast_reattach_offer` and `cast_quit_ask`. */
export interface CastPromptPayload {
  device_name: string;
}
export const CAST_CHANGED_EVENT = "cast_changed";
export const CAST_REATTACH_OFFER_EVENT = "cast_reattach_offer";
export const CAST_QUIT_ASK_EVENT = "cast_quit_ask";
/** `remote_cast_devices` (phone only; `remote/api.ts` calls it): a known device and
 *  whether the PC's browse found it. */
export interface RemoteCastDevice {
  id: string;
  name: string;
  found: boolean;
}
/** A favorite changed anywhere (desktop or a paired phone). `id` is the ref
 *  of the named kind (V2-D20). */
export interface FavoriteChange { kind: "track" | "album" | "artist"; id: Ref; favorite: boolean }
export const FAVORITE_CHANGED_EVENT = "favorite_changed";

/* Sources (V2-D2 / V2-D25 / V2-D36). These mirror `oxitide_core`'s pinned JSON
   (`crates/oxitide-core/src/source.rs`): snake_case, `message` omitted when
   absent. Nothing renders them yet (M4). */
export type SourceKind = "tidal" | "local";
export type SourceState =
  | "ready"
  | "needs_setup"
  | "signed_out"
  | "offline"
  | "unavailable"
  | "error"
  | "disabled";
/** Background work a source reports beside its state; it never blocks reading. */
export type SourceActivity =
  | { kind: "none" }
  | { kind: "scanning"; done: number; total: number }
  | { kind: "indexing"; count: number }
  | { kind: "analysing"; done: number; total: number };
export interface Capabilities {
  search: boolean;
  library: boolean;
  favorites: boolean;
  lyrics: boolean;
  artwork: boolean;
  tag_editing: boolean;
}
/** One source for `get_sources` and the `source_changed` event. */
export interface SourceInfo {
  key: string;
  kind: SourceKind;
  name: string;
  state: SourceState;
  /** Accompanies `error`, and may explain `unavailable` / `offline`. */
  message?: string;
  activity: SourceActivity;
  caps: Capabilities;
}
export const SOURCE_CHANGED_EVENT = "source_changed";
/** What the window shows at start (`get_app_gate`; V2-D2, V2-D36, V2-D37). */
export type AppGate = "onboarding" | "tidal_login" | "app";
/**
 * The `session_expired` payload (V2-D36). `tidal_only` means TIDAL is the only
 * enabled source, so the expiry is the full-screen login; otherwise it is an
 * inline notice.
 */
export interface SessionExpired {
  tidal_only: boolean;
}

/* The Local library's folders and index commands (V2-D37 / V2-D38). These
   mirror the Rust DTOs in `sources/local.rs`, which serialize snake_case. The
   wrappers below are used by onboarding (T29) and Settings → Sources (T30). */
/** Which kind of drive a library folder lives on: the badge. */
export type LocalBadge = "usb" | "this_pc" | "unknown";
/** One library folder (`local_roots`, `local_add_folder`). `path` and
 *  `volume_label` are null when unknown; `track_count` counts indexed files,
 *  including those still indexing. */
export interface LocalRootDto {
  id: string;
  path: string | null;
  volume_label: string | null;
  badge: LocalBadge;
  available: boolean;
  track_count: number;
  /** The folder's drive: folders with the same one share it, and so its mark. What `localReadBesidePlayback` takes. */
  volume_id: string;
  /** The drive is connected and is an external disk that seeks or does not say it is an SSD: the folder list offers to read it beside playback. False while it is away. */
  drive_markable: boolean;
  /** The user marked the drive to be read beside playback, connected or not. */
  drive_marked: boolean;
}
/** What "Forget missing tracks" removed (`local_forget_missing`). `favorites` and
 *  `playlist_entries` count the dangling Local favorites and OxiTide playlist entries removed,
 *  and are 0 unless `alsoDangling` was asked for. */
export interface LocalForgetDto {
  locations: number;
  tracks: number;
  favorites: number;
  playlist_entries: number;
}
/** A local track's file (`local_track_file`), mirroring `LocalTrackFileDto` in `sources/local.rs`.
 *  `path` is null while its drive is not connected; the size, format, duration and copies come
 *  from the index, so they show while the drive is away. */
export interface LocalTrackFile {
  path: string | null;
  connected: boolean;
  volume_label: string | null;
  badge: LocalBadge;
  size_bytes: number;
  format: AudioFormat;
  duration_secs: number;
  copies: number;
}

/* The tag editor (V2-D39), mirroring `sources/tag_edit.rs`. The change goes in camelCase
   (like the Rust `TagChangeDto`); what comes back is snake_case like the other local DTOs. */
/** One field of a change: `{set}` or `{clear: true}`; a field left out is untouched. */
export type TagField<T> = { set: T; clear?: undefined } | { clear: true; set?: undefined };
/** Where a new front cover comes from: the picker's token, or the image in the file's folder. */
export type CoverSource = { source: "file"; token: string } | { source: "folder" };
/** The change to one file (`TagChangeDto`). */
export interface TagChange {
  title?: TagField<string>;
  artists?: TagField<string[]>;
  album?: TagField<string>;
  albumArtist?: TagField<string>;
  trackNumber?: TagField<number>;
  trackTotal?: TagField<number>;
  discNumber?: TagField<number>;
  discTotal?: TagField<number>;
  /** `2019` or `2019-05-01`. */
  year?: TagField<string>;
  genres?: TagField<string[]>;
  composer?: TagField<string>;
  compilation?: TagField<boolean>;
  comment?: TagField<string>;
  frontCover?: TagField<CoverSource>;
}
/** One file of a job. */
export interface TagEdit {
  ref: TrackRef;
  change: TagChange;
}
/** The values the editor shows for one file. */
export interface TagValues {
  title: string | null;
  artists: string[];
  album: string | null;
  album_artist: string | null;
  track_number: number | null;
  track_total: number | null;
  disc_number: number | null;
  disc_total: number | null;
  year: string | null;
  genres: string[];
  composer: string | null;
  compilation: boolean;
  comment: string | null;
}
/** A file's embedded front cover; `preview` is a small JPEG data URL drawn from the file. */
export interface TagCover {
  art: ArtRef;
  size: number;
  preview: string | null;
}
/** Why a file is not read (`error`) or not editable (`reason`). */
export type TagReadError = "not_found" | "unavailable" | "drive_away" | "file_gone" | "unreadable";
export type TagNotEditable = "meta_key" | "unsupported_format";
/** One track of `local_tags_read`. */
export interface LocalTags {
  ref: TrackRef;
  file_name: string | null;
  format: "flac" | "mp3" | "m4a" | "ogg" | null;
  editable: boolean;
  reason: TagNotEditable | null;
  error: TagReadError | null;
  tags: TagValues | null;
  cover: TagCover | null;
}
/** The image the cover picker kept; the change names it by `token`. */
export interface PickedCover {
  token: string;
  mime: "image/jpeg" | "image/png";
  size: number;
  preview: string | null;
}
/** Why one file was not saved. `field` and `reason` name a refused value (`invalid`). */
export type TagFailureCode =
  | "in_use"
  | "read_only"
  | "no_space"
  | "not_reliable"
  | "unsupported"
  | "verify_failed"
  | "gone"
  | "original_missing"
  | "other"
  | "invalid"
  | "stale"
  | "busy"
  | "unreadable"
  | "drive_away"
  | "not_found";
export interface TagFailure {
  ref: TrackRef;
  code: TagFailureCode;
  field: string | null;
  reason: string | null;
  message: string;
  /** *Restore* is offered (`original_missing`). */
  restorable: boolean;
}
export interface FavoriteMove {
  kind: "album" | "artist";
  from: string;
  to: string;
}
export interface AlbumMove {
  from: AlbumRef;
  to: AlbumRef;
}
/** The result of `local_tags_write`. */
export interface TagReport {
  job: string;
  saved: TrackRef[];
  failed: TagFailure[];
  favorites_moved: FavoriteMove[];
  album_moves: AlbumMove[];
}
/** The result of `local_tags_restore`. */
export interface TagRestored {
  ref: TrackRef;
  favorites_moved: FavoriteMove[];
}
/** The `local_tags_progress` event: `waiting` while the job waits for a scan to end. */
export interface TagProgress {
  job: string;
  done: number;
  total: number;
  waiting: boolean;
}
export const LOCAL_TAGS_PROGRESS_EVENT = "local_tags_progress";

/* Tag health (V2-D40); mirrors `oxitide-local`'s `health` module and
   `sources/tag_health.rs`, which serialize snake_case. A fix's `change` is the camelCase
   `TagChange` the job takes. */
/** The stable identifier of an issue; the UI words each one. */
export type TagHealthKind =
  | "missing_title"
  | "missing_artist"
  | "missing_album"
  | "missing_year"
  | "missing_cover"
  | "missing_track_number"
  | "duplicate_track_number"
  | "missing_album_artist"
  | "inconsistent_album_artist"
  | "inconsistent_year"
  | "inconsistent_genre"
  | "inconsistent_disc_total"
  | "inconsistent_track_total"
  | "near_duplicate_album_title"
  | "near_duplicate_album_artist"
  | "near_duplicate_artist"
  | "near_duplicate_genre"
  | "not_reliable"
  | "maybe_compilation";
/** One value of a field and the files that carry it; `value` is `null` when the field is missing. */
export interface TagHealthValue {
  value: string | null;
  count: number;
  files: TrackRef[];
}
export type TagHealthFixKind =
  | "most_common_value"
  | "set_album_artist"
  | "number_in_order"
  | "most_common_spelling"
  | "use_folder_image"
  | "mark_compilation";
/** A one-click fix: pass `edits` to `localTagsWrite` unchanged. Only files that change are listed. */
export interface TagHealthFix {
  kind: TagHealthFixKind;
  /** The value the fix writes (an album artist, a spelling, a year), when it is one. */
  value: string | null;
  edits: TagEdit[];
  /** Files the issue covers that the fix leaves out: their audio key is `meta:` (V2-D32). */
  skipped_meta: number;
}
/** One thing wrong with the tags of some files. `(subject, kind)` is its identity and its ignore. */
export interface TagHealthIssue {
  kind: TagHealthKind;
  /** An album ref, `folder:<id>`, `albumdir:<id>`, or a library-wide group's normalised name. */
  subject: string;
  album: AlbumRef | null;
  label: string;
  /** Who the album is by, for an issue about one album. */
  artist: string | null;
  /** Covers for the row (at most three), the one on most of the files first. */
  art: ArtRef[];
  /** In album order. */
  files: TrackRef[];
  /** Each value of an inconsistency or a near-duplicate, the commonest first; empty otherwise. */
  values: TagHealthValue[];
  fix: TagHealthFix | null;
}
/** The result of `local_tag_health`. */
export interface TagHealth {
  /** Not ignored. */
  issues: TagHealthIssue[];
  /** What may be right as it is (`maybe_compilation`, `near_duplicate_genre`), not ignored: listed apart, never counted. */
  hints: TagHealthIssue[];
  /** Ignored and still present, to be listed apart. */
  ignored: TagHealthIssue[];
  /** `issues.length`. */
  count: number;
  /** The tracks checked. */
  tracks: number;
  /** Unix milliseconds; 0 when there was no pass (Local off or not set up). */
  computed_at: number;
}
/** What the index knows of one file's tags (`local_tags_indexed`): what a fix would replace. */
export interface IndexedTags {
  ref: TrackRef;
  /** Whether the editor writes this file at all: not when its identity is its tags (V2-D32). */
  editable: boolean;
  file_name: string;
  title: string | null;
  artists: string[];
  album: string | null;
  album_ref: AlbumRef | null;
  album_artist: string | null;
  track_number: number | null;
  track_total: number | null;
  disc_number: number | null;
  disc_total: number | null;
  year: number | null;
  genres: string[];
  compilation: boolean;
  art: ArtRef | null;
  cover: "none" | "embedded" | "folder";
}
/** After each recompute and each ignore change; `count` is the issues shown. */
export interface TagHealthChanged {
  count: number;
}
export const LOCAL_TAG_HEALTH_CHANGED_EVENT = "local_tag_health_changed";

/* Local mixes (V2-D15, M6 T44). These mirror `crates/oxitide-app/src/mixes/mod.rs`, which
   serializes snake_case. The title is data: the UI words it. */
/** Which rule made a mix. `similar` (*Similar vibe* from a seed track) and `flow` (one band
 *  of the analysed library, flow-ordered) are the feature-based ones (M6 T46), over the stored
 *  analyses. */
export type LocalMixKind =
  | "recent" | "on_repeat" | "rediscover" | "never_played" | "genre" | "decade" | "artist"
  | "similar" | "flow";
/** A flow mix's band, by the level and tempo of its tracks (the library's terciles). */
export type LocalSoundMixBand = "calm" | "steady" | "lively";
/** What a mix's title is made of (only the part its kind has is present). */
export interface LocalMixParts {
  /** A `genre` mix: the genre as most of its files spell it. */
  genre?: string;
  /** A `decade` mix: the first year, `1990`. */
  decade?: number;
  /** An `artist` mix: the artist, linkable. `name` is empty for an artist with no mix. */
  artist?: ArtistLink;
  /** A `similar` mix: its seed. `title` and `artist` (the one-line display string) are empty
   *  when the track's row could not be read. */
  track?: { ref: TrackRef; title: string; artist: string };
  /** A `flow` mix: its band. */
  band?: LocalSoundMixBand;
}
/** One mix, as Home lists it and as its page's header reads. */
export interface LocalMixShelf {
  /** `recent`, `on_repeat`, `rediscover`, `never_played`, `genre:<normalised genre>`,
   *  `decade:<first year>`, `artist:<artist id>`, `similar:<track id>`, `flow:<band>`.
   *  Stable for the same mix; pass it to `localMix`. */
  id: string;
  kind: LocalMixKind;
  parts: LocalMixParts;
  /** The tracks the mix plays (at most 100, a sound mix at most 50); also the `total` of its
   *  page, and 0 on an empty one. */
  track_count: number;
  /** Up to four distinct local covers, in track order. An artist mix has one of the artist's
   *  own albums first. */
  covers: ArtRef[];
  /** The artists most of its tracks are by, at most three. */
  artists: string[];
  /** An artist mix: the picture looked up for the artist (V2-D44), when there is one. */
  picture?: ArtRef;
}
/** Why a mix page has no tracks (a *Similar vibe* mix that cannot be made). Data: the UI
 *  words it. `seed_not_analysed`: the seed waits for the analysis; `analysis_off`: it is not
 *  analysed and *Analyse library* is off; `too_few`: fewer than ten tracks are close enough. */
export type LocalMixEmptyReason = "seed_not_analysed" | "too_few" | "analysis_off";
/** One page of a mix: `items` are the rows `libraryTracks` returns (`TrackSummary`). */
export interface LocalMixPage {
  mix: LocalMixShelf;
  items: Paged<TrackSummary>;
  /** Null unless a *Similar vibe* mix cannot be made. A null reason with `track_count` 0
   *  is the "gone" state. */
  reason: LocalMixEmptyReason | null;
}
/** The order `localMix` pages a mix in: `mix` (the day's, the default) or `flow` (the whole
 *  mix flow-ordered, then paged; stable across pages the same day). */
export type LocalMixOrder = "mix" | "flow";
/** Sent after the shelves changed (a scan, a finished local play, a new day, the day's start
 *  hour changed); no payload. Ask `localMixes` (and `localSoundMixes`) again. */
export const LOCAL_MIXES_CHANGED_EVENT = "local_mixes_changed";
/** Sent after the looked-up pictures job found or forgot artist pictures or album covers
 *  (V2-D44); no payload. The Local artist and album lists load again. */
export const LOCAL_ART_CHANGED_EVENT = "local_art_changed";

/** Home's sound shelves: *Similar vibe* (best seed first, at most two), then the flow mixes in
 *  band order. Empty until `needed` tracks are analysed; `analysed` is the count now, for the
 *  "N of M" line. */
export interface LocalSoundMixes {
  shelves: LocalMixShelf[];
  analysed: number;
  needed: number;
}

/** The operating system's clock. Mirrors `crates/oxitide-app/src/system_clock.rs`. */
export type SystemClock = "h12" | "h24";

/* The Local analysis (V2-D28, M6 T43). Mirrors `crates/oxitide-app/src/analysis/mod.rs`,
   which serializes snake_case. */

/** Why the analysis is not running: data, the UI words it. */
export type AnalysisPauseReason =
  | "off"
  | "perf"
  | "unavailable"
  | "scan"
  | "playback"
  | "transition"
  | "battery"
  | "playing"
  | "drive";

export interface AnalysisStatus {
  /** Tracks analysed by this build's analysis version. */
  analysed: number;
  /** Tracks whose analysis failed (counted as done by the progress line). */
  failed: number;
  /** Tracks in the Local library. */
  total: number;
  /** Tracks still to analyse whose file is on a drive that is away. */
  away: number;
  /** Tracks neither analysed nor failed whose file is gone although its drive is connected (or that have no location): they wait for a rescan or *Forget missing*. Never counted in `away`. */
  missing: number;
  /** A track is being analysed now. */
  running: boolean;
  /** Why nothing is analysed now; null while running and when everything is done. */
  paused_reason: AnalysisPauseReason | null;
}

/** The analysis status changed (payload: `AnalysisStatus`), at most once a second; held while the window is hidden to the tray. */
export const LOCAL_ANALYSIS_CHANGED_EVENT = "local_analysis_changed";

/* Library notices and backups (V2-D31, V2-D36). These mirror
   `library/admin.rs`, which serializes snake_case. */
/** What opening `library.db` had to do (`get_notices`). */
export type LibraryNotice =
  | { kind: "newer"; found: number; supported: number }
  | { kind: "restored"; reason: string; backup_at: string; set: string }
  | { kind: "lost"; reason: string }
  | { kind: "failed"; message: string };
/** What opening `local.db` had to do when it was rebuilt (`get_notices`). */
export type LocalDbNotice =
  | { kind: "rebuilt_newer"; found: number; supported: number }
  | { kind: "rebuilt_corrupt"; reason: string };
/** The notices the start shows and Settings re-reads (`get_notices`). */
export interface NoticesDto {
  library: LibraryNotice | null;
  local_db: LocalDbNotice | null;
  /** TIDAL is signed out while another source is enabled (V2-D36). */
  tidal_signed_out: boolean;
}

/* The release build's first run (V2 M7, M7-D7). Mirrors `migrate.rs`, which
   serializes snake_case. */
/** What the first run did with the 1.x data, shown once (`get_migration_notice`). */
export interface MigrationNoticeDto {
  /** `taken_back`: 2.0's own data, which 1.x had set aside, is in use again (BK-D5). */
  outcome: "adopted" | "taken_back" | "migrated" | "failed";
  /** Full path of `config.v1-backup-<date>`; null only for a failure before the backup completed. */
  backup_dir: string | null;
  /** RFC 3339 UTC. `adopted`: the preview's `imported_at`; `taken_back`: when 2.0 last wrote the
   *  data that is back; else null. */
  since: string | null;
  /** `taken_back`: how many plays made in 1.x were added; else 0. */
  plays_added: number;
  /** Files left as they were, relative to the data root with `/`. */
  skipped: string[];
}
/** A backup set's row counts, from its manifest. */
export interface BackupCounts {
  favorites: number;
  playlists: number;
  playlist_entries: number;
}
/** The playlist a set was taken before deleting. */
export interface BackupSubject {
  id: string;
  name: string;
}
/** One backup set (BK-D13), newest first. An unreadable set is listed with
 *  `readable: false` and the reason in `problem`. */
export interface BackupSetDto {
  name: string;
  reason: string | null;
  subject: BackupSubject | null;
  /** RFC 3339, UTC. */
  created_at: string | null;
  app_version: string | null;
  counts: BackupCounts | null;
  /** The plays in its history; null when it holds none. */
  plays: number | null;
  bytes: number;
  readable: boolean;
  problem: string | null;
  /** Why it can't be deleted (BK-D15): the newest that restores, from before a problem
   *  that stands, or a folder OxiTide did not make. */
  lock: "newest" | "problem" | "foreign" | null;
  /** Taken after the problem that stands began. */
  after_problem: boolean;
}
/** The Backups section (`library_backups`). */
export interface BackupsDto {
  app_version: string;
  sets: BackupSetDto[];
  /** A problem with the playlists and favorites that stands (BK-D17). `restore_from` names the
   *  newest set from before it that restores. */
  problem: { since: string | null; restore_from: string | null } | null;
  kept_daily: number;
  kept_before_change: number;
}
/** What deleting a set would lose (`library_backup_delete_plan`, BK-D16). */
export interface BackupDeletePlan {
  playlists: number;
  /** The playlists of the set that are nowhere else. */
  last_copies: BackupSubject[];
  /** Where the playlist the set is about still is. `until` is Unix milliseconds. */
  subject: { name: string; here: boolean; until: number | null; other_backups: number } | null;
}
/** What a restore reads: a set, or a copy of the 1.x data, by its folder's name. */
export interface BackupOrigin {
  kind: "set" | "earlier";
  name: string;
}
export interface MissingPlaylist {
  id: string;
  name: string;
  count: number;
}
/** What putting everything back changes (BK-D9). */
export interface RestoreRollback {
  playlists_added: string[];
  playlists_changed: string[];
  playlists_back: string[];
  favorites_added: number;
  favorites_back: number;
  plays_added: number;
  plays_back: number;
  /** The queue's tracks now and in the backup. */
  queue: [number, number] | null;
  settings: number;
  sources: boolean;
  /** `library.db` is not open, so what happens to the playlists is not known. */
  library_closed: boolean;
}
/** What bringing back each part would do now (`library_restore_plan`, BK-D7). */
export interface RestorePlanDto {
  created_at: string | null;
  library:
    | { state: "absent" | "unreadable" | "closed" | "same" | "kept" }
    | { state: "differs"; playlists: MissingPlaylist[]; favorites: number };
  history:
    | { state: "absent" | "unreadable" | "same" }
    | { state: "full"; limit: number }
    | { state: "differs"; plays: number };
  queue: { state: "absent" | "unreadable" | "same" } | { state: "differs"; now: number; then: number };
  settings: { state: "absent" | "unreadable" | "same" } | { state: "differs"; count: number };
  sources:
    | { state: "absent" | "unreadable" | "same" }
    | { state: "differs"; now: number; then: number; folders: boolean };
  /** Null when putting everything back would change nothing, and for 1.x data. */
  rollback: RestoreRollback | null;
  /** The playlist the set was taken before deleting, and where it is now. */
  subject: {
    id: string;
    name: string;
    count: number;
    covers: ArtRef[];
    place: "here" | "deleted" | "gone";
    deleted_at: number | null;
  } | null;
}
/** The parts to bring back (`library_restore_parts`). `playlists` names each playlist. */
export interface BackupChoice {
  playlists: string[];
  favorites: boolean;
  history: boolean;
  queue: boolean;
  settings: boolean;
  sources: boolean;
}
/** A folder of earlier OxiTide data (`earlier_data`, BK-D14). */
export interface EarlierDataDto {
  name: string;
  kind: "v1_copy" | "v2_set_aside";
  at: string | null;
  bytes: number;
  settings: boolean;
  history: boolean;
  queue: boolean;
}
/** What removing a source touched in `library.db` (`remove_source`). `favorites` and
 *  `playlist_entries` are 0 unless `alsoDeleteData` was set; `set` names the backup taken first. */
export interface RemovedSourceDto {
  key: string;
  favorites: number;
  playlist_entries: number;
  set: string | null;
}

/* OxiTide playlists (V2-D21), mirroring `library/playlists.rs`, which serializes
   snake_case. They live in `library.db`; `id` is `oxitide:<uuid>`. */
/** The event every playlist write ends with (`oxitide_playlists_changed`). Its payload is the
 *  playlist's ref, or null when many playlists may have changed (a source's data was removed,
 *  or dangling tracks were forgotten): refresh the list and any open page. */
export const OXITIDE_PLAYLISTS_CHANGED_EVENT = "oxitide_playlists_changed";
/** A playlist's name is trimmed and 1..=200 characters; the backend refuses, never cuts. */
export const OXITIDE_PLAYLIST_NAME_MAX = 200;
/** An OxiTide playlist (`oxitide_playlists`), newest change first. Times are Unix milliseconds. */
export interface OxitidePlaylist {
  id: PlaylistRef;
  name: string;
  description: string;
  created_at: number;
  updated_at: number;
  /** The entries it holds. */
  count: number;
  /** Up to four different covers from its first entries, in position order (the row's mosaic). */
  covers: ArtRef[];
}
/** A playlist in Recently deleted (`oxitide_playlists_deleted`, BK-D18), the latest first.
 *  Times are Unix milliseconds; at `until` it goes for good. */
export interface DeletedPlaylist {
  id: PlaylistRef;
  name: string;
  count: number;
  covers: ArtRef[];
  deleted_at: number;
  until: number;
}
/** One entry of a playlist. `snapshot` is the item as it was added: what the row shows when its
 *  source is off or `track` no longer resolves. */
export interface OxitidePlaylistEntry {
  position: number;
  track: TrackRef;
  snapshot: QueueItem;
  added_at: number;
}
/** A playlist and one page of its entries (`oxitide_playlist`); `entries.total` is its count. */
export interface OxitidePlaylistDetail {
  playlist: OxitidePlaylist;
  entries: Paged<OxitidePlaylistEntry>;
}

/* M3U8 import and export (V2-D22), mirroring `sources/playlist_transfer.rs`. */
/** What `oxitide_playlist_export` wrote: the file's name (never its folder), how many entries
 *  became paths and how many became comments (an entry with no file). */
export interface M3u8ExportReport {
  file_name: string;
  files: number;
  comments: number;
}
/** Why a line of a playlist file did not become a track: a stable code from the backend. */
export type M3u8MissReason =
  | "remote"
  | "url"
  | "path"
  | "not_found"
  | "unsupported"
  | "unreadable"
  | "not_in_library";
/** One line of a playlist file that did not become a track. It names the user's files, so it is
 *  shown to them and never logged. */
export interface M3u8ImportMiss {
  /** The line in the file, counting from 1. */
  line: number;
  /** The `#EXTINF` label, when the file had one. */
  label: string | null;
  /** The line as written. */
  text: string;
  reason: M3u8MissReason;
}
/** What `oxitide_playlist_import` did. `playlist` is null when no entry could be matched: nothing
 *  was created and no backup was taken. */
export interface M3u8ImportReport {
  playlist: OxitidePlaylist | null;
  /** The entries now in the playlist. */
  added: number;
  /** The entries the file listed. */
  total: number;
  misses: M3u8ImportMiss[];
}

/* The shared source shapes and the generic commands (V2-D11 / V2-D12 / V2-D25 /
   V2-D26). These mirror `oxitide-core`'s pinned JSON (`summary.rs`,
   `library.rs`): snake_case, optional fields omitted when absent, never null.
   Nothing calls them yet (M4). */
/** What a source actually serves (core's `AudioFormat`); null when unknown. */
export interface AudioFormat {
  codec: string | null;
  sample_rate: number | null;
  bit_depth: number | null;
  channels: number | null;
  bitrate_kbps: number | null;
}
/** A track as the shared surfaces show it (core's `TrackSummary`). */
export interface TrackSummary {
  track: TrackRef;
  title: string;
  /** The display string: the names already joined for one line. */
  artist: string;
  artists?: ArtistLink[];
  album?: string;
  album_ref?: AlbumRef;
  duration_secs: number;
  art?: ArtRef;
  track_number?: number;
  disc_number?: number;
  year?: number;
  explicit?: boolean;
  format?: AudioFormat;
  /** The best tier a streaming source offers it (TIDAL's catalogue tier, UP-D3). */
  quality?: Quality;
  available: boolean;
}
/** The real format of a TIDAL track played here (`tidal_known_formats`, UP-D4). */
export interface KnownFormat {
  /** The TIDAL track id (a ref's id part). */
  id: string;
  tier: Quality;
  codec?: string | null;
  bit_depth: number;
  sample_rate: number;
}
/** An album in a grid or list (core's `AlbumSummary`). */
export interface AlbumSummary {
  album: AlbumRef;
  title: string;
  artist: string;
  artists?: ArtistLink[];
  year?: number;
  art?: ArtRef;
  track_count?: number;
  compilation: boolean;
}
/** An artist in a list or a name link (core's `ArtistSummary`). */
export interface ArtistSummary {
  artist: ArtistRef;
  name: string;
  art?: ArtRef;
  /** Four album covers standing in for a missing picture (a collage in the grid). */
  covers?: ArtRef[];
}
/** One source's search; every list is present, empty when nothing matched. */
export interface SearchHits {
  tracks: TrackSummary[];
  albums: AlbumSummary[];
  artists: ArtistSummary[];
  /** The genres whose name matched; their tracks are not among `tracks`. */
  genres: GenreHit[];
  /** What the hits are for when nothing has what was typed: the closest name the source holds. */
  corrected?: string;
}
/** A genre of a library, with what each list's `genres` find for it. */
export interface GenreHit {
  name: string;
  tracks: number;
  albums: number;
  /** The artist list with `include_track_artists`. Absent in a search's hits. */
  artists?: number;
}
/** One entry of `search_top`, in registry order (`commands::SourceHits`). */
export interface SourceHits {
  source: string;
  hits: SearchHits;
}
/** A favorite toggle: the ref names the item and the source that handles it. */
export type FavoriteTarget =
  | { kind: "track"; ref: TrackRef }
  | { kind: "album"; ref: AlbumRef }
  | { kind: "artist"; ref: ArtistRef };
/** One source's whole favorite set, by ref (`get_favorite_refs`; core's `FavoriteRefs`). */
export interface FavoriteRefs {
  tracks: TrackRef[];
  albums: AlbumRef[];
  artists: ArtistRef[];
}

/* The generic library reads (V2-D25 / V2-D26 / V2-D41): one set of pages for every source
   with a `Library`. These mirror core's `library.rs` JSON (snake_case; `genre`, `filter`,
   `artist` and `album` omitted when absent). The app clamps a page's `limit` to 1..=200 and
   refuses filter text past 200 characters (`commands.rs`, `LIBRARY_PAGE_MAX` and
   `LIBRARY_TEXT_MAX_CHARS`). Nothing calls them yet (T31). */
/** One window into a result: `limit` items from `offset`. */
export interface Page { offset: number; limit: number }
/** One page plus the size of the whole result, so no second count is needed. */
export interface Paged<T> { items: T[]; total: number }
/** The album grid's order. */
export type AlbumSort = "artist" | "title" | "year" | "recently_added";
/** The track table's order; `year` is album by album in order of release, tracks with no year last. */
export type TrackSort = "title" | "artist" | "album" | "year" | "recently_added";
export type SortDirection = "ascending" | "descending";
/** The album grid's request: order, optional genre, one page. */
export interface AlbumQuery {
  sort: AlbumSort;
  direction: SortDirection;
  /** Only albums with a track that has every one of these genres, by the names `libraryGenres` gives. */
  genres?: string[];
  page: Page;
}
/** The artist list's order: by name (absent), or newest first by the day an artist's first track arrived. */
export type ArtistListSort = "name" | "recently_added";
/** The artist list's request; `include_track_artists` adds featured and track-only artists. */
export interface ArtistQuery {
  include_track_artists: boolean;
  sort?: ArtistListSort;
  /** Only artists with a track that has every one of these genres, by the names `libraryGenres` gives. */
  genres?: string[];
  page: Page;
}
/** The track table's request. Given filters combine: a track matches each one that is set. */
export interface TrackQuery {
  sort: TrackSort;
  direction: SortDirection;
  filter?: string;
  artist?: ArtistRef;
  album?: AlbumRef;
  /** Only tracks that have every one of these genres, by the names `libraryGenres` gives. */
  genres?: string[];
  page: Page;
}
/** One album page: its summary and its tracks in album order. */
export interface AlbumDetail { album: AlbumSummary; tracks: TrackSummary[] }
/** One artist page: its summary and its albums (its tracks are paged with `TrackQuery.artist`). */
export interface ArtistDetail { artist: ArtistSummary; albums: AlbumSummary[] }
/** One row of the folder browser: a folder to open, or a track to play (tagged by `kind`). */
export type FolderEntry =
  | {
      kind: "folder";
      id: string;
      name: string;
      /** What it holds, its subfolders included, when the source knows. */
      tracks?: number;
      duration_secs?: number;
      art?: ArtRef;
      /** Its four most used covers, most used first, for a collage; absent with fewer. */
      covers?: ArtRef[];
      /** The album, when every track in the folder is on that one. */
      album?: AlbumRef;
    }
  | ({ kind: "track" } & TrackSummary);

/* Phone-remote wire types (camelCase; `remote/events.rs`). The phone page
   imports these type-only. */
export interface RemoteTrack {
  trackId: TrackRef;
  title: string;
  artist: string;
  album: string;
  cover?: ArtRef | null;
  durationSecs: number;
  explicit?: boolean | null;
  audioQuality?: Quality | null;
}
export interface RemoteStream {
  codec?: string | null;
  sampleRate: number;
  bitDepth: number;
  bitrateKbps?: number | null;
}
export interface RemoteState {
  loggedIn: boolean;
  playing: boolean;
  buffering: boolean;
  current: RemoteTrack | null;
  currentIndex: number | null;
  positionMs: number;
  durationMs: number;
  /** What the volume control shows: 100% while `volumeFixed`. */
  volume: number;
  /** Exclusive output on the PC plays at 100% and the device sets the
   *  level: the phone locks its volume control. Optional for older PCs. */
  volumeFixed?: boolean;
  shuffle: boolean;
  repeat: RepeatMode;
  queueLen: number;
  queueRev: number;
  stream: RemoteStream | null;
  bitPerfect: boolean;
  dspStages: string[];
  /** The TIDAL Connect device playing the queue, by name; null (or absent from an
   *  older PC) while not casting. */
  castDevice?: string | null;
  /// Whether *Play on* has anything to offer: "Show Connect devices" is on and the PC
  /// knows a device. Answered without a browse; absent from an older PC.
  castAvailable?: boolean;
}
export interface RemoteQueuePage {
  items: QueueItem[];
  total: number;
  offset: number;
  limit: number;
  currentIndex: number | null;
  queueRev: number;
}
export type DeckFace = "transport" | "cd" | "display";
export type MeterStyle = "needles" | "bars" | "led" | "spectrum";
export type LampColor = "amber" | "blue" | "green" | "red" | "white" | "cover";
export type AnalyzerStyle = "auto" | "spectrum" | "recorder" | "tuner" | "eq";
/** Hi-Fi Rack options (`[rack]`, Track 9.5). */
export interface RackSettings {
  deck_face: DeckFace;
  meters: MeterStyle;
  analyzer: AnalyzerStyle;
  lamp: LampColor;
  eq_unit: boolean;
  /** Percent, 40–100. */
  lamp_brightness: number;
}
/** One `level_frame` event: linear peaks/RMS (1 = full scale), bands in dBFS. */
export interface LevelFrame {
  peak: [number, number];
  rms: [number, number];
  bands: number[];
}
export const LEVEL_FRAME_EVENT = "level_frame";
/// Tempo and phase of the playing track from local analysis (CatJam). Times
/// are track positions; `bpm` is null when the beat is not clear enough.
export interface BeatClock {
  track_id: TrackRef;
  bpm: number | null;
  period_ms: number;
  anchor_ms: number;
  confidence: number;
}
export type EngineEvent =
  | ({ type: "state" } & StateEvent)
  | { type: "now_playing"; item: QueueItem | null }
  // lead_ms: how far position_ms runs ahead of what is heard (output buffering).
  | { type: "position"; position_ms: number; duration_ms: number; lead_ms: number }
  | ({ type: "beat" } & BeatClock)
  | { type: "error"; code: string; message: string };

export const AUTH_SUCCESS_EVENT = "auth://success";
export const AUTH_ERROR_EVENT = "auth://error";
export const SCROBBLE_STATUS_EVENT = "scrobble://status";
export const SCROBBLE_AUTH_ERROR_EVENT = "scrobble://auth-error";
export const SCROBBLE_SCROBBLED_EVENT = "scrobble://scrobbled";

export function trackToQueueItem(t: Track): QueueItem {
  return {
    track_id: tidalDtoRef(t.id),
    title: t.title,
    artist: t.artists.map((a) => a.name).join(", "),
    album: t.album?.title ?? "",
    duration_secs: t.duration,
    cover: artRefFromLegacy(t.album?.cover),
    artist_refs: t.artists.map((a) => ({ ref: tidalDtoRef(a.id), name: a.name })),
    album_id: t.album ? tidalDtoRef(t.album.id) : null,
  };
}

export function historyToQueueItem(entry: HistoryEntry): QueueItem {
  return {
    track_id: entry.track_id,
    title: entry.title,
    artist: entry.artist,
    album: entry.album,
    duration_secs: entry.duration_secs,
    cover: entry.cover ?? null,
    artist_refs: entry.artist_refs,
    album_id: entry.album_id ?? null,
  };
}

/// Split an `automix_render` payload: `[u32 LE header length][JSON][WAV]`.
export function parseReplay(buffer: ArrayBuffer): TransitionReplay {
  const length = new DataView(buffer).getUint32(0, true);
  const header = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, 4, length)));
  return {
    report: header.report,
    overlap_start_ms: header.overlap_start_ms,
    overlap_end_ms: header.overlap_end_ms,
    wav: new Blob([new Uint8Array(buffer, 4 + length)], { type: "audio/wav" }),
  };
}

export const api = {
  authBegin: (mode: "deep" | "paste" = "deep") =>
    invoke<{ url: string }>("auth_begin", { mode }),
  authComplete: (redirectUrl: string) => invoke<SessionInfoDto>("auth_complete", { redirectUrl }),
  authTakeResult: () => invoke<SessionInfoDto | null>("auth_take_result"),
  authStatus: () => invoke<boolean>("auth_status"),
  authRestore: () => invoke<SessionInfoDto | null>("auth_restore"),
  authLogout: () => invoke<void>("auth_logout"),
  getKeyringStatus: () => invoke<KeyringStatus>("get_keyring_status"),
  getHome: () => invoke<PageSection[]>("get_home"),
  getExplore: () => invoke<PageSection[]>("get_explore"),
  getPage: (path: string) => invoke<PageSection[]>("get_page", { path }),
  getFeed: () => invoke<FeedActivity[]>("get_feed"),
  getFavoriteMixes: () => invoke<Mix[]>("get_favorite_mixes"),
  getMix: (id: string) => invoke<MixDetail>("get_mix", { id }),
  getForYou: () => invoke<PageSection[]>("get_for_you"),
  getHomeExtras: () => invoke<HomeExtras>("get_home_extras"),
  getHistoryMixes: () => invoke<PageItem[]>("get_history_mixes"),
  getTrackRadio: (trackId: number) => invoke<Track[]>("get_track_radio", { trackId }),
  getArtistRadio: (artistId: number) => invoke<Track[]>("get_artist_radio", { artistId }),
  getSimilarArtists: (artistId: number) => invoke<Artist[]>("get_similar_artists", { artistId }),
  getArtistProfile: (id: number) => invoke<ArtistProfile>("get_artist_profile", { id }),
  getArtistTopTracks: (artistId: number, limit: number) =>
    invoke<Track[]>("get_artist_top_tracks", { artistId, limit }),
  getArtistTopTracksPage: (artistId: number, offset: number, limit: number) =>
    invoke<TrackPage>("get_artist_top_tracks_page", { artistId, offset, limit }),
  getArtistAlbums: (artistId: number, filter: ArtistDiscography, limit: number, offset: number) =>
    invoke<Album[]>("get_artist_albums", { artistId, filter, limit, offset }),
  getArtistAlbumsAll: (artistId: number, filter: ArtistDiscography) =>
    invoke<Album[]>("get_artist_albums_all", { artistId, filter }),
  getArtistPage: (artistId: number) => invoke<PageSection[]>("get_artist_page", { artistId }),
  openExternal: (url: string) => invoke<void>("open_external", { url }),
  getLyrics: (trackId: TrackRef, title: string, artist: string, album: string, durationSecs: number) =>
    invoke<LyricsDto | null>("get_lyrics", { trackId, title, artist, album, durationSecs }),
  getScrobbleStatus: () => invoke<ScrobbleStatusDto>("get_scrobble_status"),
  lastfmBeginAuth: () => invoke<string>("lastfm_begin_auth"),
  lastfmCompleteAuth: () => invoke<ScrobbleStatusDto>("lastfm_complete_auth"),
  lastfmCancelAuth: () => invoke<void>("lastfm_cancel_auth"),
  lastfmDisconnect: () => invoke<void>("lastfm_disconnect"),
  listenbrainzConnect: (token: string) =>
    invoke<ScrobbleStatusDto>("listenbrainz_connect", { token }),
  listenbrainzDisconnect: () => invoke<void>("listenbrainz_disconnect"),
  setScrobbleEnabled: (service: ScrobbleServiceId, enabled: boolean) =>
    invoke<void>("set_scrobble_enabled", { service, enabled }),
  getCollectionItems: (folderId = "root", order?: string) =>
    invoke<CollectionEntry[]>("get_collection_items", { folderId, order: order ?? null }),
  createFolder: (name: string, parentId = "root") =>
    invoke<CollectionFolder>("create_folder", { name, parentId }),
  renameFolder: (id: string, name: string) => invoke<void>("rename_folder", { id, name }),
  removeCollectionEntry: (kind: "folder" | "playlist", id: string) =>
    invoke<void>("remove_collection_entry", { kind, id }),
  movePlaylistsToFolder: (ids: string[], folderId: string) =>
    invoke<void>("move_playlists_to_folder", { ids, folderId }),
  getPurchases: () => invoke<PageItem[]>("get_purchases"),
  getAlbum: (id: number) => invoke<Album>("get_album", { id }),
  getAlbumTracks: (id: number) => invoke<Track[]>("get_album_tracks", { id }),
  getAlbumInfo: (id: number) => invoke<AlbumInfo>("get_album_info", { id }),
  getTrack: (id: number) => invoke<Track>("get_track", { id }),
  getTrackCredits: (id: number) => invoke<TrackCredits>("get_track_credits", { id }),
  getPlaylist: (id: string) => invoke<Playlist>("get_playlist", { id }),
  getPlaylistTracks: (id: string) => invoke<Track[]>("get_playlist_tracks", { id }),
  getArtist: (id: number) => invoke<Artist>("get_artist", { id }),
  search: (query: string) => invoke<SearchResults>("search", { query }),
  /// One 50-item page of a single result type; the other groups are empty.
  searchType: (query: string, kind: SearchKind, offset: number) =>
    invoke<SearchResults>("search_type", { query, kind, offset }),
  getFavoriteTracks: () => invoke<Track[]>("get_favorite_tracks"),
  getFavoriteAlbums: () => invoke<Album[]>("get_favorite_albums"),
  getFavoriteArtists: () => invoke<Artist[]>("get_favorite_artists"),
  getMyProfile: () => invoke<UserProfile | null>("get_my_profile"),
  getUserPublicPlaylists: (userId: number) => invoke<Playlist[]>("get_user_public_playlists", { userId }),
  getEditableProfile: () => invoke<EditableProfile>("get_editable_profile"),
  updateMyProfile: (edit: ProfileEdit, bio: string | null) =>
    invoke<EditableProfile>("update_my_profile", { edit, bio }),
  /// Answers the URL of the file the app shows, when TIDAL lists one.
  uploadMyProfileArt: (art: ProfileArt, imageBase64: string) =>
    invoke<string | null>("upload_my_profile_art", { art, imageBase64 }),
  removeMyProfileArt: (art: ProfileArt) => invoke<void>("remove_my_profile_art", { art }),
  getUserPlaylists: () => invoke<Playlist[]>("get_user_playlists"),
  createPlaylist: (name: string, description: string) =>
    invoke<Playlist>("create_playlist", { name, description }),
  setPlaylistPublic: (id: string, isPublic: boolean) =>
    invoke<void>("set_playlist_public", { id, isPublic }),
  renamePlaylist: (id: string, title: string, description: string) =>
    invoke<void>("rename_playlist", { id, title, description }),
  deletePlaylist: (id: string) => invoke<void>("delete_playlist", { id }),
  addPlaylistTracks: (id: string, trackIds: number[], allowDuplicates: boolean) =>
    invoke<number[]>("add_playlist_tracks", { id, trackIds, allowDuplicates }),
  removePlaylistItems: (id: string, indices: number[]) =>
    invoke<void>("remove_playlist_items", { id, indices }),
  /// Undo of `removePlaylistItems`: rows as they were before the removal.
  restorePlaylistItems: (id: string, rows: { index: number; track_id: number }[]) =>
    invoke<void>("restore_playlist_items", { id, rows }),
  movePlaylistItems: (id: string, indices: number[], toIndex: number) =>
    invoke<void>("move_playlist_items", { id, indices, toIndex }),
  getFavoriteTracksPage: (offset: number, limit: number) =>
    invoke<TrackPage>("get_favorite_tracks_page", { offset, limit }),
  getPlaylistTracksPage: (id: string, offset: number, limit: number) =>
    invoke<TrackPage>("get_playlist_tracks_page", { id, offset, limit }),
  getFavoriteIds: () => invoke<FavoriteIds>("get_favorite_ids"),
  getSaveForLaterIds: () => invoke<LaterIds>("get_save_for_later_ids"),
  getSaveForLaterPage: (cursor?: string | null) =>
    invoke<LaterPage>("get_save_for_later_page", { cursor: cursor ?? null }),
  setSaveForLater: (kind: LaterKind, id: string, saved: boolean) =>
    invoke<void>("set_save_for_later", { kind, id, saved }),
  playlistInvite: (uuid: string, renew = false) =>
    invoke<PlaylistInvite>("playlist_invite", { uuid, renew }),
  playlistMembers: (uuid: string) => invoke<PlaylistMember[]>("playlist_members", { uuid }),
  setFavoriteTrack: (trackId: number, favorite: boolean) =>
    invoke<void>("set_favorite_track", { trackId, favorite }),
  setFavoriteAlbum: (albumId: number, favorite: boolean) =>
    invoke<void>("set_favorite_album", { albumId, favorite }),
  setFavoriteArtist: (artistId: number, favorite: boolean) =>
    invoke<void>("set_favorite_artist", { artistId, favorite }),
  // Track changes the user asks for are announced to screen readers (A-4).
  /// A new context: with shuffle on, the start track plays first and the
  /// rest is shuffled. A jump within the current queue is `queueJump`.
  /// Resolves to the context the play started (for `queueExtendContext`).
  playTracks: (items: QueueItem[], start: number, shuffle = false) =>
    userPlay(() => invoke<number>("play_tracks", { items, start, shuffle })),
  /// Add the rest of a context a play started from the rows it had loaded.
  /// Resolves to false when another play, a restore or a clear had replaced
  /// `context` (queue edits keep it).
  queueExtendContext: (items: QueueItem[], context: number) =>
    invoke<boolean>("queue_extend_context", { items, context }),
  /// Play the queue's own item at `start`, keeping the queue's order even
  /// with shuffle on (the queue rail, Up next, the changer slots).
  queueJump: (queue: QueueItem[], start: number) =>
    userPlay(() =>
      invoke<number>("play_tracks", { items: queue, start, shuffle: false, keepOrder: true }),
    ),
  playTrackIds: (ids: number[], start: number, shuffle = false) =>
    userPlay(() => invoke<void>("play_track_ids", { ids, start, shuffle })),
  playPageItems: (items: PageTrackInput[], start: number, shuffle = false) =>
    userPlay(() => invoke<void>("play_page_items", { items, start, shuffle })),
  playPause: () => invoke<void>("play_pause"),
  retry: () => invoke<void>("retry"),
  next: () => userTrackChange(() => invoke<void>("next")),
  prev: () => userTrackChange(() => invoke<void>("prev")),
  seek: (positionMs: number) => invoke<void>("seek", { positionMs }),
  setVolume: (volume: number, persist = false) => invoke<void>("set_volume", { volume, persist }),
  fadeAndPause: (durationMs: number) => invoke<void>("fade_and_pause", { durationMs }),
  setShuffle: (enabled: boolean) => invoke<void>("set_shuffle", { enabled }),
  setRepeat: (mode: RepeatMode) => invoke<void>("set_repeat", { mode }),
  queueReorder: (from: number, to: number) => invoke<void>("queue_reorder", { from, to }),
  queueRemove: (index: number) => invoke<void>("queue_remove", { index }),
  queueAdd: (items: QueueItem[]) => invoke<void>("queue_add", { items }),
  queuePlayNext: (items: QueueItem[]) => invoke<void>("queue_play_next", { items }),
  /// Insert at queue slot `index` (before the item there; past the end appends).
  queueInsert: (index: number, items: QueueItem[]) => invoke<void>("queue_insert", { index, items }),
  queueClear: () => invoke<void>("queue_clear"),
  getPlaybackState: () => invoke<PlaybackState>("get_playback_state"),
  getRestoredSession: () => invoke<RestoredSession | null>("get_restored_session"),
  restoreSession: (
    items: QueueItem[],
    start: number,
    positionMs: number,
    shuffle: boolean,
    repeat: RepeatMode,
  ) => invoke<void>("restore_session", { items, start, positionMs, shuffle, repeat }),
  setPlaySource: (id: PlaylistRef | null, from: PlayFromDto | null) =>
    invoke<void>("set_play_source", { id, from }),
  getHistoryPage: (offset: number, limit: number) =>
    invoke<HistoryPage>("get_history_page", { offset, limit }),
  getStats: (offsetMinutes: number) => invoke<Stats>("get_stats", { offsetMinutes }),
  /** An artist's most played tracks from the play history, most plays first (empty with it off). */
  getArtistTopPlays: (artist: ArtistRef, limit: number) =>
    invoke<StatsTopTrack[]>("get_artist_top_plays", { artist, limit }),
  clearHistory: () => invoke<void>("clear_history"),
  setHistoryEnabled: (enabled: boolean) => invoke<void>("set_history_enabled", { enabled }),
  setHistoryMaxEntries: (maxEntries: number) =>
    invoke<void>("set_history_max_entries", { maxEntries }),
  getTrackFlags: (ids: number[]) => invoke<TrackFlag[]>("get_track_flags", { ids }),
  getPlayCounts: (ids: TrackRef[]) => invoke<PlayCount[]>("get_play_counts", { ids }),
  getAlbumReleaseDates: (ids: number[]) =>
    invoke<AlbumDate[]>("get_album_release_dates", { ids }),
  setBlockExplicit: (enabled: boolean) => invoke<void>("set_block_explicit", { enabled }),
  setAutoplay: (enabled: boolean) => invoke<void>("set_autoplay", { enabled }),
  setBlockAi: (enabled: boolean) => invoke<void>("set_block_ai", { enabled }),
  setShowLabels: (enabled: boolean) => invoke<void>("set_show_labels", { enabled }),
  applyContentFilters: (scope: "explicit" | "ai") =>
    invoke<void>("apply_content_filters", { scope }),
  getOutputDevices: () => invoke<OutputDeviceList>("get_output_devices"),
  setOutputDevice: (deviceId: string) => invoke<void>("set_output_device", { deviceId }),
  setDeviceMode: (deviceId: string, mode: OutputMode) => invoke<void>("set_device_mode", { deviceId, mode }),
  setDevicePrefs: (deviceId: string, patch: DevicePrefsPatch) =>
    invoke<void>("set_device_prefs", { deviceId, patch }),
  setDeviceIcons: (enabled: boolean) => invoke<void>("set_device_icons", { enabled }),
  moveDevicePrefs: (from: string, to: string) => invoke<void>("move_device_prefs", { from, to }),
  setPreferredQuality: (quality: Quality) => invoke<void>("set_preferred_quality", { quality }),
  setExclusiveFallback: (mode: "shared" | "warn_only") => invoke<void>("set_exclusive_fallback", { mode }),
  setExclusiveVolumeWarning: (enabled: boolean) => invoke<void>("set_exclusive_volume_warning", { enabled }),
  getAudioStatus: () => invoke<AudioStatus>("get_audio_status"),
  setDspSettings: (settings: DspSettings) =>
    invoke<DspSettings>("set_dsp_settings", { settings }),
  automixRender: async (style: TransitionStyle) =>
    parseReplay(await invoke<ArrayBuffer>("automix_render", { style })),
  getPerfSnapshot: () => invoke<PerfSnapshot>("get_perf_snapshot"),
  perfMark: (name: string) => invoke<void>("perf_mark", { name }),
  perfSubmitUiMetrics: (metrics: Record<string, unknown>) =>
    invoke<void>("perf_submit_ui_metrics", { metrics }),
  perfQueueBuild: (items: QueueItem[]) => invoke<void>("perf_queue_build", { items, start: 0 }),
  getConfig: () => invoke<Config>("get_config"),
  getSources: () => invoke<SourceInfo[]>("get_sources"),
  getAppGate: () => invoke<AppGate>("get_app_gate"),
  /** False in a preview build: no `tidal://` scheme, so sign-in is paste-back only (V2-D4). */
  authDeepLinkAvailable: () => invoke<boolean>("auth_deep_link_available"),
  /** Marks onboarding finished (`[ui] onboarded`), so the start gate stops asking. */
  finishOnboarding: () => invoke<void>("finish_onboarding"),
  /** Summaries in input order; null for an unknown or disabled source's ref. */
  getTrackSummaries: (refs: TrackRef[]) =>
    invoke<(TrackSummary | null)[]>("get_track_summaries", { refs }),
  /** One named source's search; an unknown, disabled or searchless source errors. */
  searchSource: (source: string, query: string, limit: number) =>
    invoke<SearchHits>("search_source", { source, query, limit }),
  /** Every enabled source with search, concurrently, in registry order. */
  searchTop: (query: string, limit: number) =>
    invoke<SourceHits[]>("search_top", { query, limit }),
  setFavorite: (item: FavoriteTarget, favorite: boolean) =>
    invoke<void>("set_favorite", { item, favorite }),
  getFavoriteRefs: (source: string) =>
    invoke<FavoriteRefs>("get_favorite_refs", { source }),
  /** One page of a source's albums; an unknown, disabled or library-less source errors. */
  libraryAlbums: (source: string, query: AlbumQuery) =>
    invoke<Paged<AlbumSummary>>("library_albums", { source, query }),
  libraryArtists: (source: string, query: ArtistQuery) =>
    invoke<Paged<ArtistSummary>>("library_artists", { source, query }),
  libraryTracks: (source: string, query: TrackQuery) =>
    invoke<Paged<TrackSummary>>("library_tracks", { source, query }),
  /** The library's genres by name; with `within`, those of the tracks that have all of these. */
  libraryGenres: (source: string, within: readonly string[] = []) =>
    invoke<GenreHit[]>("library_genres", { source, within }),
  /** One page of a folder's entries; `id` null lists the source's roots. */
  libraryFolder: (source: string, id: string | null, page: Page) =>
    invoke<Paged<FolderEntry>>("library_folder", { source, id, page }),
  libraryAlbum: (album: AlbumRef) => invoke<AlbumDetail>("library_album", { album }),
  libraryArtist: (artist: ArtistRef) => invoke<ArtistDetail>("library_artist", { artist }),
  /** Refused when it would disable the last enabled source. */
  setSourceEnabled: (key: string, enabled: boolean) =>
    invoke<SourceInfo[]>("set_source_enabled", { key, enabled }),
  /** Refused unless `keys` names each source exactly once. */
  setSourceOrder: (keys: string[]) => invoke<SourceInfo[]>("set_source_order", { keys }),
  /** Refused unless `key` names an enabled source. */
  setDefaultSource: (key: string) => invoke<SourceInfo[]>("set_default_source", { key }),
  /** Opens the native folder dialog (run in Rust); null when it is cancelled. A network
   *  share or a folder that overlaps a configured one is refused with its name. */
  localAddFolder: () => invoke<LocalRootDto | null>("local_add_folder"),
  /** The library folders with their state and indexed file counts. */
  localRoots: () => invoke<LocalRootDto[]>("local_roots"),
  /** Removes a library folder by its `id`; its locations leave the index. */
  localRemoveRoot: (id: string) => invoke<void>("local_remove_root", { id }),
  /** Queues a rescan of every library folder. */
  localRescan: () => invoke<void>("local_rescan"),
  /** Removes the unavailable locations and the tracks left with none. With `alsoDangling`,
   *  the Local favorites whose item is then gone go too, after a backup set; refused while a
   *  library folder's drive is away. */
  localForgetMissing: (alsoDangling: boolean) =>
    invoke<LocalForgetDto>("local_forget_missing", { alsoDangling }),
  /** The notices at start and on demand: memory only, no file is read. */
  getNotices: () => invoke<NoticesDto>("get_notices"),
  /** Accepts the `library.db` warning: its marker goes, and the notice stays hidden this session. */
  libraryDismissWarning: () => invoke<void>("library_dismiss_warning"),
  /** The first run's notice (M7-D7); null for a fresh install, no first run yet, or one already dismissed. */
  getMigrationNotice: () => invoke<MigrationNoticeDto | null>("get_migration_notice"),
  /** Records the notice as dismissed in `migration.json` (a failure's notice can come back next start). */
  dismissMigrationNotice: () => invoke<void>("dismiss_migration_notice"),
  /** Every backup set, newest first; an unreadable one is listed with `readable: false`. */
  libraryBackups: () => invoke<BackupsDto>("library_backups"),
  /** *Back up now*: a set that stays until the user deletes it. Resolves to its name. */
  libraryBackupNow: () => invoke<string>("library_backup_now"),
  /** Shows a set in the file manager; without one, opens the backups folder. */
  libraryBackupFolder: (set?: string) => invoke<void>("library_backup_folder", { set }),
  libraryBackupDeletePlan: (set: string) => invoke<BackupDeletePlan>("library_backup_delete_plan", { set }),
  libraryBackupDelete: (set: string) => invoke<void>("library_backup_delete", { set }),
  /** What bringing back each part would do now. Changes nothing. */
  libraryRestorePlan: (origin: BackupOrigin) => invoke<RestorePlanDto>("library_restore_plan", { origin }),
  /** Brings parts back after a backup of the data as it is. With the queue, settings or sources
   *  among them the app restarts, so the call does not answer. */
  libraryRestoreParts: (origin: BackupOrigin, choice: BackupChoice) =>
    invoke<void>("library_restore_parts", { origin, choice }),
  /** Puts everything back as it was in a set and restarts the app, so the call only answers when
   *  that failed. */
  libraryRestore: (set: string) => invoke<void>("library_restore", { set }),
  earlierData: () => invoke<EarlierDataDto[]>("earlier_data"),
  earlierDataFolder: (name: string) => invoke<void>("earlier_data_folder", { name }),
  earlierDataDelete: (name: string) => invoke<void>("earlier_data_delete", { name }),
  /** Removes a source: disabled, and its own state cleared (TIDAL signs out; Local releases and
   *  deletes its index and forgets its folders). Refused for the last enabled source. Its
   *  favorites and playlist entries stay unless `alsoDeleteData`, which takes a backup first. */
  removeSource: (key: string, alsoDeleteData: boolean) =>
    invoke<RemovedSourceDto>("remove_source", { key, alsoDeleteData }),
  /** Every OxiTide playlist, the most recently changed first. */
  oxitidePlaylists: () => invoke<OxitidePlaylist[]>("oxitide_playlists"),
  /** One playlist and a page of its entries; the backend clamps `limit` to 1..=200. Refused for a
   *  ref that is not an `oxitide:` playlist or names none. */
  oxitidePlaylist: (id: PlaylistRef, page: { offset: number; limit: number }) =>
    invoke<OxitidePlaylistDetail>("oxitide_playlist", { id, page }),
  /** Creates a playlist; `items` become its entries in order. The name is trimmed and refused
   *  when empty or over 200 characters. */
  oxitidePlaylistCreate: (name: string, description: string, items?: QueueItem[]) =>
    invoke<OxitidePlaylist>("oxitide_playlist_create", { name, description, items }),
  /** Renames and/or re-describes a playlist; a part left out stays as it is. */
  oxitidePlaylistUpdate: (id: PlaylistRef, name?: string, description?: string) =>
    invoke<OxitidePlaylist>("oxitide_playlist_update", { id, name, description }),
  /** Deletes a playlist after the backend took a `playlist-delete` backup set; resolves to the
   *  set's name. Nothing is deleted when the set cannot be taken. */
  oxitidePlaylistDelete: (id: PlaylistRef) => invoke<string>("oxitide_playlist_delete", { id }),
  oxitidePlaylistsDeleted: () => invoke<DeletedPlaylist[]>("oxitide_playlists_deleted"),
  /** Brings a playlist back from Recently deleted, the same one with its tracks. */
  oxitidePlaylistUndelete: (id: PlaylistRef) => invoke<OxitidePlaylist>("oxitide_playlist_undelete", { id }),
  oxitidePlaylistDeleteForGood: (id: PlaylistRef) => invoke<void>("oxitide_playlist_delete_for_good", { id }),
  /** Adds items at `position` (the end when left out); the entries from there on move down. */
  oxitidePlaylistAdd: (id: PlaylistRef, items: QueueItem[], position?: number) =>
    invoke<OxitidePlaylist>("oxitide_playlist_add", { id, items, position }),
  /** Removes the entries at `positions`, as last read; one that is not in the playlist refuses all. */
  oxitidePlaylistRemove: (id: PlaylistRef, positions: number[]) =>
    invoke<OxitidePlaylist>("oxitide_playlist_remove", { id, positions }),
  /** Moves the entry at `from` so it ends at `to`; the entries between shift by one. */
  oxitidePlaylistMove: (id: PlaylistRef, from: number, to: number) =>
    invoke<OxitidePlaylist>("oxitide_playlist_move", { id, from, to }),
  /** Writes the playlist as an M3U8 file the user picks in a native *Save as* dialog; null when
   *  it is cancelled. The webview never names a path. */
  oxitidePlaylistExport: (id: PlaylistRef) =>
    invoke<M3u8ExportReport | null>("oxitide_playlist_export", { id }),
  /** Reads an M3U8 file the user picks in a native *Open* dialog into a new playlist; null when it
   *  is cancelled. A backup set is taken first. */
  oxitidePlaylistImport: () => invoke<M3u8ImportReport | null>("oxitide_playlist_import"),
  /** Saves whether a folder image is preferred over an embedded cover, and queues a scan that applies it. */
  localPreferFolderArt: (on: boolean) => invoke<void>("local_prefer_folder_art", { on }),
  /** Saves *Artist pictures from TIDAL* (V2-D44); off forgets the pictures it found.
   *  `local_art_changed` follows once the job has looked them up or forgotten them. */
  localFetchArtistPictures: (on: boolean) => invoke<void>("local_fetch_artist_pictures", { on }),
  /** Saves *Missing covers from MusicBrainz* (V2-D44); off deletes the covers it downloaded. */
  localFetchMissingCovers: (on: boolean) => invoke<void>("local_fetch_missing_covers", { on }),
  /** The Local analysis's progress and state (memory only). */
  localAnalysisStatus: () => invoke<AnalysisStatus>("local_analysis_status"),
  /** Saves *Analyse library*; off stops the job, the stored analyses stay in use. */
  localAnalysis: (on: boolean) => invoke<void>("local_analysis", { on }),
  /** Saves *Pause analysis while playing*. */
  localAnalysisPauseWhilePlaying: (on: boolean) =>
    invoke<void>("local_analysis_pause_while_playing", { on }),
  /** Saves *Tracks analysed at once* (1, 2 or 4; another value is stored as the offered one below it). */
  localAnalysisTracksAtOnce: (count: number) =>
    invoke<void>("local_analysis_tracks_at_once", { count }),
  /** Marks a folder row's drive (`volume_id`) to be read beside playback, or clears the mark. Setting it needs a library folder on that drive. Desktop only. */
  localReadBesidePlayback: (volumeId: string, on: boolean) =>
    invoke<void>("local_read_beside_playback", { volumeId, on }),
  /** A local track's file: its path while its drive is connected, the drive's label and badge,
   *  and the format, size, duration and copies from the index. */
  localTrackFile: (track: TrackRef) => invoke<LocalTrackFile>("local_track_file", { track }),
  /** Reveals a local track's file in the file manager; refused by name while its drive is away. */
  localShowInFolder: (track: TrackRef) => invoke<void>("local_show_in_folder", { track }),
  /** The full tag set of local tracks, read from their files. A track that cannot be read is an
   *  entry with an `error`, never a failed call. */
  localTagsRead: (refs: TrackRef[]) => invoke<LocalTags[]>("local_tags_read", { refs }),
  /** Shows the native image dialog from Rust; `null` when it was cancelled. */
  localTagsPickCover: () => invoke<PickedCover | null>("local_tags_pick_cover"),
  /** Writes a job, file by file, answering after the last (see `LOCAL_TAGS_PROGRESS_EVENT`).
   *  Refusals are `"<code>: <message>"`: `busy`, `cover_expired`, `invalid`, … */
  localTagsWrite: (job: string, edits: TagEdit[]) => invoke<TagReport>("local_tags_write", { job, edits }),
  /** Puts the copy a failed write kept back under the original's name. */
  localTagsRestore: (track: TrackRef) => invoke<TagRestored>("local_tags_restore", { track }),
  /** The tag-health issues of the Local library (cached; the first call computes them), each
   *  with its one-click fix when there is one. Empty with Local off. Writes nothing. */
  localTagHealth: () => invoke<TagHealth>("local_tag_health"),
  /** The tags of local tracks as the index has them, without opening a file (`localTagsRead`
   *  reads the files). A track not in the index is left out. */
  localTagsIndexed: (refs: TrackRef[]) => invoke<IndexedTags[]>("local_tags_indexed", { refs }),
  /** Sets an issue aside (stored in `library.db`, so it is backed up). */
  localTagHealthIgnore: (subject: string, kind: TagHealthKind) =>
    invoke<void>("local_tag_health_ignore", { subject, kind }),
  /** Takes an issue off the ignored list. */
  localTagHealthUnignore: (subject: string, kind: TagHealthKind) =>
    invoke<void>("local_tag_health_unignore", { subject, kind }),
  /** The shelves the Local library and play history earn today (a TIDAL play counts for the
   *  library's own copy of the song), in Home's order, then the artist mixes. Empty with
   *  Local off or not set up; a shelf below its minimum is not listed. Also on the phone. */
  localMixes: () => invoke<LocalMixShelf[]>("local_mixes"),
  /** One mix and a page of its tracks (limit clamped to 1..=200). `order` defaults to the day's;
   *  `"flow"` flow-orders the whole mix, then pages it. A string that is not a mix today is
   *  refused. A sound mix id (`similar:…`, `flow:…`) answers a sound kind at runtime; T48 merges
   *  the kinds. Also on the phone. */
  localMix: (id: string, page: Page, order?: LocalMixOrder) =>
    invoke<LocalMixPage>("local_mix", order === undefined ? { id, page } : { id, page, order }),
  /** A local artist's *Artist mix* (least played first). An artist with fewer than three tracks
   *  has `mix.track_count` 0. Also on the phone. */
  localArtistMix: (artistRef: ArtistRef, page: Page) =>
    invoke<LocalMixPage>("local_artist_mix", { artistRef, page }),
  /** *Similar vibe* of a local track: the seed first, then its nearest analysed tracks in flow
   *  order (at most 50). An empty page carries a `reason`; a seed no longer in the library, or
   *  a ref of another source, is refused. Also on the phone. */
  localSimilarMix: (trackRef: TrackRef, page: Page) =>
    invoke<LocalMixPage>("local_similar_mix", { trackRef, page }),
  /** Home's sound shelves and the analysed count. Re-read on `local_analysis_changed` and
   *  `local_mixes_changed`. Also on the phone. */
  localSoundMixes: () => invoke<LocalSoundMixes>("local_sound_mixes"),
  /** Saves the hour (0 to 23, local time) the local mixes' day starts at; the shelves are
   *  re-made and `local_mixes_changed` follows. */
  localMixesDayStart: (hour: number) => invoke<void>("local_mixes_day_start", { hour }),
  /** The operating system's 12- or 24-hour choice; null when it cannot be read
   *  (`lib/clock.svelte.ts` keeps it for every clock time shown). */
  systemClock: () => invoke<SystemClock | null>("system_clock"),
  setAllowFallback: (enabled: boolean) => invoke<void>("set_allow_fallback", { enabled }),
  setQualityDisplay: (mode: "compact" | "detailed") =>
    invoke<void>("set_quality_display", { mode }),
  /// The search scope picked last: "all" or a source key (UP-D1).
  setSearchScope: (scope: string) => invoke<void>("set_search_scope", { scope }),
  /// One in-app shortcut's keys (null: its default), and another action's keys
  /// changed in the same write (UP-D2).
  setShortcut: (action: string, keys: string[] | null, replace: [string, string[]] | null) =>
    invoke<void>("set_shortcut", { action, keys, replace }),
  resetShortcuts: () => invoke<void>("reset_shortcuts"),
  /// The real formats of the TIDAL tracks played here, oldest first (UP-D4).
  tidalKnownFormats: () => invoke<KnownFormat[]>("tidal_known_formats"),
  /// Returns the look the mode switched to (its remembered one, if any).
  setUiMode: (mode: UiMode) => invoke<ModeLook>("set_ui_mode", { mode }),
  /// The whole `[glass]` section; returns the stored (clamped) values.
  setGlassSettings: (settings: GlassSettings) =>
    invoke<GlassSettings>("set_glass_settings", { settings }),
  getWallpaper: () => invoke<Wallpaper | null>("get_wallpaper"),
  /** Linux: a picture in place of the desktop's wallpaper; false when the dialog was closed. */
  pickWallpaper: () => invoke<boolean>("pick_wallpaper"),
  clearWallpaper: () => invoke<void>("clear_wallpaper"),
  getWindowMaterial: () => invoke<WindowMaterial>("get_window_material"),
  setRackSettings: (settings: RackSettings) =>
    invoke<RackSettings>("set_rack_settings", { settings }),
  setLevelMeter: (enabled: boolean) => invoke<void>("set_level_meter", { enabled }),
  setTheme: (theme: "dark" | "light" | "system") => invoke<void>("set_theme", { theme }),
  setInstrumentTone: (tone: InstrumentTone) => invoke<void>("set_instrument_tone", { tone }),
  setTypeface: (typeface: "auto" | "manrope" | "inter" | "system" | "custom") =>
    invoke<void>("set_typeface", { typeface }),
  setCustomTypeface: (name: string) => invoke<void>("set_custom_typeface", { name }),
  setDensity: (density: "comfortable" | "compact") => invoke<void>("set_density", { density }),
  setCoverShape: (shape: "disc" | "sleeve") => invoke<void>("set_cover_shape", { shape }),
  setDynamicColor: (mode: "full" | "accent" | "off") =>
    invoke<void>("set_dynamic_color", { mode }),
  setQueueWidth: (px: number) => invoke<void>("set_queue_width", { px }),
  setMiniMode: (active: boolean) => invoke<void>("set_mini_mode", { active }),
  setStartInMini: (enabled: boolean) => invoke<void>("set_start_in_mini", { enabled }),
  setOneko: (enabled: boolean) => invoke<void>("set_oneko", { enabled }),
  setCatjam: (enabled: boolean) => invoke<void>("set_catjam", { enabled }),
  setCatjamCoat: (coat: CatjamCoat) => invoke<void>("set_catjam_coat", { coat }),
  setLanguage: (language: string) => invoke<void>("set_language", { language }),
  /// The resolved language for the tray and taskbar; returns the code applied.
  setShellLanguage: (code: string) => invoke<string>("set_shell_language", { code }),
  setCatjamScale: (percent: number) => invoke<number>("set_catjam_scale", { percent }),
  /// Interface zoom (80–150 %, steps of 10); returns the stored value.
  setZoom: (percent: number) => invoke<number>("set_zoom", { percent }),
  setBeatTracking: (enabled: boolean) => invoke<void>("set_beat_tracking", { enabled }),
  /// Position ticks keep reaching the hidden window (end-of-track sleep timer).
  setPositionFeedLive: (live: boolean) => invoke<void>("set_position_feed_live", { live }),
  setHoverPanels: (enabled: boolean) => invoke<void>("set_hover_panels", { enabled }),
  setRowSeparators: (enabled: boolean) => invoke<void>("set_row_separators", { enabled }),
  setSidebarRecordSize: (size: SidebarRecordSize) => invoke<void>("set_sidebar_record_size", { size }),
  setSidebarRecordFade: (fade: SidebarRecordFade) => invoke<void>("set_sidebar_record_fade", { fade }),
  setGrain: (enabled: boolean) => invoke<void>("set_grain", { enabled }),
  /// The floating panels' glass; returns the stored (clamped) values.
  setPanelGlass: (glass: PanelGlass) => invoke<PanelGlass>("set_panel_glass", { ...glass }),
  setPlayerBarStyle: (style: PanelStyle) => invoke<void>("set_player_bar_style", { style }),
  setQueueStyle: (style: PanelStyle) => invoke<void>("set_queue_style", { style }),
  setSmtc: (enabled: boolean) => invoke<void>("set_smtc", { enabled }),
  setCloseToTray: (enabled: boolean) => invoke<void>("set_close_to_tray", { enabled }),
  setHotkey: (action: HotkeyAction, accelerator: string, replace: HotkeyAction | null = null) =>
    invoke<void>("set_hotkey", { action, accelerator, replace }),
  setHotkeyCapture: (active: boolean) => invoke<void>("set_hotkey_capture", { active }),
  /** How global hotkeys work in this session; changes follow as `hotkey_status` events. */
  getHotkeyStatus: () => invoke<HotkeyStatus>("get_hotkey_status"),
  setUpPortalHotkeys: () => invoke<void>("set_up_portal_hotkeys"),
  changePortalHotkeys: () => invoke<void>("change_portal_hotkeys"),
  setDiscord: (enabled: boolean) => invoke<void>("set_discord", { enabled }),
  setCacheMaxSizeMb: (mb: number) => invoke<void>("set_cache_max_size_mb", { mb }),
  setCacheClearOnExit: (enabled: boolean) =>
    invoke<void>("set_cache_clear_on_exit", { enabled }),
  getCacheStatus: () => invoke<CacheStatus>("get_cache_status"),
  /// Saves the cache folder ("" = default) for the next start. Rejects with
  /// "relative" or "unusable" when the folder cannot be used.
  setCacheDir: (dir: string) => invoke<void>("set_cache_dir", { dir }),
  /// The system folder picker; `null` when cancelled. Saves nothing.
  pickCacheDir: () => invoke<string | null>("pick_cache_dir"),
  clearCache: () => invoke<void>("clear_cache"),
  getConfigProblem: () => invoke<ConfigProblem | null>("get_config_problem"),
  openConfigFolder: () => invoke<void>("open_config_folder"),
  getCustomTitlebar: () => invoke<boolean>("get_custom_titlebar"),
  setSnapTarget: (target: SnapTarget | null) => invoke<void>("set_snap_target", { target }),
  getLogsDir: () => invoke<string>("get_logs_dir"),
  openLogsFolder: () => invoke<void>("open_logs_folder"),
  /// Write a page's render failure to the app log (RoutedPage's boundary).
  logPageError: (page: string, message: string) => invoke<void>("log_page_error", { page, message }),
  /// The preview's field log (plan `2026-11-30-v2-preview-field-log.md`).
  fieldLogStatus: () => invoke<FieldLogStatus>("field_log_status"),
  fieldUiEvents: (events: FieldUiEvent[]) => invoke<number>("field_ui_events", { events }),
  fieldMarkerBegin: (source: FieldMarkerSource, route: string | null) =>
    invoke<number | null>("field_marker_begin", { source, route }),
  fieldMarkerNote: (id: number, note: string) => invoke<void>("field_marker_note", { id, note }),
  /// A redacted plain-text report for bug reports (Settings → Troubleshooting).
  getDiagnostics: () => invoke<string>("get_diagnostics"),
  /// `ground`: what the accents are fitted to, the cover behind the page or an ordinary desktop
  /// (Glass).
  setAccent: (source: AccentSource) => invoke<void>("set_accent", { source }),
  /** Returns the code as stored (`#rrggbb`); rejects one that is not a colour. */
  setAccentCustom: (color: string) => invoke<string>("set_accent_custom", { color }),
  /** The accent roles of a chosen colour in one look. */
  accentPalette: (color: string, look: AccentLook) => invoke<CoverPalette>("accent_palette", { color, ...look }),
  /** The desktop's accent, or null; changes follow as `system_accent` events. */
  getSystemAccent: () => invoke<string | null>("get_system_accent"),
  /** Null where there is no such thing (Windows); changes follow as `desktop_colors` events. */
  getDesktopColors: () => invoke<DesktopColors | null>("get_desktop_colors"),
  setColorSource: (source: ColorSource) => invoke<void>("set_color_source", { source }),
  analyzeCover: (art: ArtRef, theme: "dark" | "light", ground: "cover" | "desktop" = "cover") =>
    invoke<CoverPalette>("analyze_cover", { uuid: art, theme, ground }),
  getUpdateSupport: () => invoke<UpdateSupport>("get_update_support"),
  checkForUpdate: () => invoke<UpdateInfo | null>("check_for_update"),
  downloadUpdate: () => invoke<void>("download_update"),
  cancelUpdateDownload: () => invoke<void>("cancel_update_download"),
  /// Installs the downloaded update and restarts; `resume` continues playback.
  installUpdate: (resume: boolean) => invoke<void>("install_update", { resume }),
  getUpdateStatus: () => invoke<UpdateStatus>("get_update_status"),
  skipUpdate: (version: string) => invoke<void>("skip_update", { version }),
  getWhatsNew: () => invoke<WhatsNew | null>("get_whats_new"),
  markNotesSeen: () => invoke<void>("mark_notes_seen"),
  takeUpdateResume: () => invoke<boolean>("take_update_resume"),
  setUpdateCheckOnStart: (enabled: boolean) =>
    invoke<void>("set_update_check_on_start", { enabled }),
  /// The going-back gate (1.2.1); only its own page calls these.
  getGoingBack: () => invoke<GoingBack>("get_going_back"),
  /// Resolves just before the app restarts into 1.x.
  goingBackApply: (choice: GoingBackChoice) => invoke<void>("going_back_apply", { choice }),
  goingBackQuit: () => invoke<void>("going_back_quit"),
  getRemoteStatus: () => invoke<RemoteStatus>("get_remote_status"),
  setRemoteEnabled: (enabled: boolean) => invoke<RemoteStatus>("set_remote_enabled", { enabled }),
  setRemoteSettings: (port: number, iface: string, approveNewDevices: boolean) =>
    invoke<RemoteStatus>("set_remote_settings", {
      port,
      interface: iface,
      approveNewDevices,
    }),
  beginRemotePairing: () => invoke<RemotePairing>("begin_remote_pairing"),
  cancelRemotePairing: () => invoke<void>("cancel_remote_pairing"),
  listRemoteDevices: () => invoke<RemoteDevice[]>("list_remote_devices"),
  renameRemoteDevice: (id: string, name: string) =>
    invoke<void>("rename_remote_device", { id, name }),
  revokeRemoteDevice: (id: string) => invoke<void>("revoke_remote_device", { id }),
  resolveRemotePairRequest: (id: string, approve: boolean) =>
    invoke<boolean>("resolve_remote_pair_request", { id, approve }),
  // TIDAL Connect (M6b T57/T58, T63/T64). Settings → Connections → TIDAL Connect uses the first
  // five; the output menus' Connect section uses the browse pair and the cast commands
  // (`lib/cast.svelte.ts`).
  getConnectSettings: () => invoke<ConnectSettingsDto>("get_connect_settings"),
  setConnectSettings: (settings: ConnectSettingsDto) => invoke<void>("set_connect_settings", { settings }),
  getKnownCastDevices: () => invoke<KnownCastDeviceDto[]>("get_known_cast_devices"),
  forgetCastDevice: (deviceId: string) => invoke<void>("forget_cast_device", { deviceId }),
  /// The *Copy cast report* text: the last 7 days of the cast log, scrubbed.
  getCastReport: () => invoke<string>("get_cast_report"),
  /// Starts a browse (5 s or until `stopCastDiscovery`); `[]` with "Show Connect devices" off.
  getCastDevices: () => invoke<CastDeviceDto[]>("get_cast_devices"),
  stopCastDiscovery: () => invoke<void>("stop_cast_discovery"),
  /// Resolves once the device is playing or paused at the handover. The handover may start
  /// at another track (a Local one is skipped), so it is announced as the user's change.
  castTo: (deviceId: string) => userTrackChange(() => invoke<void>("cast_to", { deviceId })),
  /// Ends the cast and leaves the PC paused on the device's track; `keepPlaying` leaves
  /// the device playing.
  stopCast: (keepPlaying: boolean) => invoke<void>("stop_cast", { keepPlaying }),
  getCastStatus: () => invoke<CastStatusDto>("get_cast_status"),
  /// The reattach banner's answer.
  castReattach: (reconnect: boolean) => invoke<void>("cast_reattach", { reconnect }),
  /// The quit dialog's answer; `remember` makes it the Settings choice.
  answerCastQuit: (choice: CastQuitChoice, remember: boolean) =>
    invoke<void>("answer_cast_quit", { choice, remember }),
};
