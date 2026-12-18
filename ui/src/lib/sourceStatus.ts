import type { SourceActivity, SourceState } from "./api";
import { t, type MessageKey } from "./i18n.svelte";

/// What a source's marker slot shows (SB-D6): "playing" while the current track comes from it
/// (paused too; its logo coloured, or the record where it has no logo and no listed playlist row
/// holds the record), a filling ring while it works (a scan, indexing, analysis), a `--warning`
/// dot when it needs the user, a `--danger` dot when it failed, and nothing at rest.
export type SourceMarker = "none" | "playing" | "work" | "attention" | "error";

export interface SourceStatus {
  readonly marker: SourceMarker;
  /// The work's progress (0 to 1) while the ring fills; null while its size is not known.
  readonly progress: number | null;
  /// The short words shown beside the source ("Scanning 42%", "Offline"); null at rest and
  /// while only playing, which the record alone shows. A source that plays while it scans
  /// shows the record and still says "Scanning 42%".
  readonly text: string | null;
  /// The state for the source's accessible name: the detail when there is one, else the same
  /// words, else "Playing" or "Paused", else "Ready".
  readonly label: string;
}

/// One literal key per state, so the typed `t()` checks every one of them (the state chip's).
const STATE_LABEL: Record<SourceState, MessageKey> = {
  ready: "source.state.ready",
  needs_setup: "source.state.needs_setup",
  signed_out: "source.state.signed_out",
  offline: "source.state.offline",
  unavailable: "nav.source.unavailable",
  error: "nav.source.error",
  disabled: "source.state.disabled",
};

function work(activity: SourceActivity | undefined): { text: string; progress: number | null } | null {
  if (activity === undefined) return null;
  if (activity.kind === "scanning") {
    if (activity.total === 0) return { text: t("source.activity.finding"), progress: null };
    const progress = Math.min(1, activity.done / activity.total);
    return { text: t("source.activity.scanningPercent", { progress }), progress };
  }
  if (activity.kind === "indexing") {
    return { text: t("source.activity.indexing", { count: activity.count }), progress: null };
  }
  if (activity.kind === "analysing") {
    if (activity.total === 0) return null;
    const progress = Math.min(1, activity.done / activity.total);
    return { text: t("source.activity.analysingPercent", { progress }), progress };
  }
  return null;
}

/// Whether a source shows that the current track comes from it (SB-D6, 2026-12-18). A source
/// drawn with its logo shows it by colouring the logo, which is no record, so a listed playlist
/// row holding the record leaves the logo coloured. A source drawn without one shows the record,
/// which falls through to its next state while such a row holds it (one record in the sidebar).
export function showsCurrent(current: boolean, drawsRecord: boolean, recordHeld: boolean): boolean {
  return current && !(drawsRecord && recordHeld);
}

/// A source's status. The marker's precedence: a state that needs the user or a failure, then
/// playing from it, then work. The words follow the same order but skip playing, so a scan
/// still says how far it is under the record. Only one state is named, so no translated
/// fragments are joined.
export function sourceStatus(
  state: SourceState,
  message: string | undefined,
  activity: SourceActivity | undefined,
  /// The source shows the current track as its own (playing or paused): `showsCurrent`, which
  /// the sidebar works out.
  current: boolean,
  /// Playback is running.
  running = true,
): SourceStatus {
  if (state !== "ready") {
    const text = t(STATE_LABEL[state]);
    const label = message ? t("source.state.withMessage", { state: text, message }) : text;
    const marker: SourceMarker = state === "error" ? "error" : state === "disabled" ? "none" : "attention";
    return { marker, progress: null, text, label };
  }
  const doing = work(activity);
  if (current) {
    const label = doing?.text ?? t(running ? "nav.source.playing" : "nav.source.paused");
    return { marker: "playing", progress: doing?.progress ?? null, text: doing?.text ?? null, label };
  }
  if (doing !== null) return { marker: "work", progress: doing.progress, text: doing.text, label: doing.text };
  return { marker: "none", progress: null, text: null, label: t("source.state.ready") };
}
