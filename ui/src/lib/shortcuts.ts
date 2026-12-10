import { t, type MessageKey } from "./i18n.svelte";
import { normalizeAccelerator } from "./hotkeys";

export type ShortcutAction =
  | "play-pause"
  | "seek-back"
  | "seek-forward"
  | "prev-track"
  | "next-track"
  | "volume-up"
  | "volume-down"
  | "toggle-mute"
  | "focus-search"
  | "search-scope-next"
  | "search-scope-prev"
  | "history-back"
  | "history-forward"
  | "toggle-sidebar"
  | "toggle-queue"
  | "toggle-now-playing"
  | "escape";

/// The actions a user can rebind (UP-D2). Esc stays fixed: it closes layers and
/// cancels a recording, so it can never be lost.
export type BindableAction = Exclude<ShortcutAction, "escape">;

/// How many keys one action can have: a main key and a second one.
export const SHORTCUT_SLOTS = 2;

/// The keys of one action, `""` for an empty slot. The format is the global
/// hotkeys' (`acceleratorFromEvent`): modifiers, then the key's `code`
/// (`"Ctrl+KeyF"`, `"Shift+ArrowLeft"`, `"Slash"`).
export type ShortcutKeys = readonly string[];

export interface ShortcutDef {
  id: BindableAction;
  /// The action's name in Settings.
  key: MessageKey;
  defaults: ShortcutKeys;
  /// Also acts while typing in a field, when its key has Ctrl, Alt or Meta.
  whileTyping?: boolean;
}

/// Every rebindable action, in the order Settings lists them, with today's keys
/// as the defaults.
export const SHORTCUT_ACTIONS: readonly ShortcutDef[] = [
  { id: "play-pause", key: "hotkey.playPause", defaults: ["Space", ""] },
  { id: "seek-back", key: "shortcuts.seekBack", defaults: ["ArrowLeft", ""] },
  { id: "seek-forward", key: "shortcuts.seekForward", defaults: ["ArrowRight", ""] },
  { id: "prev-track", key: "hotkey.prev", defaults: ["Shift+ArrowLeft", ""] },
  { id: "next-track", key: "hotkey.next", defaults: ["Shift+ArrowRight", ""] },
  { id: "volume-up", key: "hotkey.volumeUp", defaults: ["ArrowUp", ""] },
  { id: "volume-down", key: "hotkey.volumeDown", defaults: ["ArrowDown", ""] },
  { id: "toggle-mute", key: "shortcuts.mute", defaults: ["KeyM", ""] },
  { id: "focus-search", key: "shortcuts.search", defaults: ["Ctrl+KeyF", "Slash"], whileTyping: true },
  { id: "search-scope-next", key: "shortcuts.scopeNext", defaults: ["Ctrl+Tab", ""], whileTyping: true },
  { id: "search-scope-prev", key: "shortcuts.scopePrev", defaults: ["Ctrl+Shift+Tab", ""], whileTyping: true },
  { id: "history-back", key: "shortcuts.historyBack", defaults: ["Alt+ArrowLeft", ""] },
  { id: "history-forward", key: "shortcuts.historyForward", defaults: ["Alt+ArrowRight", ""] },
  { id: "toggle-sidebar", key: "shortcuts.sidebar", defaults: ["Ctrl+KeyB", ""] },
  { id: "toggle-queue", key: "shortcuts.queue", defaults: ["KeyQ", ""] },
  { id: "toggle-now-playing", key: "shortcuts.nowPlaying", defaults: ["KeyN", ""] },
];

export type ShortcutTable = Readonly<Record<BindableAction, ShortcutKeys>>;

/// The keys in force: the defaults, with the user's changes (`[shortcuts]`) over
/// them. A stored entry for an action this build does not know is ignored.
export function effectiveShortcuts(changes: Readonly<Record<string, readonly string[]>> | undefined): ShortcutTable {
  const table = {} as Record<BindableAction, ShortcutKeys>;
  for (const def of SHORTCUT_ACTIONS) {
    const changed = changes?.[def.id];
    table[def.id] = changed
      ? Array.from({ length: SHORTCUT_SLOTS }, (_, slot) => changed[slot] ?? "")
      : def.defaults;
  }
  return table;
}

export const DEFAULT_SHORTCUTS: ShortcutTable = effectiveShortcuts(undefined);

export type EscapeTarget = "menu" | "mini-queue" | "exit-mini" | "now-playing" | "queue" | null;

export interface EscapeLayers {
  menuOpen: boolean;
  miniActive: boolean;
  miniQueueOpen: boolean;
  nowPlayingOpen: boolean;
  queueOpen: boolean;
}

/// Which layer Esc closes (MP-D6/MP-D10), most modal first. `null` means Esc is
/// a no-op and the key keeps its native behavior.
export function escapeTarget(layers: EscapeLayers): EscapeTarget {
  if (layers.menuOpen) return "menu";
  if (layers.miniActive && layers.miniQueueOpen) return "mini-queue";
  if (layers.miniActive) return "exit-mini";
  if (layers.nowPlayingOpen) return "now-playing";
  if (layers.queueOpen) return "queue";
  return null;
}

