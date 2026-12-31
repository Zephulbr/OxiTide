import { listen } from "@tauri-apps/api/event";
import { api, SLEEP_TIMER_EVENT, type SleepTimerDto } from "./api";

/// How long an end-of-track action fades before pausing (spec §6.2).
export const SLEEP_FADE_MS = 5000;

/// Whether an update set to install "after this track" should start its fade
/// now: once the fade plus the crossfade lead is all that is left. The engine
/// stops crossfading once the fade starts, so firing a lead early keeps the
/// fade on this track. The sleep timer's own rule is the same one, in
/// `sleep_timer.rs`.
export function endOfTrackDue(positionMs: number, durationMs: number, leadMs = 0): boolean {
  if (durationMs === 0) return false;
  const remaining = durationMs - positionMs;
  return remaining > 0 && remaining <= SLEEP_FADE_MS + Math.max(0, leadMs);
}

export type SleepTimerMode = "off" | "duration" | "end-of-track";

/// The app's one sleep timer as this window shows it. It runs in the app
/// itself (`sleep_timer.rs`), where a phone can set it too.
export interface SleepTimer {
  readonly mode: SleepTimerMode;
  /// The armed duration in minutes (menu selection state); null otherwise.
  readonly totalMinutes: number | null;
  /// Milliseconds left on a duration timer; null for other modes.
  readonly remainingMs: number | null;
  armMinutes(minutes: number): void;
  armEndOfTrack(): void;
  cancel(): void;
  /// Reads the timer and follows it until the returned function is called.
  start(): () => void;
}

export interface SleepTimerDeps {
  load(): Promise<SleepTimerDto>;
  set(request: { minutes?: number; endOfTrack?: boolean }): Promise<SleepTimerDto>;
  listen(handler: (timer: SleepTimerDto) => void): Promise<() => void>;
}

const defaultDeps: SleepTimerDeps = {
  load: () => api.getSleepTimer(),
  set: (request) => api.setSleepTimer(request),
  listen: (handler) => listen<SleepTimerDto>(SLEEP_TIMER_EVENT, (event) => handler(event.payload)),
};

const OFF: SleepTimerDto = { mode: "off", minutes: null, leftMs: null };

/// `failed` hears why the timer could not be set.
export function createSleepTimer(
  failed: (error: unknown) => void,
  deps: SleepTimerDeps = defaultDeps,
): SleepTimer {
  let timer = $state.raw<SleepTimerDto>(OFF);
  let nowMs = $state(Date.now());
  let endsAt = 0;
  let ticker: ReturnType<typeof setInterval> | null = null;
  /// Counts what was heard, so an older answer never replaces a newer one.
  let heard = 0;

  function show(next: SleepTimerDto) {
    heard += 1;
    timer = next;
    nowMs = Date.now();
    endsAt = nowMs + (next.leftMs ?? 0);
    if (ticker !== null) clearInterval(ticker);
    // Only the countdown: the app fades and pauses, and says so.
    ticker = next.mode === "duration" ? setInterval(() => (nowMs = Date.now()), 500) : null;
  }

  async function set(request: { minutes?: number; endOfTrack?: boolean }, expected: SleepTimerDto) {
    const before = timer;
    show(expected);
    const mine = heard;
    try {
      const answer = await deps.set(request);
      if (heard === mine) show(answer);
    } catch (error) {
      if (heard === mine) show(before.mode === "duration" ? OFF : before);
      failed(error);
      read();
    }
  }

  function read() {
    const before = heard;
    deps.load().then(
      (now) => {
        if (heard === before) show(now);
      },
      () => {},
    );
  }

  return {
    get mode() {
      return timer.mode === "endOfTrack" ? "end-of-track" : timer.mode;
    },
    get totalMinutes() {
      return timer.minutes;
    },
    get remainingMs() {
      return timer.mode === "duration" ? Math.max(0, endsAt - nowMs) : null;
    },
    armMinutes(minutes) {
      const rounded = Math.round(minutes);
      if (!Number.isFinite(rounded) || rounded < 1) return;
      void set({ minutes: rounded }, { mode: "duration", minutes: rounded, leftMs: rounded * 60_000 });
    },
    armEndOfTrack() {
      void set({ endOfTrack: true }, { mode: "endOfTrack", minutes: null, leftMs: null });
    },
    cancel() {
      void set({}, OFF);
    },
    start() {
      let stopped = false;
      let off: (() => void) | null = null;
      deps.listen(show).then(
        (unlisten) => {
          if (stopped) unlisten();
          else off = unlisten;
        },
        () => {},
      );
      read();
      return () => {
        stopped = true;
        off?.();
        if (ticker !== null) clearInterval(ticker);
        ticker = null;
      };
    },
  };
}
