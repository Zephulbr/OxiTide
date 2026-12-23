import type { SourceState } from "./api";
import type { MessageKey } from "./i18n.svelte";

/// The pure rules of Settings → Sources (V2-D36, V2-D38), kept apart from the components so
/// they can be tested without a DOM. The backend enforces the same rules; these decide what
/// the UI offers before a request is made.

/// A source as these rules read it: its key and state.
export interface SourceRef {
  readonly key: string;
  readonly state: SourceState;
}

/// The sources that are on. Every state but `disabled` is on: a `needs_setup` source counts
/// (a migrated 1.x config has Local on, not yet set up; V2-D36).
export function onCount(list: readonly SourceRef[]): number {
  return list.filter((source) => source.state !== "disabled").length;
}

/// Whether the on/off switch of `key` can be turned off. It is refused for the last source
/// that is on (the backend refuses it too), so the switch is disabled with that reason.
export function canTurnOff(list: readonly SourceRef[], key: string): boolean {
  const source = list.find((entry) => entry.key === key);
  return source !== undefined && source.state !== "disabled" && onCount(list) > 1;
}

/// The keys in a new order after moving `key` one place: `delta` -1 is up, +1 is down.
/// Null when it is already at that end, so the arrow there does nothing.
export function movedKeys(keys: readonly string[], key: string, delta: -1 | 1): string[] | null {
  const at = keys.indexOf(key);
  const to = at + delta;
  if (at < 0 || to < 0 || to >= keys.length) return null;
  const next = [...keys];
  [next[at], next[to]] = [next[to], next[at]];
  return next;
}

/// The label of a backup set's reason (the kebab-case codes of `library/backup.rs`; a daily set
/// and one the user made have lines of their own in `backups.ts`).
/// A reason this build does not know, or none, reads as unknown rather than as the raw code.
const REASON_KEYS: Readonly<Record<string, MessageKey>> = {
  migration: "settings.backups.reason.migration",
  "migration-1x": "settings.backups.reason.migration1x",
  "forget-missing": "settings.backups.reason.forgetMissing",
  "m3u-import": "settings.backups.reason.m3uImport",
  restore: "settings.backups.reason.restore",
  "playlist-delete": "settings.backups.reason.playlistDelete",
  "carry-over": "settings.backups.reason.carryOver",
  "source-remove": "settings.backups.reason.sourceRemove",
};

export function backupReasonKey(reason: string | null): MessageKey {
  if (reason !== null && Object.prototype.hasOwnProperty.call(REASON_KEYS, reason)) return REASON_KEYS[reason];
  return "settings.backups.reason.unknown";
}
