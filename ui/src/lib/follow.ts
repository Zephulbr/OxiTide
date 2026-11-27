import { listen } from "@tauri-apps/api/event";
import { untrack } from "svelte";

/// A page's subscription to a backend event, for as long as the page wants it.
export interface Follow {
  /// Settles once the listener is registered: an event sent before that is not heard.
  readonly listening: Promise<unknown>;
  stop(): void;
}

/// Calls `run` on a backend event until stopped. `run` is untracked, so what it reads does
/// not subscribe the effect that set the listener up.
export function follow(event: string, run: () => void): Follow {
  let unlisten: Promise<(() => void) | undefined> | undefined;
  let stopped = false;
  try {
    unlisten = listen(event, () => {
      if (!stopped) untrack(run);
    }).catch(() => undefined);
  } catch {
    // No desktop runtime (a test, the browser): nothing to follow.
  }
  return {
    listening: unlisten ?? Promise.resolve(),
    stop() {
      stopped = true;
      void unlisten?.then((off) => off?.());
    },
  };
}
