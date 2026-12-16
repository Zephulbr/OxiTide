import { api, type FieldMarkerSource, type FieldUiEvent } from "./api";
import { setInvokeObserver } from "./invokeHook";

/// The UI half of the preview's field log (plan
/// `docs/superpowers/plans/2026-11-30-v2-preview-field-log.md`, Rust side in
/// `field_log.rs`). Off unless the backend says the log runs (preview builds,
/// outside perf sessions). It only observes, passively: no rAF loop, no
/// polling; a batch goes out 15 s after its first row, or at once for a script
/// error or a marker (FL-D4).

/// A call this slow becomes an `invoke_slow` row.
export const SLOW_INVOKE_MS = 1500;
/// A frame this long becomes a `long_frame` row.
export const LONG_FRAME_MS = 150;
const FLUSH_AFTER_MS = 15_000;
const ERROR_FLUSH_MS = 1_000;
/// Rows of each family kept per minute; the rest are dropped.
const PER_MINUTE = { frame: 30, invoke: 60, error: 30 } as const;
/// The buffer never grows past this (a backend that stopped answering).
const MAX_BUFFER = 400;
const MAX_STACK_LINES = 6;

/// Calls that wait for the person (file pickers) or for a set time, so their
/// length says nothing about the app. Their failures are still recorded.
const UNTIMED = new Set([
  "fade_and_pause",
  "local_add_folder",
  "local_tags_pick_cover",
  "oxitide_playlist_import",
  "oxitide_playlist_export",
  "lastfm_complete_auth",
]);

type Family = keyof typeof PER_MINUTE;

export interface FieldLogDeps {
  send: (events: FieldUiEvent[]) => Promise<unknown>;
  now: () => number;
  setTimer: (run: () => void, ms: number) => number;
  clearTimer: (id: number) => void;
}

const browserDeps: FieldLogDeps = {
  send: (events) => api.fieldUiEvents(events),
  now: () => Date.now(),
  setTimer: (run, ms) => window.setTimeout(run, ms),
  clearTimer: (id) => window.clearTimeout(id),
};

/// A rejection's or an error's text, as the backend wrote it (English).
export function rawError(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  try {
    return JSON.stringify(error) ?? String(error);
  } catch {
    return String(error);
  }
}

function trimStack(stack: unknown): string | undefined {
  if (typeof stack !== "string" || stack === "") return undefined;
  return stack.split("\n").slice(0, MAX_STACK_LINES).join("\n");
}

/// The script a Long Animation Frame spent its time in, as `function @ file`.
function frameScript(entry: PerformanceEntry): string | undefined {
  const scripts = (entry as PerformanceEntry & { scripts?: ReadonlyArray<Record<string, unknown>> }).scripts;
  if (!scripts?.length) return undefined;
  const top = [...scripts].sort((a, b) => Number(b.duration ?? 0) - Number(a.duration ?? 0))[0];
  const name = String(top.sourceFunctionName || top.invoker || "?");
  const file = String(top.sourceURL ?? "").split("/").pop() ?? "";
  return file ? `${name} @ ${file}` : name;
}

