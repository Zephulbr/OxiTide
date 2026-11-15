import { listen } from "@tauri-apps/api/event";
import { api, SOURCE_CHANGED_EVENT, type SourceActivity, type SourceInfo, type SourceState } from "./api";

/// A source as the UI keeps it: its identity, state and capabilities. The
/// background activity is kept apart (`Sources.activity`), so a scan's ticks
/// do not re-render whatever lists the sources.
export type SourceEntry = Omit<SourceInfo, "activity">;

/// One source's change, with what it was just before (V2-D36).
export interface SourceChange {
  readonly info: SourceInfo;
  readonly previousState: SourceState | undefined;
  readonly previousActivity: SourceActivity | undefined;
}

export interface Sources {
  /// Every source the registry has, in its order (`[sources]` order, which the
  /// sidebar's groups follow). Empty until the first load answers.
  readonly list: readonly SourceEntry[];
  get(key: string): SourceEntry | undefined;
  /// The source's background work: a scan, indexing or analysis.
  activity(key: string): SourceActivity;
  /// Counts settled reports (a source ready and idle). Anything that failed
  /// while a source was not ready reads it, and retries when it moves on.
  readonly settled: number;
  /// Loads the list and listens for changes. Idempotent.
  start(): void;
  /// Replaces the list in the order given (a reorder answers with the list).
  apply(infos: readonly SourceInfo[]): void;
  /// Calls `listener` for each source report, with the state it replaces.
  onChange(listener: (change: SourceChange) => void): () => void;
}

export interface SourcesDeps {
  load(): Promise<SourceInfo[]>;
  listen(handler: (info: SourceInfo) => void): Promise<() => void>;
}

const defaultDeps: SourcesDeps = {
  load: () => api.getSources(),
  listen: (handler) =>
    listen<SourceInfo>(SOURCE_CHANGED_EVENT, (event) => handler(event.payload)),
};

/// The fields the sidebar and the pages read. Two reports that agree on these
/// keep the same entry object, so nothing re-renders for a scan's ticks.
function shapeOf(entry: SourceEntry): string {
  return JSON.stringify([entry.key, entry.kind, entry.name, entry.state, entry.message ?? null, entry.caps]);
}

function entryOf(info: SourceInfo): SourceEntry {
  const { activity: _activity, ...entry } = info;
  return entry;
}

function isSettled(info: SourceInfo): boolean {
  return info.state === "ready" && info.activity.kind === "none";
}

/// The app's source list (V2-D36). It holds the states the UI draws and the
/// activity it does not, and it never blocks: a scanning source is `ready`.
export function createSources(deps: SourcesDeps = defaultDeps): Sources {
  let entries = $state.raw<SourceEntry[]>([]);
  let activities = $state.raw<Record<string, SourceActivity>>({});
  let settledCount = $state(0);
  let started = false;
  const listeners = new Set<(change: SourceChange) => void>();

  function receive(incoming: readonly SourceInfo[], reorder: boolean) {
    const before = new Map<string, SourceEntry>();
    for (const entry of entries) before.set(entry.key, entry);
    const beforeActivity = activities;

    let next: SourceEntry[];
    if (reorder) {
      next = incoming.map(entryOf);
    } else {
      next = [...entries];
      for (const info of incoming) {
        const at = next.findIndex((entry) => entry.key === info.key);
        if (at >= 0) next[at] = entryOf(info);
        else next.push(entryOf(info));
      }
    }
    // Keep the old object for an unchanged source, so readers of the list do not re-run.
    next = next.map((entry) => {
      const old = before.get(entry.key);
      return old !== undefined && shapeOf(old) === shapeOf(entry) ? old : entry;
    });
    const unchanged = next.length === entries.length && next.every((entry, i) => entry === entries[i]);
    if (!unchanged) entries = next;

    let activityChanged = false;
    const nextActivities = { ...beforeActivity };
    for (const info of incoming) {
      if (JSON.stringify(beforeActivity[info.key]) === JSON.stringify(info.activity)) continue;
      nextActivities[info.key] = info.activity;
      activityChanged = true;
    }
    if (activityChanged) activities = nextActivities;

    for (const info of incoming) {
      if (isSettled(info)) settledCount += 1;
      const previous = before.get(info.key);
      const change: SourceChange = {
        info,
        previousState: previous?.state,
        previousActivity: beforeActivity[info.key],
      };
      for (const listener of listeners) listener(change);
    }
  }

  return {
    get list() {
      return entries;
    },
    get(key) {
      return entries.find((entry) => entry.key === key);
    },
    activity(key) {
      return activities[key] ?? { kind: "none" };
    },
    get settled() {
      return settledCount;
    },
    start() {
      if (started) return;
      started = true;
      void deps.listen((info) => receive([info], false)).catch(() => {});
      void deps.load().then((infos) => receive(infos, true)).catch(() => {});
    },
    apply(infos) {
      receive(infos, true);
    },
    onChange(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

/// The app's one source list. Nothing reads it before `start()`.
export const sources: Sources = createSources();
