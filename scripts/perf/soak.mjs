// The pure parts of drive.mjs's long playback scenarios (S8, S9; docs/agents/perf.md),
// apart so check.test.mjs can test them.

/// How a soak runs. `S9` is the 2 h one: a track change every 45 s, 160 in all. `S9-fast`
/// makes the same 160 changes 15 s apart, in 40 min. The growth S9 was made to catch comes
/// with the changes, and closer changes grow more, not less
/// (`plans/notes/2026-12-23-perf-harness-shorter.md`), so S9-fast has S9's limits.
export function soakPlan(id, { minutes, paceSeconds } = {}) {
  const fast = id.startsWith("S9-fast");
  const given = (value) => (Number.isFinite(value) && value > 0 ? value : null);
  const pace = given(paceSeconds) ?? (fast ? 15 : 45);
  const length = given(minutes) ?? (fast ? null : 120);
  return {
    paceMs: pace * 1000,
    /// The soak ends after this many track changes, or at `endMs`, whichever is set.
    changes: length === null ? 160 : null,
    endMs: length === null ? null : length * 60_000,
  };
}

/// Whether a soak that made `changes` track changes in `elapsedMs` is over.
export function soakDone(plan, changes, elapsedMs) {
  if (plan.changes !== null) return changes >= plan.changes;
  return elapsedMs >= plan.endMs;
}

/// S8: whether the track that is playing has reached the cache. `before` is what the cache
/// held when it started. Nothing in flight and more than before is stored; nothing in
/// flight for `quietMs` without growth means it was not cached at all, which the second
/// pass's hit rate then shows, so the loop goes on.
export function cacheSettled(status, before, quietForMs, quietMs = 15_000) {
  if (status.pending_bytes > 0) return false;
  return status.used_bytes > before || quietForMs >= quietMs;
}