export interface ShortcutHint {
  keys: string;
  description: string;
}

/// The keys that cannot be rebound, listed under the editable ones in Settings.
export const FIXED_SHORTCUTS: ShortcutHint[] = [
  { keys: "Esc", get description() { return t("shortcuts.escape"); } },
  { get keys() { return t("shortcuts.zoomKeys"); }, get description() { return t("shortcuts.zoom"); } },
];

export type ZoomAction = "zoom-in" | "zoom-out" | "zoom-reset";

/// Ctrl+= (or Ctrl++, numpad +), Ctrl+− and Ctrl+0 (A-5). They work while
/// typing and before sign-in, like a browser's zoom keys; the webview's own
/// zoom keys are off (Tauri's default), so these are the only ones.
export function matchZoomShortcut(event: KeyboardEvent): ZoomAction | null {
  if (!(event.ctrlKey || event.metaKey) || event.altKey) return null;
  switch (event.key) {
    case "=":
    case "+":
      return "zoom-in";
    case "-":
    case "_":
      return "zoom-out";
    case "0":
      return "zoom-reset";
    default:
      return null;
  }
}

/// Duck-typed so the matcher stays testable without a DOM environment.
export function isTypingTarget(target: EventTarget | null): boolean {
  const el = target as { tagName?: unknown; isContentEditable?: unknown } | null;
  if (!el || typeof el.tagName !== "string") return false;
  return (
    el.tagName === "INPUT" ||
    el.tagName === "TEXTAREA" ||
    el.tagName === "SELECT" ||
    el.isContentEditable === true
  );
}

function isButtonLike(target: EventTarget | null): boolean {
  const el = target as { tagName?: unknown } | null;
  return el?.tagName === "BUTTON";
}

/// Whether the app will actually act on a matched shortcut. Transport keys
/// with nothing loaded are no-ops, so the key must keep its native behavior
/// (scrolling) instead of being swallowed by preventDefault. The scope keys act
/// only while a search field with a scope switch is on screen. Now Playing
/// opens only on a loaded track (as the player bar's cover does), and closes
/// whenever it is open.
export function isShortcutHandled(
  action: ShortcutAction,
  opts: { hasCurrent: boolean; hasQueue: boolean; hasSidebar?: boolean; hasScope?: boolean; hasNowPlaying?: boolean },
): boolean {
  switch (action) {
    case "toggle-now-playing":
      return opts.hasNowPlaying ?? opts.hasCurrent;
    // Rack and the mini player have no collapsible sidebar.
    case "toggle-sidebar":
      return opts.hasSidebar ?? true;
    case "play-pause":
    case "seek-back":
    case "seek-forward":
      return opts.hasCurrent;
    case "prev-track":
    case "next-track":
      return opts.hasQueue;
    case "search-scope-next":
    case "search-scope-prev":
      return opts.hasScope ?? false;
    default:
      return true;
  }
}

interface Chord {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  meta: boolean;
  code: string;
}

/// An accelerator's parts; null for an empty or unreadable one.
function parseChord(accelerator: string): Chord | null {
  if (!accelerator) return null;
  const chord: Chord = { ctrl: false, alt: false, shift: false, meta: false, code: "" };
  for (const token of accelerator.split("+")) {
    if (token === "Ctrl") chord.ctrl = true;
    else if (token === "Alt") chord.alt = true;
    else if (token === "Shift") chord.shift = true;
    else if (token === "Super") chord.meta = true;
    else if (chord.code === "" && token !== "") chord.code = token;
    else return null;
  }
  return chord.code === "" ? null : chord;
}

/// The US-layout code a typed character comes from. A key bound by its code
/// also answers to its character, so "/" still focuses the search on a layout
/// where "/" is not on the Slash key (the matcher used `key` before UP-D2).
const CHAR_CODES: Record<string, string> = {
  "/": "Slash",
  "\\": "Backslash",
  "-": "Minus",
  "=": "Equal",
  "[": "BracketLeft",
  "]": "BracketRight",
  ";": "Semicolon",
  "'": "Quote",
  ",": "Comma",
  ".": "Period",
  "`": "Backquote",
};

function codeOfChar(key: string): string | null {
  if (key.length !== 1) return null;
  if (/^[a-z]$/i.test(key)) return `Key${key.toUpperCase()}`;
  if (/^\d$/.test(key)) return `Digit${key}`;
  return CHAR_CODES[key] ?? null;
}

function hasCommandModifier(chord: Chord): boolean {
  return chord.ctrl || chord.alt || chord.meta;
}

