import type { QueueItem, RemoteState } from "../lib/api";
import type { Remote } from "./context";

export type Way = 1 | -1;

/// Goes on or back, shown at once. Returns the row it goes to when it is known, or whether there is one.
export function skip({ store, api, actions }: Remote, way: Way): QueueItem | boolean {
  const index = store.beside(way);
  if (index === null) return false;
  const next = store.queueItem(index);
  store.expect(index);
  // Back always goes to the track before, because it shows it coming; ⏮ keeps the PC's rule (RM2-D14).
  (way > 0 ? api.next() : api.queueJump(index)).catch((e) => {
    store.expect(null);
    actions.fail(e);
  });
  return next ?? true;
}

/// Which way the queue went from row `before` to where it is now: on (1) or back (-1). Round the end of one that
/// repeats is on, and a jump goes the way it looks in the list. Two rows that repeat do not say (0).
export function went(
  before: number | null,
  now: Pick<RemoteState, "currentIndex" | "queueLen" | "repeat"> | null,
): Way | 0 {
  const after = now?.currentIndex ?? null;
  if (!now || before === null || after === null) return 1;
  if (now.repeat === "all" && after === 0 && before === now.queueLen - 1) return now.queueLen > 2 ? 1 : 0;
  return after < before ? -1 : 1;
}
