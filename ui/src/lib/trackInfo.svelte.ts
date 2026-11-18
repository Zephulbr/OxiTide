import { LOCAL_SOURCE } from "./localLibrary";
import { refSource, tidalId, type TrackRef } from "./refs";

/// What the Info panel shows. TIDAL's catalogue takes numeric track ids; a local track's
/// file is read from the Local source by its ref (V2-D41).
export type TrackInfoRequest =
  | { kind: "tidal"; id: number; title: string }
  | { kind: "local"; track: TrackRef; title: string };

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
      const id = tidalId(track.track);
      if (id !== null) {
        request = { kind: "tidal", id, title: track.title };
      } else if (refSource(track.track) === LOCAL_SOURCE) {
        request = { kind: "local", track: track.track, title: track.title };
      }
      // A ref of a source with no Info panel opens nothing.
    },
    close: () => {
      request = null;
    },
  };
}

/// One app-wide request slot; TrackTable opens it and App hosts the surface.
export const trackInfo = createTrackInfo();
