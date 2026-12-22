import { LOCAL_ANALYSIS_CHANGED_EVENT, LOCAL_ART_CHANGED_EVENT, LOCAL_MIXES_CHANGED_EVENT, type LocalMixShelf, type LocalSoundMixes } from "./api";
import { errorMessage } from "./errors";
import { follow } from "./follow";
import { createThrottledRead } from "./throttledRead";
import { invalidate, load, peek } from "./viewCache";
import { LOCAL_MIXES_KEY, LOCAL_SOUND_MIXES_KEY, localMixesSource, localSoundMixesSource } from "./viewData";

/// While the library is analysed the backend reports about once a second; one read every
/// five is enough for the "N of M" line and for new mixes to appear.
const SOUND_REREAD_MS = 5000;

/// Local's mixes as a page shows them (V2-D15), kept in step while it is open: the shelves and
/// the mixes by sound, each through the page cache. Home and the Mixes page each make one.
export function createLocalMixFeed() {
  const mixesSource = localMixesSource();
  const soundSource = localSoundMixesSource();
  let shelves = $state.raw<LocalMixShelf[]>(peek(mixesSource) ?? []);
  let sound = $state.raw<LocalSoundMixes | null>(peek(soundSource) ?? null);
  /// The shelves have been read once, so "no mixes yet" is true and not early.
  let loaded = $state(peek(mixesSource) !== undefined);
  let shelvesSettled = $state(false);
  let soundSettled = $state(false);
  let error = $state("");
  /// An event said the cached sound mixes are out of date; the next read drops them.
  let soundStale = false;

  async function readShelves() {
    try {
      await load(mixesSource, (value) => {
        shelves = value;
        loaded = true;
        error = "";
      });
    } catch (failure) {
      error = errorMessage(failure);
    } finally {
      shelvesSettled = true;
    }
  }

  /// The mixes by sound. A failed read leaves what is shown. The answer can take a while (the
  /// PC re-reads the analyses when their count has moved), so the first value, cached or
  /// fetched, settles it.
  async function readSound() {
    if (soundStale) {
      soundStale = false;
      invalidate(LOCAL_SOUND_MIXES_KEY);
    }
    try {
      await load(soundSource, (value) => {
        sound = value;
        soundSettled = true;
      });
    } catch {
      // What is shown stays; the other mixes are the page's answer.
    } finally {
      soundSettled = true;
    }
  }

  function refresh() {
    invalidate(LOCAL_MIXES_KEY);
    return readShelves();
  }

  /// Reads both and follows the backend's events; returns what stops it. Call it untracked.
  function start(): () => void {
    const soundReads = createThrottledRead(readSound, SOUND_REREAD_MS);
    const rereadSound = (now: boolean) => {
      soundStale = true;
      soundReads.request({ now });
    };
    void readShelves();
    soundReads.request({ now: true });
    // The sources are `freshMs: 0`, so a page opened after an event it missed asks again on
    // its own. The mixes by sound also appear as the library is analysed, which the backend
    // does not announce as a change of the shelves; an artist's picture, when it was found.
    const follows = [
      follow(LOCAL_MIXES_CHANGED_EVENT, () => {
        void refresh();
        rereadSound(true);
      }),
      follow(LOCAL_ART_CHANGED_EVENT, () => void refresh()),
      follow(LOCAL_ANALYSIS_CHANGED_EVENT, () => rereadSound(false)),
    ];
    return () => {
      soundReads.dispose();
      for (const { stop } of follows) stop();
    };
  }

  return {
    get shelves() {
      return shelves;
    },
    get sound() {
      return sound;
    },
    get loaded() {
      return loaded;
    },
    /// Both reads have answered once, or failed.
    get settled() {
      return shelvesSettled && soundSettled;
    },
    /// The shelves' last failure; empty when they were read.
    get error() {
      return error;
    },
    refresh,
    start,
  };
}

export type LocalMixFeed = ReturnType<typeof createLocalMixFeed>;