/// The event's code. An event without one (some virtual keyboards and IMEs) is
/// read from its key: a named key's name is its code ("ArrowLeft", "Tab"), Space
/// is " ", and a character maps through `codeOfChar`.
function eventCode(event: KeyboardEvent): string {
  if (event.code) return event.code;
  if (event.key === " ") return "Space";
  return codeOfChar(event.key) ?? event.key;
}

/// The event's key exactly as bound: the same modifiers and the same code.
function exactly(event: KeyboardEvent, chord: Chord): boolean {
  return (
    eventCode(event) === chord.code &&
    event.ctrlKey === chord.ctrl &&
    event.altKey === chord.alt &&
    event.shiftKey === chord.shift &&
    event.metaKey === chord.meta
  );
}

/// The event typed the bound key's character, with the same Ctrl, Alt and Meta.
/// On a key with no command modifier Shift is not compared: some layouts need it
/// to type the character, and a letter's capital is the same key ("M" mutes like
/// "m"). With Ctrl, Alt or Meta it is, so Ctrl+Shift+B is not Ctrl+B.
function byCharacter(event: KeyboardEvent, chord: Chord): boolean {
  if (chord.shift) return false;
  const code = codeOfChar(event.key);
  return (
    code !== null &&
    code === chord.code &&
    event.ctrlKey === chord.ctrl &&
    event.altKey === chord.alt &&
    event.metaKey === chord.meta &&
    (!hasCommandModifier(chord) || !event.shiftKey)
  );
}

/// Map a keydown to an app action through the keys in force. Esc works while
/// typing; of the rest, only an action marked `whileTyping` does, and only on a
/// key with Ctrl, Alt or Meta (so "/" still types a slash). Esc is skipped
/// entirely when a dialog is open because the dialog owns it.
export function matchShortcut(
  event: KeyboardEvent,
  opts: { overlayOpen: boolean; shortcuts?: ShortcutTable },
): ShortcutAction | null {
  if (event.key === "Escape") return opts.overlayOpen ? null : "escape";
  const table = opts.shortcuts ?? DEFAULT_SHORTCUTS;
  const typing = isTypingTarget(event.target);
  const candidates: { def: ShortcutDef; chord: Chord }[] = [];
  for (const def of SHORTCUT_ACTIONS) {
    for (const accelerator of table[def.id]) {
      const chord = parseChord(accelerator);
      if (!chord) continue;
      if (typing && !(def.whileTyping && hasCommandModifier(chord))) continue;
      candidates.push({ def, chord });
    }
  }
  const hit =
    candidates.find(({ chord }) => exactly(event, chord)) ??
    candidates.find(({ chord }) => byCharacter(event, chord));
  if (!hit) return null;
  const action = hit.def.id;
  // A held key repeats; play/pause would flicker, so only its first press counts.
  if (action === "play-pause" && event.repeat) return null;
  // A focused button owns a bare Space or Enter (it presses the button).
  if (!hasCommandModifier(hit.chord) && !hit.chord.shift && (hit.chord.code === "Space" || hit.chord.code === "Enter") && isButtonLike(event.target)) {
    return null;
  }
  return action;
}

/// Why a key cannot be an in-app shortcut, or null when it can (UP-D2). The
/// refused keys edit text or move focus (they act while typing for the actions
/// that do), or belong to a fixed key: zoom, the preview's problem marker.
export function refusedShortcut(accelerator: string): "editing" | "fixed" | null {
  const chord = parseChord(accelerator);
  if (!chord) return null;
  const { ctrl, alt, meta, code } = chord;
  const command = ctrl || meta;
  if (!command && !alt && (code === "Tab" || code === "Enter" || code === "NumpadEnter")) return "editing";
  if (!command && !alt && (code === "Home" || code === "End")) return "editing";
  if (command && !alt && ["KeyA", "KeyC", "KeyV", "KeyX", "KeyZ", "KeyY"].includes(code)) return "editing";
  if (command && !alt && ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Backspace", "Delete", "Home", "End"].includes(code)) {
    return "editing";
  }
  if (command && !alt && ["Equal", "Minus", "Digit0", "NumpadAdd", "NumpadSubtract", "Numpad0"].includes(code)) return "fixed";
  if (command && chord.shift && !alt && code === "KeyM") return "fixed";
  return null;
}

/// The other in-app action (and its slot) that already has `accelerator`.
export function shortcutConflict(
  table: ShortcutTable,
  action: BindableAction,
  slot: number,
  accelerator: string,
): { action: BindableAction; slot: number } | null {
  const wanted = normalizeAccelerator(accelerator);
  if (!wanted) return null;
  for (const def of SHORTCUT_ACTIONS) {
    for (let at = 0; at < table[def.id].length; at += 1) {
      if (def.id === action && at === slot) continue;
      if (normalizeAccelerator(table[def.id][at]) === wanted) return { action: def.id, slot: at };
    }
  }
  return null;
}

export function shortcutLabel(action: BindableAction): string {
  const def = SHORTCUT_ACTIONS.find((entry) => entry.id === action);
  return def ? t(def.key) : action;
}
