/// The step a sketch shows. A new object for every request, so asking for the same step again acts
/// it out again.
export interface Cue {
  /// Index into the feature's steps; -1 before the first one is lit.
  step: number;
  /// Act the step out. False when the user just did it in the sketch.
  act: boolean;
}

/// The timers of one acted-out step: `after` adds one, `whenDone` runs once none is left (at once if
/// there are none), and `clear` drops it all when another step starts, the user takes over, or the
/// page closes.
export interface Cues {
  after(ms: number, run: () => void): void;
  whenDone(run: () => void): void;
  clear(): void;
}

/// With reduced motion a step still changes what it shows, but does not wait for movement.
const REDUCED_MS = 60;

export function createCues(reduced: () => boolean): Cues {
  const timers = new Set<ReturnType<typeof setTimeout>>();
  let done: (() => void) | null = null;

  function settle() {
    if (timers.size > 0 || done === null) return;
    const run = done;
    done = null;
    run();
  }

  return {
    after(ms, run) {
      const timer = setTimeout(
        () => {
          timers.delete(timer);
          run();
          settle();
        },
        reduced() ? Math.min(ms, REDUCED_MS) : ms,
      );
      timers.add(timer);
    },
    whenDone(run) {
      done = run;
      settle();
    },
    clear() {
      for (const timer of timers) clearTimeout(timer);
      timers.clear();
      done = null;
    },
  };
}
