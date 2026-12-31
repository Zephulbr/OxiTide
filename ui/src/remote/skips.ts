import type { QueueItem } from "../lib/api";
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

/// To which side the cover leaves (1 is right) when no finger takes it along, from row `before` to row `after` of
/// `length`: on brings the next one in from the right, back the one before from the left. Round the end is on, and a
/// jump goes the way it looks in the list. A swipe is the other way round: there the cover goes with the finger.
export function leaves(before: number | null, after: number | null, length: number): Way {
  if (before === null || after === null) return -1;
  if (after === 0 && before === length - 1) return -1;
  return after < before ? 1 : -1;
}
