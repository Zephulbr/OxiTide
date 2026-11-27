/// A re-read that events ask for, kept calm: at most one read in flight, and, for the requests
/// that are not `now`, at most one start per `intervalMs`. A request that cannot run yet is
/// remembered and runs once, as early as the rules allow, so the last event is never lost.
export interface ThrottledRead {
  /// `now` skips the interval (the first read, or an event that must not wait), never the
  /// one-at-a-time rule.
  request(options?: { now?: boolean }): void;
  /// Drops whatever waits; a read in flight ends on its own.
  dispose(): void;
}

export function createThrottledRead(read: () => Promise<unknown>, intervalMs: number): ThrottledRead {
  let running = false;
  /// Asked for while a read ran: `true` when one of those requests was `now`.
  let again: boolean | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let startedAt = -Infinity;
  let disposed = false;

  function clear() {
    clearTimeout(timer);
    timer = undefined;
  }

  async function start() {
    clear();
    running = true;
    startedAt = Date.now();
    try {
      await read();
    } catch {
      // The reader reports its own failures; the next request tries again.
    } finally {
      running = false;
      if (again !== null) {
        const now = again;
        again = null;
        request({ now });
      }
    }
  }

  function request({ now = false }: { now?: boolean } = {}) {
    if (disposed) return;
    if (running) {
      again = now || again === true;
      return;
    }
    const wait = now ? 0 : startedAt + intervalMs - Date.now();
    if (wait <= 0) void start();
    else timer ??= setTimeout(() => void start(), wait);
  }

  return {
    request,
    dispose() {
      disposed = true;
      again = null;
      clear();
    },
  };
}
