import type { TrackRef } from "./refs";

export interface ScrobbledBadge {
  readonly trackId: TrackRef | null;
  mark(trackId: TrackRef): void;
  clear(): void;
}

export function createScrobbled(): ScrobbledBadge {
  let trackId = $state<TrackRef | null>(null);
  return {
    get trackId() {
      return trackId;
    },
    mark: (id) => {
      trackId = id;
    },
    clear: () => {
      trackId = null;
    },
  };
}

/// One app-wide badge: set by the scrobble event, cleared when the current
/// queue item changes (App owns the clear, so it works while Now Playing is
/// closed).
export const scrobbled = createScrobbled();
