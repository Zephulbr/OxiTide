// The driver's command channel over a CDP WebSocket, apart so check.test.mjs can test it.

/// Sends CDP commands and matches their answers. Every command gets a timer, and the timer
/// goes with the answer: a pending one keeps Node alive, so the driver used to sit idle for
/// 30 s after every run, with the app long gone (2026-12-23). When the page goes away the
/// commands still open fail at once: `perf_quit` never gets an answer, and a crash shows as
/// one instead of as a timeout. `close` is the driver's own goodbye and fails nothing.
export function commandChannel(ws, { timeoutMs = 30_000 } = {}) {
  const pending = new Map();
  let nextId = 1;
  ws.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    const command = pending.get(msg.id);
    if (!command) return;
    pending.delete(msg.id);
    clearTimeout(command.timer);
    if (msg.error) command.reject(new Error(msg.error.message));
    else command.resolve(msg.result);
  });
  ws.addEventListener("close", () => {
    for (const { reject, timer } of pending.values()) {
      clearTimeout(timer);
      reject(new Error("the app's page went away"));
    }
    pending.clear();
  });
  return {
    send(method, params = {}) {
      const id = nextId++;
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          pending.delete(id);
          reject(new Error(`${method} timed out`));
        }, timeoutMs);
        pending.set(id, { resolve, reject, timer });
        ws.send(JSON.stringify({ id, method, params }));
      });
    },
    close() {
      for (const { timer } of pending.values()) clearTimeout(timer);
      pending.clear();
      ws.close();
    },
  };
}
