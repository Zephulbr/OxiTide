import { listen } from "@tauri-apps/api/event";
import {
  api,
  LOCAL_TAG_HEALTH_CHANGED_EVENT,
  type SourceState,
  type TagHealth,
  type TagHealthIssue,
} from "./api";
import { errorMessage } from "./errors";
import { sources } from "./sources.svelte";

/// What the page knows about the report's state. `off`: Local is disabled or has no folders;
/// `notChecked`: Local is on, no pass has finished yet (`computed_at` is 0).
export type TagHealthView = "loading" | "error" | "off" | "notChecked" | "ready";

export interface TagHealthStore {
  /// The last report, or `null` before the first answer.
  readonly report: TagHealth | null;
  /// The first read has answered (or failed).
  readonly loaded: boolean;
  /// The last read's failure, empty when it succeeded.
  readonly error: string;
  /// The issues the sidebar and the Settings card show: 0 with Local off, not set up or
  /// before the first answer. Readable without the page loading anything.
  readonly count: number;
  /// Which of the page's states the report is in.
  readonly view: TagHealthView;
  /// Loads the report and listens for changes. Idempotent; called once at boot.
  start(): void;
  /// Reads the report again; reads that overlap run once more after the one in flight.
  refresh(): Promise<void>;
  ignore(issue: Pick<TagHealthIssue, "subject" | "kind">): Promise<void>;
  unignore(issue: Pick<TagHealthIssue, "subject" | "kind">): Promise<void>;
}

export interface TagHealthDeps {
  load(): Promise<TagHealth>;
  /// The backend's change event (after each recompute and each ignore change).
  listen(handler: () => void): Promise<() => void>;
  ignore(subject: string, kind: TagHealthIssue["kind"]): Promise<void>;
  unignore(subject: string, kind: TagHealthIssue["kind"]): Promise<void>;
  /// Local's source state now, `undefined` before the source list loads.
  localState(): SourceState | undefined;
  /// Calls the handler when Local's state changes (on, off, set up, removed).
  onLocalChange(handler: () => void): () => void;
}

const defaultDeps: TagHealthDeps = {
  load: () => api.localTagHealth(),
  listen: (handler) => listen(LOCAL_TAG_HEALTH_CHANGED_EVENT, () => handler()),
  ignore: (subject, kind) => api.localTagHealthIgnore(subject, kind),
  unignore: (subject, kind) => api.localTagHealthUnignore(subject, kind),
  localState: () => sources.get("local")?.state,
  onLocalChange: (handler) =>
    sources.onChange((change) => {
      if (change.info.key === "local" && change.info.state !== change.previousState) handler();
    }),
};

/// A source state that has no files to check.
function offState(state: SourceState | undefined): boolean {
  return state === "disabled" || state === "needs_setup";
}

/// The app's tag health report (V2-D40): the Local library's issues, read from the backend's
/// cache and kept in step by its change event. The report is held raw: thousands of issues
/// are not made reactive one by one, and a fix's `edits` reach the write unchanged.
export function createTagHealth(deps: TagHealthDeps = defaultDeps): TagHealthStore {
  let report = $state.raw<TagHealth | null>(null);
  let loaded = $state(false);
  let error = $state("");
  /// Local's state, mirrored so `count` and `view` react to it.
  let localState = $state<SourceState | undefined>(undefined);
  let started = false;
  let reading: Promise<void> | null = null;
  let again = false;

  function read(): Promise<void> {
    if (reading !== null) {
      again = true;
      return reading;
    }
    reading = deps
      .load()
      .then(
        (next) => {
          report = next;
          error = "";
        },
        (failure: unknown) => {
          error = errorMessage(failure);
        },
      )
      .then(() => {
        loaded = true;
        reading = null;
        if (again) {
          again = false;
          return read();
        }
      });
    return reading;
  }

  const count = $derived(offState(localState) || report === null ? 0 : report.count);

  const view = $derived.by((): TagHealthView => {
    if (!loaded) return "loading";
    if (offState(localState)) return "off";
    // A failed read after a good one keeps the last report on show; the page adds the error.
    if (report === null) return "error";
    return report.computed_at === 0 ? "notChecked" : "ready";
  });

  return {
    get report() {
      return report;
    },
    get loaded() {
      return loaded;
    },
    get error() {
      return error;
    },
    get count() {
      return count;
    },
    get view() {
      return view;
    },
    start() {
      if (started) return;
      started = true;
      localState = deps.localState();
      void deps.listen(() => void read()).catch(() => {});
      deps.onLocalChange(() => {
        localState = deps.localState();
        void read();
      });
      void read();
    },
    refresh: read,
    async ignore(issue) {
      await deps.ignore(issue.subject, issue.kind);
    },
    async unignore(issue) {
      await deps.unignore(issue.subject, issue.kind);
    },
  };
}

/// The app's one tag health report. Nothing reads the backend before `start()`.
export const tagHealth: TagHealthStore = createTagHealth();