export function createFieldLog(deps: FieldLogDeps = browserDeps) {
  let active = $state(false);
  let dir = $state("");
  /// The marker waiting for its note (the dialog is open while set).
  let pendingMarker = $state<number | null>(null);
  let route = "";
  let buffer: FieldUiEvent[] = [];
  let timer: number | null = null;
  let timerDue = 0;
  const budget = new Map<Family, { minute: number; used: number }>();
  /// Script errors already sent this minute, by message: repeats are counted.
  let seenErrors = new Map<string, { minute: number }>();
  const cleanups: Array<() => void> = [];
  /// The page is hidden (window in the tray or minimized), and when it was last
  /// shown again. A hidden webview is throttled or suspended, so a call or frame
  /// that spans a hidden stretch timed the suspension, not the app (2026-12-16
  /// review: a 5-minute `system_clock`).
  let hidden = false;
  let shownAt = 0;

  function noteVisibility(nowHidden: boolean) {
    if (hidden && !nowHidden) shownAt = deps.now();
    hidden = nowHidden;
  }

  /// Something that took `ms` and just ended overlapped a hidden stretch.
  function spansHidden(ms: number): boolean {
    return hidden || shownAt > deps.now() - ms;
  }

  function allow(family: Family): boolean {
    const minute = Math.floor(deps.now() / 60_000);
    const entry = budget.get(family);
    if (!entry || entry.minute !== minute) {
      budget.set(family, { minute, used: 1 });
      return true;
    }
    if (entry.used >= PER_MINUTE[family]) return false;
    entry.used += 1;
    return true;
  }

  function schedule(ms: number) {
    const due = deps.now() + ms;
    if (timer !== null && timerDue <= due) return;
    if (timer !== null) deps.clearTimer(timer);
    timerDue = due;
    timer = deps.setTimer(() => {
      timer = null;
      void flush();
    }, ms);
  }

  function push(event: Omit<FieldUiEvent, "at">, flushIn = FLUSH_AFTER_MS) {
    if (!active) return;
    if (buffer.length >= MAX_BUFFER) buffer.shift();
    buffer.push({ ...event, at: deps.now() });
    schedule(flushIn);
  }

  async function flush() {
    if (timer !== null) {
      deps.clearTimer(timer);
      timer = null;
    }
    if (buffer.length === 0) return;
    const batch = buffer;
    buffer = [];
    try {
      await deps.send(batch);
    } catch {
      /* the log never disturbs the app; this batch is lost */
    }
  }

  function observeInvoke(command: string, ms: number, error: unknown) {
    // Its own calls would report themselves; perf hooks belong to the harness.
    if (command.startsWith("field_") || command.startsWith("perf_")) return;
    const rounded = Math.round(ms);
    if (error !== undefined) {
      if (allow("invoke")) push({ kind: "invoke_error", command, ms: rounded, message: rawError(error), route });
    } else if (ms >= SLOW_INVOKE_MS && !UNTIMED.has(command) && !spansHidden(ms)) {
      if (allow("invoke")) push({ kind: "invoke_slow", command, ms: rounded, route });
    }
  }

  function scriptError(kind: "js_error" | "rejection", message: string, source?: string, stack?: string) {
    const minute = Math.floor(deps.now() / 60_000);
    const seen = seenErrors.get(message);
    if (seen && seen.minute === minute) return;
    if (seenErrors.size > 200) seenErrors = new Map();
    seenErrors.set(message, { minute });
    if (!allow("error")) return;
    push({ kind, message, source, stack, route }, ERROR_FLUSH_MS);
  }

  function longFrame(entry: PerformanceEntry) {
    if (entry.duration < LONG_FRAME_MS || spansHidden(entry.duration) || !allow("frame")) return;
    const blocking = (entry as PerformanceEntry & { blockingDuration?: number }).blockingDuration;
    push({
      kind: "long_frame",
      ms: Math.round(entry.duration),
      blocking_ms: typeof blocking === "number" ? Math.round(blocking) : undefined,
      script: frameScript(entry),
      route,
    });
  }

  function watchFrames() {
    if (typeof PerformanceObserver === "undefined") return;
    const supported = PerformanceObserver.supportedEntryTypes ?? [];
    // Long Animation Frames say which script ran; `longtask` is the fallback.
    const type = supported.includes("long-animation-frame")
      ? "long-animation-frame"
      : supported.includes("longtask")
        ? "longtask"
        : null;
    if (!type) return;
    try {
      const observer = new PerformanceObserver((list) => {
        for (const entry of list.getEntries()) longFrame(entry);
      });
      observer.observe({ type, buffered: false });
      cleanups.push(() => observer.disconnect());
    } catch {
      /* no observer: no frame rows */
    }
  }

  function watchErrors() {
    const onError = (event: ErrorEvent) => {
      const source = event.filename ? `${event.filename.split("/").pop()}:${event.lineno}:${event.colno}` : undefined;
      scriptError("js_error", event.message || rawError(event.error), source, trimStack(event.error?.stack));
    };
    const onRejection = (event: PromiseRejectionEvent) => {
      const reason: unknown = event.reason;
      scriptError("rejection", rawError(reason), undefined, trimStack((reason as { stack?: unknown } | null)?.stack));
    };
    const onHide = () => {
      noteVisibility(document.visibilityState === "hidden");
      if (hidden) void flush();
    };
    const onPageHide = () => void flush();
    window.addEventListener("error", onError);
    window.addEventListener("unhandledrejection", onRejection);
    document.addEventListener("visibilitychange", onHide);
    window.addEventListener("pagehide", onPageHide);
    cleanups.push(() => {
      window.removeEventListener("error", onError);
      window.removeEventListener("unhandledrejection", onRejection);
      document.removeEventListener("visibilitychange", onHide);
      window.removeEventListener("pagehide", onPageHide);
    });
  }

  /// Ask the backend whether the log runs; start observing if it does.
  async function init() {
    if (active) return;
    try {
      const status = await api.fieldLogStatus();
      if (!status.active) return;
      dir = status.dir;
    } catch {
      return;
    }
    start();
  }

  /// Begin observing (tests call this directly).
  function start() {
    active = true;
    setInvokeObserver(observeInvoke);
    if (typeof window !== "undefined") {
      noteVisibility(document.visibilityState === "hidden");
      watchFrames();
      watchErrors();
    }
  }

  function setRoute(name: string) {
    if (!active || name === route) return;
    route = name;
    push({ kind: "route", route: name });
  }

  /// "Mark a problem" from the shortcut or Settings: the backend pins the
  /// moment now; the dialog then asks for a note.
  async function requestMarker(source: FieldMarkerSource) {
    if (!active || pendingMarker !== null) return;
    void flush();
    try {
      const id = await api.fieldMarkerBegin(source, route || null);
      if (id !== null) pendingMarker = id;
    } catch {
      /* the log is gone; nothing to note */
    }
  }

  /// The tray already made the marker; open the dialog for its note.
  function trayMarker(id: number) {
    if (!active) return;
    void flush();
    pendingMarker = id;
  }

  async function saveNote(note: string) {
    const id = pendingMarker;
    pendingMarker = null;
    if (id === null || note.trim() === "") return;
    await api.fieldMarkerNote(id, note.trim());
  }

  function dismissMarker() {
    pendingMarker = null;
  }

  function dispose() {
    setInvokeObserver(null);
    for (const cleanup of cleanups.splice(0)) cleanup();
    if (timer !== null) deps.clearTimer(timer);
    timer = null;
    active = false;
  }

  return {
    get active() { return active; },
    get dir() { return dir; },
    get pendingMarker() { return pendingMarker; },
    init,
    start,
    flush,
    setRoute,
    requestMarker,
    trayMarker,
    saveNote,
    dismissMarker,
    dispose,
    /// For tests: what an observed call or frame would record.
    observeInvoke,
    longFrame,
    scriptError,
    noteVisibility,
  };
}

export const fieldLog = createFieldLog();

/// Ctrl+Shift+M (Cmd on macOS-style keyboards): "Mark a problem". Works while
/// typing, like the zoom keys, so a problem in a text field can be marked.
export function isMarkProblemShortcut(event: KeyboardEvent): boolean {
  return (
    (event.ctrlKey || event.metaKey) &&
    event.shiftKey &&
    !event.altKey &&
    (event.key === "M" || event.key === "m")
  );
}
