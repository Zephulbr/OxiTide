import { listen as tauriListen } from "@tauri-apps/api/event";
import {
  api,
  CAST_CHANGED_EVENT,
  CAST_DEVICES_CHANGED_EVENT,
  CAST_QUIT_ASK_EVENT,
  CAST_REATTACH_OFFER_EVENT,
  type CastDeviceDto,
  type CastInfo,
  type CastNoticeDto,
  type CastPhase,
  type CastPromptPayload,
  type CastQuitChoice,
  type CastStatusDto,
  type CastTarget,
  type ConnectSettingsDto,
  type KnownCastDeviceDto,
} from "./api";
import { castErrorCode, castErrorText, castNoticeText } from "./castText";
import { t } from "./i18n.svelte";
import type { Toasts } from "./toasts.svelte";

/// TIDAL Connect casting in the desktop app (spec `2026-11-25-oxitide-tidal-connect-design.md`
/// §5.4, §5.8; plan `2026-11-28-v2-m6b-connect.md`, T64): the Connect settings and known
/// devices, the on-demand device browse, the cast's status and its prompts. The player's
/// own `state.cast` stays the truth for what is playing; this store adds the phases around
/// it and the commands.

/// How long one browse runs on the PC (TC-D8; `get_cast_devices` ends it by itself and
/// sends no event for that).
export const CAST_BROWSE_MS = 5000;

export const CONNECT_DEFAULTS: ConnectSettingsDto = { on_quit: "ask", show_devices: false, cast_log: false };

export interface CastView {
  phase: Exclude<CastPhase, "idle">;
  device: CastTarget;
}

export interface CastDeps {
  listen<T>(event: string, handler: (event: { payload: T }) => void): Promise<() => void>;
}

