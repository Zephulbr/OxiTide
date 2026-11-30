// The pure parts of drive.mjs's S18 (a cast of 1,000 items plus 50 edits to the fake
// TIDAL Connect device of a `perf-cast` build, docs/agents/perf.md), apart so
// check.test.mjs can test them.

/// The synthetic queue cast to the fake (S7's items: `measureQueueLoad`).
export const S18_ITEMS = 1000;
/// The edits made while casting, and the gap between two (a person's pace).
export const S18_EDITS = 50;
export const S18_SPACING_MS = 250;
/// Items the edits add get ids from here (the queue's own are 900_000_000 + n).
const ADDED_IDS = 900_100_000;

/// One round of edits: as many removals as additions, a removal first, so the queue
/// never holds more than it started with (the mirror's window is 1,000 items), and a
/// move last, so the last edit always changes the cloud queue.
const ROUND = ["remove", "play_next", "move", "remove", "add", "move", "jump", "remove", "play_next", "move"];

/// S18's edits, deterministic: `remove` (`index`), `play_next` / `add` (`id`), `move`
/// (`from`, `to`) and `jump` (`start`). Every index is past the current item, so the
/// current item only moves with a jump, which goes a few items ahead; `length` is the
/// queue's length after each edit.
export function s18Plan(count = S18_EDITS, items = S18_ITEMS) {
  let current = 0;
  let length = items;
  const plan = [];
  for (let k = 0; k < count; k++) {
    const kind = ROUND[k % ROUND.length];
    const ahead = (offset) => Math.min(length - 1, current + offset);
    let edit;
    if (kind === "remove") {
      edit = { kind, index: ahead(100 + ((k * 97) % 700)) };
      length -= 1;
    } else if (kind === "play_next" || kind === "add") {
      edit = { kind, id: ADDED_IDS + k };
      length += 1;
    } else if (kind === "move") {
      const from = ahead(60 + ((k * 53) % 600));
      let to = ahead(30 + ((k * 131) % 800));
      if (to === from) to = from > current + 1 ? from - 1 : from + 1;
      edit = { kind, from, to };
    } else {
      current += 1 + (k % 20);
      edit = { kind, start: current };
    }
    plan.push({ ...edit, length, current });
  }
  return plan;
}

/// A synthetic TIDAL item as the UI queues it (`trackToQueueItem`).
export function s18Item(id) {
  return {
    track_id: `tidal:${id}`,
    title: `S18 added ${id}`,
    artist: "OxiTide Perf",
    album: "S18 Sessions",
    duration_secs: 180,
    cover: null,
    artist_refs: [],
    album_id: null,
  };
}

/// The time from the last edit to the cloud write that left the fake's queue equal to
/// the engine's (both Unix ms on this machine); `null` when either is missing.
export function s18SyncMs(lastEditAt, lastWriteUnixMs) {
  if (typeof lastEditAt !== "number" || typeof lastWriteUnixMs !== "number") return null;
  return Math.max(0, lastWriteUnixMs - lastEditAt);
}

/// Why a status from `perf_cast_status` makes the run worthless, or null: no fake (an
/// exe built without `perf-cast`), or a request the fake should never have seen.
export function s18StatusProblem(status) {
  if (!status) {
    return "the fake device is off: build the exe with `npm --prefix ui run app:build:perf-cast` (OXITIDE_PERF_SCENARIO=S18 turns it on)";
  }
  if (status.foreign_auth > 0) return `${status.foreign_auth} request(s) reached the fake without its placeholder token`;
  if (status.unexpected > 0) return `${status.unexpected} request(s) for a route the fake does not serve`;
  return null;
}
