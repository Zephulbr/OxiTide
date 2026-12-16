import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type FieldUiEvent } from "./api";
import { createFieldLog, isMarkProblemShortcut, LONG_FRAME_MS, SLOW_INVOKE_MS, type FieldLogDeps } from "./fieldLog.svelte";
import { observed, setInvokeObserver } from "./invokeHook";

vi.mock("./api", () => ({
  api: {
    fieldLogStatus: vi.fn(),
    fieldUiEvents: vi.fn(),
    fieldMarkerBegin: vi.fn(),
    fieldMarkerNote: vi.fn(),
  },
}));

/// Manual clock and timers, so a test decides when a batch goes out.
function harness() {
  let now = 1_800_000_000_000;
  const timers = new Map<number, { run: () => void; due: number }>();
  let next = 1;
  const sent: FieldUiEvent[][] = [];
  const deps: FieldLogDeps = {
    send: async (events) => {
      sent.push(events);
    },
    now: () => now,
    setTimer: (run, ms) => {
      const id = next++;
      timers.set(id, { run, due: now + ms });
      return id;
    },
    clearTimer: (id) => {
      timers.delete(id);
    },
  };
  return {
    deps,
    sent,
    timers,
    advance(ms: number) {
      now += ms;
      for (const [id, timer] of [...timers]) {
        if (timer.due <= now) {
          timers.delete(id);
          timer.run();
        }
      }
    },
  };
}

function frame(duration: number): PerformanceEntry {
  return { duration, entryType: "long-animation-frame", name: "", startTime: 0, toJSON: () => ({}) } as PerformanceEntry;
}

