import { listen } from "@tauri-apps/api/event";
import { api, LOCAL_ANALYSIS_CHANGED_EVENT, type AnalysisStatus } from "./api";

/// The Local analysis's status (V2-D28): read once, then kept in step by the backend's
/// change event (at most one a second, and only when something changed).
export interface AnalysisStatusStore {
  /// The last status, or `null` before the first answer.
  readonly status: AnalysisStatus | null;
  /// Reads the status and listens for changes. Idempotent.
  start(): void;
}

export interface AnalysisStatusDeps {
  load(): Promise<AnalysisStatus>;
  listen(handler: (status: AnalysisStatus) => void): Promise<() => void>;
}

const defaultDeps: AnalysisStatusDeps = {
  load: () => api.localAnalysisStatus(),
  listen: (handler) => listen<AnalysisStatus>(LOCAL_ANALYSIS_CHANGED_EVENT, (event) => handler(event.payload)),
};

export function createAnalysisStatus(deps: AnalysisStatusDeps = defaultDeps): AnalysisStatusStore {
  let status = $state<AnalysisStatus | null>(null);
  let started = false;
  /// An event that arrives before the first read answers wins over that answer.
  let heard = false;
  return {
    get status() {
      return status;
    },
    start() {
      if (started) return;
      started = true;
      void deps
        .listen((next) => {
          heard = true;
          status = next;
        })
        .catch(() => {});
      void deps.load().then(
        (first) => {
          if (!heard) status = first;
        },
        () => {},
      );
    },
  };
}

/// The app's one analysis status. Nothing reads the backend before `start()`.
export const analysisStatus: AnalysisStatusStore = createAnalysisStatus();
