/// Perf-session-only hooks registered by the mounted Tracks or album view: the S6
/// synthetic fixture, the interaction timers, and what Local's pages show (S23). Empty
/// outside a perf session and cleared when the view unmounts, so normal runs cannot
/// reach the fixture.
export interface PerfHooks {
  loadSyntheticTracks?: (count: number) => void;
  toggleViewSort?: (key: import("./trackSort").SortKey) => void;
  measureAlbumOpen?: (count: number) => void;
  /// Local's Tracks page has every row, and its filter or sort is applied.
  listReady?: () => boolean;
  /// The ref of the Local album whose tracks are on the page.
  shownAlbum?: () => string | null;
}

export const perfHooks: PerfHooks = {};