describe("field log (UI)", () => {
  let h: ReturnType<typeof harness>;
  let log: ReturnType<typeof createFieldLog>;

  beforeEach(() => {
    vi.clearAllMocks();
    h = harness();
    log = createFieldLog(h.deps);
  });

  afterEach(() => {
    log.dispose();
  });

  it("records nothing and sets no timer until it is started", () => {
    log.observeInvoke("get_album", SLOW_INVOKE_MS + 1, undefined);
    log.longFrame(frame(500));
    log.setRoute("album");
    expect(h.timers.size).toBe(0);
    expect(log.active).toBe(false);
  });

  it("starts only when the backend says the log runs", async () => {
    vi.mocked(api.fieldLogStatus).mockResolvedValueOnce({ active: false, dir: "" });
    await log.init();
    expect(log.active).toBe(false);
    vi.mocked(api.fieldLogStatus).mockResolvedValueOnce({ active: true, dir: "C:/logs/field" });
    await log.init();
    expect(log.active).toBe(true);
    expect(log.dir).toBe("C:/logs/field");
  });

  it("batches rows and sends them 15 s after the first, then goes quiet", async () => {
    log.start();
    log.setRoute("home");
    log.observeInvoke("get_home", SLOW_INVOKE_MS + 200, undefined);
    expect(h.sent).toHaveLength(0);
    h.advance(15_000);
    await Promise.resolve();
    expect(h.sent).toHaveLength(1);
    expect(h.sent[0].map((e) => e.kind)).toEqual(["route", "invoke_slow"]);
    expect(h.sent[0][1]).toMatchObject({ command: "get_home", ms: SLOW_INVOKE_MS + 200, route: "home" });
    expect(h.timers.size).toBe(0);
  });

  it("records failures with the backend's text but never the arguments", () => {
    log.start();
    log.observeInvoke("get_album", 42.4, "api error 404");
    log.observeInvoke("get_mix", 3, new Error("json error: missing field"));
    void log.flush();
    const rows = h.sent[0];
    expect(rows[0]).toMatchObject({ kind: "invoke_error", command: "get_album", ms: 42, message: "api error 404" });
    expect(rows[1].message).toBe("json error: missing field");
    expect(Object.keys(rows[0])).not.toContain("args");
  });

  it("ignores fast calls, its own calls, and calls that wait for the person", () => {
    log.start();
    log.observeInvoke("get_album", SLOW_INVOKE_MS - 1, undefined);
    log.observeInvoke("field_ui_events", 9_000, undefined);
    log.observeInvoke("perf_mark", 9_000, "no perf session");
    log.observeInvoke("local_add_folder", 60_000, undefined);
    void log.flush();
    expect(h.sent).toHaveLength(0);
    // A picker that fails is still a failure.
    log.observeInvoke("local_add_folder", 60_000, "dialog failed");
    void log.flush();
    expect(h.sent[0][0]).toMatchObject({ kind: "invoke_error", command: "local_add_folder" });
  });

  it("drops slow calls and long frames that spanned a hidden window, keeps their failures", () => {
    log.start();
    log.noteVisibility(true);
    log.observeInvoke("system_clock", 300_000, undefined);
    log.longFrame(frame(290_000));
    h.advance(300_000);
    log.noteVisibility(false);
    // Shown again 2 s ago: a 3 s call or frame began while hidden.
    h.advance(2_000);
    log.observeInvoke("system_clock", 3_000, undefined);
    log.longFrame(frame(3_000));
    log.observeInvoke("get_lyrics", 3_000, "api error 500");
    void log.flush();
    expect(h.sent[0].map((e) => e.kind)).toEqual(["invoke_error"]);
    // Begun after the window came back: timed as usual.
    log.observeInvoke("get_lyrics", SLOW_INVOKE_MS + 1, undefined);
    log.longFrame(frame(LONG_FRAME_MS + 1));
    void log.flush();
    expect(h.sent[1].map((e) => e.kind)).toEqual(["invoke_slow", "long_frame"]);
  });

  it("keeps long frames only past the threshold, at most 30 a minute", () => {
    log.start();
    log.longFrame(frame(LONG_FRAME_MS - 1));
    for (let i = 0; i < 40; i++) log.longFrame(frame(LONG_FRAME_MS + i));
    void log.flush();
    expect(h.sent[0]).toHaveLength(30);
    h.advance(60_000);
    log.longFrame(frame(400));
    void log.flush();
    expect(h.sent[1]).toHaveLength(1);
  });

  it("sends a script error within a second and drops its repeats for the minute", async () => {
    log.start();
    log.scriptError("js_error", "x is undefined", "App.svelte:1:2");
    log.scriptError("js_error", "x is undefined", "App.svelte:1:2");
    h.advance(1_000);
    await Promise.resolve();
    expect(h.sent).toHaveLength(1);
    expect(h.sent[0]).toHaveLength(1);
    expect(h.sent[0][0]).toMatchObject({ kind: "js_error", message: "x is undefined" });
  });

  it("marks a problem, then sends the trimmed note; an empty note sends nothing", async () => {
    log.start();
    log.setRoute("queue");
    vi.mocked(api.fieldMarkerBegin).mockResolvedValue(7);
    await log.requestMarker("shortcut");
    expect(api.fieldMarkerBegin).toHaveBeenCalledWith("shortcut", "queue");
    expect(log.pendingMarker).toBe(7);
    await log.saveNote("  skipped twice  ");
    expect(api.fieldMarkerNote).toHaveBeenCalledWith(7, "skipped twice");
    expect(log.pendingMarker).toBeNull();

    log.trayMarker(8);
    expect(log.pendingMarker).toBe(8);
    await log.saveNote("   ");
    expect(api.fieldMarkerNote).toHaveBeenCalledTimes(1);
  });

  it("matches Ctrl+Shift+M only", () => {
    const key = (init: KeyboardEventInit) => ({ altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, key: "", ...init }) as KeyboardEvent;
    expect(isMarkProblemShortcut(key({ ctrlKey: true, shiftKey: true, key: "M" }))).toBe(true);
    expect(isMarkProblemShortcut(key({ ctrlKey: true, key: "m" }))).toBe(false);
    expect(isMarkProblemShortcut(key({ key: "m" }))).toBe(false);
    expect(isMarkProblemShortcut(key({ ctrlKey: true, shiftKey: true, altKey: true, key: "M" }))).toBe(false);
  });
});

describe("invoke hook", () => {
  afterEach(() => setInvokeObserver(null));

  it("is a plain call without an observer", async () => {
    await expect(observed("x", async () => 5)).resolves.toBe(5);
  });

  it("reports success and failure, and still rethrows", async () => {
    const seen: Array<[string, unknown]> = [];
    setInvokeObserver((command, _ms, error) => seen.push([command, error]));
    await observed("ok", async () => 1);
    await expect(observed("bad", async () => Promise.reject("api error 500"))).rejects.toBe("api error 500");
    expect(seen).toEqual([
      ["ok", undefined],
      ["bad", "api error 500"],
    ]);
  });

  it("never lets a failing observer break the call", async () => {
    setInvokeObserver(() => {
      throw new Error("observer bug");
    });
    await expect(observed("ok", async () => 2)).resolves.toBe(2);
  });
});
