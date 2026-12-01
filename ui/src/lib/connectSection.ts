import type { CastDeviceDto, CastTarget, KnownCastDeviceDto, QueueItem } from "./api";
import type { Cast, CastView } from "./cast.svelte";
import { t } from "./i18n.svelte";
import type { MenuItem } from "./menu.svelte";
import { tidalId } from "./refs";

/// The output menus' "TIDAL Connect" section (spec §5.8), as data: the player bar's quality
/// menu and Settings → Playback → Output draw the same rows.

export type ConnectRowState =
  | "ready"
  | "blocked"
  | "looking"
  | "notFound"
  | "connecting"
  | "casting"
  | "reconnecting"
  | "stopping";

export interface ConnectRow {
  device: CastTarget;
  state: ConnectRowState;
  /// Why a blocked row cannot be chosen.
  reason: string | null;
}

export interface ConnectInput {
  showDevices: boolean | null;
  devices: readonly CastDeviceDto[];
  known: readonly KnownCastDeviceDto[] | null;
  browsing: boolean;
  browseFailed: boolean;
  view: CastView | null;
  signedIn: boolean;
  /// The queue holds a TIDAL track (the device plays only those, TC-D4).
  castable: boolean;
  windows: boolean;
}

export type ConnectModel =
  | { kind: "off" }
  | {
      kind: "on";
      rows: ConnectRow[];
      /// The line shown when there is no row.
      empty: string | null;
      searchAgain: boolean;
      /// Signed out of TIDAL: the devices stay listed and not castable, and the section
      /// offers "Sign in to TIDAL", which goes to TIDAL's sign-in (T68).
      signIn: boolean;
      /// The first-run line about Windows Firewall, until a device has been found once.
      firewall: boolean;
    };

export function queueIsCastable(queue: readonly Pick<QueueItem, "track_id">[]): boolean {
  return queue.some((item) => tidalId(item.track_id) !== null);
}

/// Null until the settings are read.
export function connectModel(input: ConnectInput): ConnectModel | null {
  if (input.showDevices === null) return null;
  // A cast keeps its row, and its Stop, even with the setting switched off since.
  const active = input.view;
  if (!input.showDevices && active === null) return { kind: "off" };

  // While a device plays (or reconnects) another one can be picked: playback moves there
  // (T66). A cast still connecting holds the others back. A stop lasts an instant (the
  // backend hands back at once), and a pick that lands in it is refused there.
  const connecting = active?.phase === "connecting" ? active : null;

  function idle(device: CastTarget, found: boolean): ConnectRow {
    // Signed out the row has no second line: the section's sign-in action says why.
    if (!input.signedIn) return { device, state: "blocked", reason: null };
    const reason = !input.castable
        ? t("cast.reason.noTidal")
        : connecting
          ? t("cast.reason.busy", { device: connecting.device.name })
          : null;
    if (reason !== null) return { device, state: "blocked", reason };
    if (found) return { device, state: "ready", reason: null };
    return { device, state: input.browsing ? "looking" : "notFound", reason: null };
  }

  const rows: ConnectRow[] = [];
  if (active) rows.push({ device: active.device, state: active.phase, reason: null });
  // The newest known device shows at once, before the browse finds it (TC-D8).
  const last = input.showDevices ? input.known?.[0] : undefined;
  if (last && last.id !== active?.device.id && !input.devices.some((d) => d.id === last.id)) {
    rows.push(idle({ id: last.id, name: last.name }, false));
  }
  for (const device of input.devices) {
    if (device.id === active?.device.id) continue;
    rows.push(idle({ id: device.id, name: device.name }, true));
  }
  const ended = input.showDevices && !input.browsing;
  return {
    kind: "on",
    rows,
    empty:
      rows.length > 0
        ? null
        : input.browseFailed
          ? t("cast.browseFailed")
          : input.browsing
            ? t("cast.browsing")
            : t("cast.none"),
    searchAgain: ended,
    signIn: !input.signedIn,
    firewall: input.showDevices === true && input.windows && input.known !== null && input.known.length === 0,
  };
}

export function isWindows(): boolean {
  return /windows/i.test(navigator.userAgent);
}

/// The section's input from the cast store and the player's state.
export function connectInput(
  cast: Cast,
  state: { cast?: Parameters<Cast["view"]>[0]; queue: readonly QueueItem[]; current?: QueueItem | null },
): ConnectInput {
  return {
    showDevices: cast.showDevices,
    devices: cast.devices,
    known: cast.known,
    browsing: cast.browsing,
    browseFailed: cast.browseFailed,
    view: cast.view(state.cast),
    signedIn: cast.signedIn,
    castable: queueIsCastable(state.queue) || (state.current ? queueIsCastable([state.current]) : false),
    windows: isWindows(),
  };
}

/// A row's second line.
export function connectRowDetail(row: ConnectRow): string | null {
  switch (row.state) {
    case "blocked":
      return row.reason;
    case "looking":
      return t("cast.row.looking");
    case "notFound":
      return t("cast.row.notFound");
    case "connecting":
      return t("cast.row.connecting");
    case "casting":
      return t("cast.row.casting");
    case "reconnecting":
      return t("cast.row.reconnecting");
    case "stopping":
      return t("cast.row.stopping");
    case "ready":
      return null;
  }
}

export interface ConnectActions {
  turnOn(): void;
  castTo(device: CastTarget): void;
  stop(device: CastTarget): void;
  searchAgain(): void;
  /// Goes to TIDAL's sign-in; the menu closes.
  signIn(): void;
}

/// The section as quality-menu items. Turning the section on, casting and searching keep
/// the menu open, so what follows shows where the press was.
export function connectMenuItems(model: ConnectModel | null, actions: ConnectActions): MenuItem[] {
  if (model === null) return [];
  const section = t("cast.section");
  if (model.kind === "off") {
    return [
      {
        id: "cast-turn-on",
        label: t("cast.turnOn"),
        detail: t("cast.turnOnHint"),
        icon: "cast",
        section,
        keepOpen: true,
        run: () => actions.turnOn(),
      },
    ];
  }
  const items: MenuItem[] = [];
  for (const row of model.rows) {
    const current = row.state === "casting" || row.state === "reconnecting" || row.state === "stopping";
    items.push({
      id: `cast-device-${row.device.id}`,
      label: row.device.name,
      detail: connectRowDetail(row) ?? undefined,
      icon: "speaker",
      section,
      selected: current,
      trailing: row.state === "casting" ? "check" : undefined,
      disabled: row.state !== "ready" && !current,
      keepOpen: true,
      run: () => {
        if (row.state === "ready") actions.castTo(row.device);
      },
    });
    if (row.state === "casting" || row.state === "reconnecting") {
      items.push({
        id: "cast-stop",
        label: t("cast.stopCasting", { device: row.device.name }),
        icon: "square",
        section,
        run: () => actions.stop(row.device),
      });
    }
  }
  if (model.signIn) {
    items.push({
      id: "cast-sign-in",
      label: t("cast.reason.signedOut"),
      icon: "log-in",
      section,
      run: () => actions.signIn(),
    });
  }
  if (model.empty !== null) {
    items.push({ id: "cast-empty", label: model.empty, note: true, section, run: () => {} });
  }
  if (model.searchAgain) {
    items.push({
      id: "cast-search",
      label: t("cast.searchAgain"),
      icon: "refresh-cw",
      section,
      keepOpen: true,
      run: () => actions.searchAgain(),
    });
  }
  if (model.firewall) {
    items.push({
      id: "cast-firewall",
      label: t("settings.connectDevices.firewall"),
      note: true,
      section,
      run: () => {},
    });
  }
  return items;
}
