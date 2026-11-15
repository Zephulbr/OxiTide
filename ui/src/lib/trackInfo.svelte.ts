import { tidalId, type TrackRef } from "./refs";

/// The info modal reads TIDAL's catalogue, which takes numeric track ids.
export interface TrackInfoRequest {
  id: number;
  title: string;
}

/// Any track row (a source's ref and its title).
export interface TrackInfoTarget {
  track: TrackRef;
  title: string;
}

export interface TrackInfoState {
  readonly request: TrackInfoRequest | null;
  open(track: TrackInfoTarget): void;
  close(): void;
}

export function createTrackInfo(): TrackInfoState {
  let request = $state<TrackInfoRequest | null>(null);
  return {
    get request() {
      return request;
    },
    open: (track) => {
      // Only TIDAL's catalogue has track info so far; another source's track has none.
      const id = tidalId(track.track);
      if (id !== null) request = { id, title: track.title };
    },
    close: () => {
      request = null;
    },
  };
}

/// One app-wide request slot; TrackTable opens it and App hosts the surface.
export const trackInfo = createTrackInfo();
