import type { SourceActivity, SourceState } from "./api";
import { t, type MessageKey } from "./i18n.svelte";

/// What a source's marker shows (SB-D6): lit while the app plays from it, filling while it
/// works (a scan, indexing, analysis), the warning tone when it needs the user, the error tone
/// when it failed, and unlit at rest.
export type LampState = "off" | "lit" | "work" | "attention" | "error";

export interface SourceStatus {
  readonly lamp: LampState;
  /// The work's progress (0 to 1) while the lamp fills; null while its size is not known.
  readonly progress: number | null;
  /// The short words shown beside the source ("Scanning 42%", "Offline"); null at rest and
  /// while playing, which only the lamp shows.
  readonly text: string | null;
  /// The lamp's accessible name: the detail when there is one, else the same words, else
  /// "Playing" or "Ready".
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

/// A source's status, by precedence: a failure, then a state that needs the user, then work,
/// then playing. Only one shows, so no translated fragments are joined.
export function sourceStatus(
  state: SourceState,
  message: string | undefined,
  activity: SourceActivity | undefined,
  playing: boolean,
): SourceStatus {
  if (state !== "ready") {
    const text = t(STATE_LABEL[state]);
    const label = message ? t("source.state.withMessage", { state: text, message }) : text;
    const lamp: LampState = state === "error" ? "error" : state === "disabled" ? "off" : "attention";
    return { lamp, progress: null, text, label };
  }
  const doing = work(activity);
  if (doing !== null) return { lamp: "work", progress: doing.progress, text: doing.text, label: doing.text };
  if (playing) return { lamp: "lit", progress: null, text: null, label: t("nav.source.playing") };
  return { lamp: "off", progress: null, text: null, label: t("source.state.ready") };
}
