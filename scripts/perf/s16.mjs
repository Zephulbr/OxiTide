// The pure parts of drive.mjs's S16 scenarios (playback beside the Local analysis,
// docs/agents/perf.md), apart so check.test.mjs can test them.

/// S16's three runs: the pinned TIDAL tracks with the job on, and the library's own
/// files with the job on and off (the pair that compares playback's read-ahead).
export const S16_SCENARIOS = ["S16", "S16-local", "S16-local-off"];

/// The shortest track S16 plays: the job yields for 10 s after a start and for the last
/// 30 s of a track, so a short track leaves it little time.
export const S16_MIN_TRACK_SECS = 240;

/// Which tracks a scenario plays and whether the analysis runs beside them (the app
/// turns the job on for S16 and S16-local only).
export function s16Plan(scenario) {
  if (!S16_SCENARIOS.includes(scenario)) return null;
  return { local: scenario !== "S16", analysing: scenario !== "S16-local-off" };
}

/// Fails when a queue item is shorter than S16 needs.
export function requireLongTracks(scenario, items) {
  const short = items.filter((item) => !(item.duration_secs >= S16_MIN_TRACK_SECS));
  if (short.length > 0) {
    const names = short.map((item) => `${item.track_id} (${item.duration_secs} s)`).join(", ");
    throw new Error(`${scenario}: needs tracks of at least ${S16_MIN_TRACK_SECS} s; re-pin ${names}`);
  }
  return items;
}

/// A `library_tracks` row as the queue item the UI would play (`lib/rows.ts`).
export function localQueueItem(row) {
  return {
    track_id: row.track,
    title: row.title,
    artist: row.artist,
    album: row.album ?? "",
    duration_secs: row.duration_secs,
    cover: row.art ?? null,
    artist_refs: [...(row.artists ?? [])],
    album_id: row.album_ref ?? null,
  };
}

/// The first `count` playable rows long enough, in the order given.
export function longRows(rows, count) {
  return rows
    .filter((row) => row.available !== false && row.duration_secs >= S16_MIN_TRACK_SECS)
    .slice(0, count);
}

/// What the job did between two statuses, and whether the run is evidence of it: a job-on
/// run needs tracks analysed and tracks still left at the end (it had work throughout), a
/// job-off run needs none analysed.
export function analysisOutcome(scenario, before, after) {
  const done = (status) => status.analysed + status.failed;
  const analysed = done(after) - done(before);
  if (!s16Plan(scenario).analysing) {
    if (analysed !== 0) throw new Error(`${scenario}: the analysis job ran (${analysed} tracks) in the job-off run`);
  } else if (analysed <= 0) {
    const why =
      after.paused_reason === "drive"
        ? " (the library is on a drive the job leaves to playback: neither built in nor an external disk with no seek penalty, and not marked to be read beside playback; see the run's drive_class and drive_marked)"
        : "";
    throw new Error(`${scenario}: the analysis job analysed nothing while playback ran${why}`);
  } else if (done(after) >= after.total) {
    throw new Error(`${scenario}: the library ran out before playback ended; add more tracks (docs/agents/perf.md, S16)`);
  }
  return analysed;
}