export function createCast(deps: CastDeps = { listen: tauriListen }) {
  let toasts: Pick<Toasts, "show"> | null = null;
  /// Raw: replaced whole on every write, so a failed write can tell whether it is
  /// still the value on screen before putting the previous one back.
  let settings = $state.raw<ConnectSettingsDto | null>(null);
  let known = $state.raw<KnownCastDeviceDto[] | null>(null);
  let status = $state.raw<CastStatusDto | null>(null);
  /// The device of a `cast_to` this page is waiting for.
  let pending = $state.raw<CastTarget | null>(null);
  let signedIn = $state(true);
  let offer = $state<string | null>(null);
  let quit = $state<string | null>(null);

  let devices = $state.raw<CastDeviceDto[]>([]);
  let browsing = $state(false);
  let browseFailed = $state(false);
  /// The open pickers; the browse stops when the last one closes.
  let holders = 0;
  let run = 0;
  let heard = 0;
  let browseTimer: ReturnType<typeof setTimeout> | undefined;
  let unlistenDevices: Promise<() => void> | null = null;

  let started = false;
  let statusEvents = 0;

  function say(message: string, severity: "info" | "error" = "error") {
    toasts?.show(message, { severity });
  }

  async function loadSettings(): Promise<void> {
    settings = await api.getConnectSettings();
  }

  /// Every change writes the whole `[connect]` object, optimistically, and puts the
  /// previous value back if the write fails (the caller says why).
  async function saveSettings(patch: Partial<ConnectSettingsDto>): Promise<void> {
    const previous = settings ?? (await api.getConnectSettings());
    const next = { ...previous, ...patch };
    settings = next;
    try {
      await api.setConnectSettings(next);
    } catch (e) {
      if (settings === next) settings = previous;
      throw e;
    }
  }

  async function loadKnown(): Promise<void> {
    known = await api.getKnownCastDevices();
  }

  async function forget(deviceId: string): Promise<void> {
    await api.forgetCastDevice(deviceId);
    known = (known ?? []).filter((d) => d.id !== deviceId);
  }

  /// Start a browse (or join the one the PC is running). The listener goes first: the
  /// command answers with the list so far, and the events carry the rest.
  async function search(): Promise<void> {
    if (holders === 0) return;
    const mine = ++run;
    browsing = true;
    browseFailed = false;
    devices = [];
    clearTimeout(browseTimer);
    browseTimer = setTimeout(() => {
      if (mine === run) browsing = false;
    }, CAST_BROWSE_MS);
    void loadKnown().catch(() => {});
    try {
      unlistenDevices ??= deps.listen<CastDeviceDto[]>(CAST_DEVICES_CHANGED_EVENT, (event) => {
        if (holders === 0) return;
        heard += 1;
        devices = event.payload;
      });
      await unlistenDevices;
      if (mine !== run) return;
      const before = heard;
      const list = await api.getCastDevices();
      // An event that beat the answer is newer than it.
      if (mine === run && heard === before) devices = list;
    } catch {
      if (mine !== run) return;
      clearTimeout(browseTimer);
      browsing = false;
      browseFailed = true;
    }
  }

  function endBrowse() {
    run += 1;
    clearTimeout(browseTimer);
    browsing = false;
    browseFailed = false;
    devices = [];
    void unlistenDevices?.then((off) => off()).catch(() => {});
    unlistenDevices = null;
    void Promise.resolve(api.stopCastDiscovery()).catch(() => {});
  }

  /// A picker with the Connect section opened (TC-D8). Call the result when it closes.
  function openDiscovery(): () => void {
    holders += 1;
    if (!browsing) void search();
    let open = true;
    return () => {
      if (!open) return;
      open = false;
      holders -= 1;
      if (holders === 0) endBrowse();
    };
  }

  function showNotice(notice: CastNoticeDto) {
    // A `cast_to` this page waits for reports its own failure.
    if (pending !== null && ["certificate_rejected", "signed_out", "connect_changed"].includes(notice.code)) return;
    const words = castNoticeText(notice);
    if (words) say(words.text, words.severity);
  }

  function onStatus(next: CastStatusDto) {
    const was = status?.phase;
    status = next;
    if (next.notice) showNotice(next.notice);
    // A cast to the offered device answers the offer; the backend has dropped it.
    if (next.phase === "casting" && next.reattach_offer === null) offer = null;
    // A cast that reached its device may have added it to the known list.
    if (next.phase === "casting" && was !== "casting") void loadKnown().catch(() => {});
  }

  /// The app's start, once: the events first (the backend offers a reattach only once), then
  /// the status a reloaded page needs and the settings the output menus read.
  async function start(): Promise<void> {
    if (started) return;
    started = true;
    try {
      await Promise.all([
        deps.listen<CastStatusDto>(CAST_CHANGED_EVENT, (event) => {
          statusEvents += 1;
          onStatus(event.payload);
        }),
        deps.listen<CastPromptPayload>(CAST_REATTACH_OFFER_EVENT, (event) => {
          offer = event.payload.device_name;
        }),
        deps.listen<CastPromptPayload>(CAST_QUIT_ASK_EVENT, (event) => {
          quit = event.payload.device_name;
        }),
      ]);
      const before = statusEvents;
      const read = await api.getCastStatus();
      // Its notice belongs to the event that raised it.
      if (statusEvents === before) status = { ...read, notice: null };
      // An offer made before this page listened (a reload, a slow first load).
      if (read.reattach_offer) offer ??= read.reattach_offer;
    } catch {
      // Without the status the player's `state.cast` still shows a cast.
    }
    await loadSettings().catch(() => {});
  }

  async function castTo(device: CastTarget): Promise<void> {
    if (pending !== null) return;
    pending = { id: device.id, name: device.name };
    try {
      await api.castTo(device.id);
      void loadKnown().catch(() => {});
    } catch (e) {
      say(castErrorText(castErrorCode(e), device.name));
    } finally {
      pending = null;
    }
  }

  /// *Stop*: the PC takes the queue back, paused on the device's track (TC-D13).
  async function stop(device: string): Promise<void> {
    try {
      await api.stopCast(false);
    } catch {
      say(t("cast.error.stop", { device }));
    }
  }

  async function reattach(reconnect: boolean): Promise<void> {
    const device = offer;
    if (device === null) return;
    offer = null;
    try {
      await api.castReattach(reconnect);
    } catch (e) {
      say(reconnect ? castErrorText(castErrorCode(e), device) : t("cast.error.stop", { device }));
      // The backend keeps an offer it can still act on (a failed rejoin, a queue with no
      // TIDAL track): the banner comes back for another try.
      try {
        const read = await api.getCastStatus();
        if (read.reattach_offer) offer ??= read.reattach_offer;
      } catch {
        // No status: the banner stays closed.
      }
    }
  }

  async function answerQuit(choice: CastQuitChoice, remember: boolean): Promise<void> {
    const device = quit;
    if (device === null) return;
    quit = null;
    const keep = remember && choice !== "cancel";
    try {
      await api.answerCastQuit(choice, keep);
    } catch {
      say(t("cast.error.quit", { device }));
      return;
    }
    // The remembered choice is the setting now.
    if (keep) await loadSettings().catch(() => {});
  }

  /// What the surfaces show around the playing state: null while not casting. `info` is
  /// the player's `state.cast`, which holds before the status has been read.
  function view(info: CastInfo | null | undefined): CastView | null {
    if (status && status.phase !== "idle" && status.device) {
      return { phase: status.phase, device: status.device };
    }
    if (info) return { phase: "casting", device: { id: info.device_id, name: info.device_name } };
    if (pending) return { phase: "connecting", device: pending };
    return null;
  }

  return {
    connect(next: { toasts: Pick<Toasts, "show"> }) {
      toasts = next.toasts;
    },
    start,
    get settings() {
      return settings;
    },
    /// "Show Connect devices"; null until the settings are read.
    get showDevices() {
      return settings?.show_devices ?? null;
    },
    loadSettings,
    saveSettings,
    get known() {
      return known;
    },
    loadKnown,
    forget,
    get devices() {
      return devices;
    },
    get browsing() {
      return browsing;
    },
    get browseFailed() {
      return browseFailed;
    },
    openDiscovery,
    searchAgain: search,
    get signedIn() {
      return signedIn;
    },
    setSignedIn(next: boolean) {
      signedIn = next;
    },
    get offer() {
      return offer;
    },
    get quit() {
      return quit;
    },
    view,
    castTo,
    stop,
    reattach,
    answerQuit,
    /// Tests: forget everything read so far.
    reset() {
      if (holders > 0) endBrowse();
      holders = 0;
      settings = null;
      known = null;
      status = null;
      pending = null;
      signedIn = true;
      offer = null;
      quit = null;
      started = false;
      toasts = null;
    },
  };
}

export type Cast = ReturnType<typeof createCast>;

/// The desktop app's one cast store; `App.svelte` starts it.
export const cast = createCast();
