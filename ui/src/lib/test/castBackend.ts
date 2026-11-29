import type {
  CastDeviceDto,
  CastStatusDto,
  ConnectSettingsDto,
  KnownCastDeviceDto,
} from "../api";

/// A fake of the casting backend (T57/T63) at `invoke` and `listen`, so the tests also pin
/// the command names, argument shapes and event names `api.ts` uses (plan 2026-11-28).
/// A test file mocks `@tauri-apps/api/core` and `@tauri-apps/api/event` and routes both here.
export function createCastBackend() {
  const listeners = new Map<string, Set<(event: { payload: unknown }) => void>>();
  const calls: [string, Record<string, unknown> | undefined][] = [];

  const backend = {
    settings: { on_quit: "ask", show_devices: true, cast_log: false } as ConnectSettingsDto,
    known: [] as KnownCastDeviceDto[],
    /// What `get_cast_devices` answers with (the browse's list so far).
    devices: [] as CastDeviceDto[],
    status: { phase: "idle", device: null, notice: null, reattach_offer: null } as CastStatusDto,
    /// Commands that fail, with their `Err` string.
    fail: {} as Record<string, string>,
    /// Commands that never answer.
    hang: new Set<string>(),
    /// Further commands a component under test calls.
    extra: {} as Record<string, (args?: Record<string, unknown>) => unknown>,
    calls,

    invoke(command: string, args?: Record<string, unknown>): Promise<unknown> {
      calls.push([command, args]);
      if (command in backend.fail) return Promise.reject(backend.fail[command]);
      if (backend.hang.has(command)) return new Promise(() => {});
      if (command in backend.extra) return Promise.resolve(backend.extra[command](args));
      switch (command) {
        case "get_connect_settings":
          return Promise.resolve(backend.settings);
        case "set_connect_settings":
          backend.settings = args?.settings as ConnectSettingsDto;
          return Promise.resolve(null);
        case "get_known_cast_devices":
          return Promise.resolve(backend.known);
        case "get_cast_devices":
          return Promise.resolve(backend.devices);
        case "get_cast_status":
          return Promise.resolve(backend.status);
        case "stop_cast_discovery":
        case "cast_to":
        case "stop_cast":
        case "cast_reattach":
        case "answer_cast_quit":
          return Promise.resolve(null);
        default:
          return Promise.reject(`unexpected command ${command}`);
      }
    },

    listen(name: string, handler: (event: { payload: unknown }) => void): Promise<() => void> {
      calls.push([`listen:${name}`, undefined]);
      const set = listeners.get(name) ?? new Set();
      listeners.set(name, set);
      set.add(handler);
      return Promise.resolve(() => void set.delete(handler));
    },

    emit(name: string, payload: unknown) {
      for (const handler of listeners.get(name) ?? []) handler({ payload });
    },
    listening(name: string): number {
      return listeners.get(name)?.size ?? 0;
    },
    /// The arguments of each call of `command`, in order.
    sent(command: string): (Record<string, unknown> | undefined)[] {
      return calls.filter(([name]) => name === command).map(([, args]) => args);
    },
  };
  return backend;
}

export type CastBackend = ReturnType<typeof createCastBackend>;
