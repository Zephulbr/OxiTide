import { describe, expect, it } from "vitest";
import {
  DEFAULT_SHORTCUTS, effectiveShortcuts, escapeTarget, FIXED_SHORTCUTS, isShortcutHandled, isTypingTarget,
  matchShortcut, matchZoomShortcut, refusedShortcut, SHORTCUT_ACTIONS, SHORTCUT_SLOTS, shortcutConflict,
} from "./shortcuts";

function keyEvent(key: string, overrides: Partial<KeyboardEvent> = {}): KeyboardEvent {
  return {
    key,
    repeat: false,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    target: null,
    ...overrides,
  } as unknown as KeyboardEvent;
}

function target(tagName: string, isContentEditable = false): EventTarget {
  return { tagName, isContentEditable } as unknown as EventTarget;
}

const app = { overlayOpen: false };

describe("matchShortcut", () => {
  it("maps every documented key", () => {
    expect(matchShortcut(keyEvent(" "), app)).toBe("play-pause");
    expect(matchShortcut(keyEvent("ArrowLeft"), app)).toBe("seek-back");
    expect(matchShortcut(keyEvent("ArrowRight"), app)).toBe("seek-forward");
    expect(matchShortcut(keyEvent("ArrowLeft", { shiftKey: true }), app)).toBe("prev-track");
    expect(matchShortcut(keyEvent("ArrowRight", { shiftKey: true }), app)).toBe("next-track");
    expect(matchShortcut(keyEvent("ArrowUp"), app)).toBe("volume-up");
    expect(matchShortcut(keyEvent("ArrowDown"), app)).toBe("volume-down");
    expect(matchShortcut(keyEvent("m"), app)).toBe("toggle-mute");
    expect(matchShortcut(keyEvent("M"), app)).toBe("toggle-mute");
    expect(matchShortcut(keyEvent("f", { ctrlKey: true }), app)).toBe("focus-search");
    expect(matchShortcut(keyEvent("/"), app)).toBe("focus-search");
    expect(matchShortcut(keyEvent("ArrowLeft", { altKey: true }), app)).toBe("history-back");
    expect(matchShortcut(keyEvent("ArrowRight", { altKey: true }), app)).toBe("history-forward");
    expect(matchShortcut(keyEvent("b", { ctrlKey: true }), app)).toBe("toggle-sidebar");
    expect(matchShortcut(keyEvent("q"), app)).toBe("toggle-queue");
    expect(matchShortcut(keyEvent("Q"), app)).toBe("toggle-queue");
    expect(matchShortcut(keyEvent("Escape"), app)).toBe("escape");
  });

  it("only takes the panel keys without extra modifiers or while not typing", () => {
    expect(matchShortcut(keyEvent("b"), app)).toBeNull();
    expect(matchShortcut(keyEvent("b", { ctrlKey: true, shiftKey: true }), app)).toBeNull();
    expect(matchShortcut(keyEvent("q", { ctrlKey: true }), app)).toBeNull();
    expect(matchShortcut(keyEvent("q", { target: target("INPUT") }), app)).toBeNull();
    expect(
      matchShortcut(keyEvent("b", { ctrlKey: true, target: target("INPUT") }), app),
    ).toBeNull();
  });

  it("ignores shortcuts while typing except Esc and Ctrl+F", () => {
    const input = target("INPUT");

    expect(matchShortcut(keyEvent(" ", { target: input }), app)).toBeNull();
    expect(matchShortcut(keyEvent("ArrowUp", { target: input }), app)).toBeNull();
    expect(matchShortcut(keyEvent("ArrowLeft", { target: input }), app)).toBeNull();
    expect(matchShortcut(keyEvent("m", { target: input }), app)).toBeNull();
    expect(matchShortcut(keyEvent("/", { target: input }), app)).toBeNull();
    expect(matchShortcut(keyEvent("Escape", { target: input }), app)).toBe("escape");
    expect(matchShortcut(keyEvent("f", { ctrlKey: true, target: input }), app)).toBe(
      "focus-search",
    );
  });

  it("ignores a held Space repeat but allows seek and volume repeats", () => {
    expect(matchShortcut(keyEvent(" ", { repeat: true }), app)).toBeNull();
    expect(matchShortcut(keyEvent("ArrowRight", { repeat: true }), app)).toBe("seek-forward");
    expect(matchShortcut(keyEvent("ArrowUp", { repeat: true }), app)).toBe("volume-up");
  });

  it("leaves Space on a focused button to the button", () => {
    expect(matchShortcut(keyEvent(" ", { target: target("BUTTON") }), app)).toBeNull();
  });

  it("skips Esc when a dialog owns it", () => {
    expect(matchShortcut(keyEvent("Escape"), { overlayOpen: true })).toBeNull();
  });
});

describe("matchZoomShortcut", () => {
  it("maps Ctrl+= / Ctrl++ / Ctrl+− / Ctrl+0, also while typing", () => {
    const input = target("INPUT");
    expect(matchZoomShortcut(keyEvent("=", { ctrlKey: true }))).toBe("zoom-in");
    expect(matchZoomShortcut(keyEvent("+", { ctrlKey: true, shiftKey: true }))).toBe("zoom-in");
    expect(matchZoomShortcut(keyEvent("-", { ctrlKey: true }))).toBe("zoom-out");
    expect(matchZoomShortcut(keyEvent("0", { ctrlKey: true, target: input }))).toBe("zoom-reset");
  });

  it("needs Ctrl and no Alt", () => {
    expect(matchZoomShortcut(keyEvent("="))).toBeNull();
    expect(matchZoomShortcut(keyEvent("0"))).toBeNull();
    expect(matchZoomShortcut(keyEvent("=", { ctrlKey: true, altKey: true }))).toBeNull();
    expect(matchZoomShortcut(keyEvent("b", { ctrlKey: true }))).toBeNull();
  });
});

describe("isTypingTarget", () => {
  it("accepts inputs, textareas, selects, and contenteditable", () => {
    expect(isTypingTarget(target("INPUT"))).toBe(true);
    expect(isTypingTarget(target("TEXTAREA"))).toBe(true);
    expect(isTypingTarget(target("SELECT"))).toBe(true);
    expect(isTypingTarget(target("DIV", true))).toBe(true);
  });

  it("rejects everything else", () => {
    expect(isTypingTarget(null)).toBe(false);
    expect(isTypingTarget(target("DIV"))).toBe(false);
    expect(isTypingTarget(target("BUTTON"))).toBe(false);
  });
});

describe("rebound shortcuts (UP-D2)", () => {
  const withCode = (code: string, key: string, overrides: Partial<KeyboardEvent> = {}) =>
    keyEvent(key, { code, ...overrides } as Partial<KeyboardEvent>);

  it("cycles the search scope with Ctrl+Tab and Ctrl+Shift+Tab, also while typing", () => {
    const input = target("INPUT");
    expect(matchShortcut(withCode("Tab", "Tab", { ctrlKey: true }), app)).toBe("search-scope-next");
    expect(matchShortcut(withCode("Tab", "Tab", { ctrlKey: true, shiftKey: true }), app)).toBe("search-scope-prev");
    expect(matchShortcut(withCode("Tab", "Tab", { ctrlKey: true, target: input }), app)).toBe("search-scope-next");
    expect(matchShortcut(withCode("Tab", "Tab"), app)).toBeNull();
  });

  it("follows the keys in force, and an emptied default no longer acts", () => {
    const shortcuts = effectiveShortcuts({ "toggle-queue": ["Ctrl+KeyJ", ""], "toggle-mute": ["", ""] });
    expect(matchShortcut(withCode("KeyJ", "j", { ctrlKey: true }), { overlayOpen: false, shortcuts })).toBe("toggle-queue");
    expect(matchShortcut(withCode("KeyQ", "q"), { overlayOpen: false, shortcuts })).toBeNull();
    expect(matchShortcut(withCode("KeyM", "m"), { overlayOpen: false, shortcuts })).toBeNull();
  });

  it("matches a bound key by its character on another layout, but not across Ctrl+Shift", () => {
    // German layout: "/" is Shift+7, whose code is Digit7.
    expect(matchShortcut(withCode("Digit7", "/", { shiftKey: true }), app)).toBe("focus-search");
    expect(matchShortcut(withCode("KeyB", "B", { ctrlKey: true, shiftKey: true }), app)).toBeNull();
  });

  it("acts while typing only for a key with Ctrl, Alt or Meta on an action that allows it", () => {
    const shortcuts = effectiveShortcuts({ "search-scope-next": ["F6", ""] });
    const input = target("INPUT");
    expect(matchShortcut(withCode("F6", "F6", { target: input }), { overlayOpen: false, shortcuts })).toBeNull();
    expect(matchShortcut(withCode("F6", "F6"), { overlayOpen: false, shortcuts })).toBe("search-scope-next");
  });

  it("refuses keys that edit text, move focus, or are fixed", () => {
    for (const key of ["Ctrl+KeyC", "Ctrl+KeyV", "Ctrl+ArrowLeft", "Tab", "Shift+Tab", "Enter", "Home", "Ctrl+Backspace"]) {
      expect(refusedShortcut(key), key).toBe("editing");
    }
    for (const key of ["Ctrl+Equal", "Ctrl+Shift+Equal", "Ctrl+Minus", "Ctrl+Digit0", "Ctrl+NumpadAdd", "Ctrl+Shift+KeyM"]) {
      expect(refusedShortcut(key), key).toBe("fixed");
    }
    for (const key of ["Ctrl+Tab", "KeyQ", "Alt+KeyS", "F6", "Space"]) {
      expect(refusedShortcut(key), key).toBeNull();
    }
  });

  it("finds the action that already has a key, in either slot", () => {
    expect(shortcutConflict(DEFAULT_SHORTCUTS, "toggle-queue", 0, "Slash")).toEqual({ action: "focus-search", slot: 1 });
    expect(shortcutConflict(DEFAULT_SHORTCUTS, "focus-search", 1, "Slash")).toBeNull();
    expect(shortcutConflict(DEFAULT_SHORTCUTS, "toggle-queue", 0, "Alt+KeyZ")).toBeNull();
  });

  it("reads a stored table over the defaults, ignoring actions this build does not know", () => {
    const table = effectiveShortcuts({ "toggle-queue": ["KeyW"], "no-such-action": ["KeyX", ""] });
    expect(table["toggle-queue"]).toEqual(["KeyW", ""]);
    expect(table["focus-search"]).toEqual(["Ctrl+KeyF", "Slash"]);
    expect(Object.keys(table)).toHaveLength(SHORTCUT_ACTIONS.length);
  });

  it("lists every rebindable action once, with a name", () => {
    const ids = SHORTCUT_ACTIONS.map((def) => def.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const def of SHORTCUT_ACTIONS) expect(def.defaults).toHaveLength(SHORTCUT_SLOTS);
    expect(FIXED_SHORTCUTS).toHaveLength(2);
  });
});

describe("Now Playing's key", () => {
  it("is N by default, and not while typing", () => {
    expect(matchShortcut(keyEvent("n", { code: "KeyN" } as Partial<KeyboardEvent>), app)).toBe("toggle-now-playing");
    expect(matchShortcut(keyEvent("n", { code: "KeyN", target: target("INPUT") } as Partial<KeyboardEvent>), app)).toBeNull();
  });

  it("opens only on a loaded track, and closes whenever it is open", () => {
    const idle = { hasCurrent: false, hasQueue: false };
    expect(isShortcutHandled("toggle-now-playing", idle)).toBe(false);
    expect(isShortcutHandled("toggle-now-playing", { ...idle, hasCurrent: true })).toBe(true);
    expect(isShortcutHandled("toggle-now-playing", { ...idle, hasNowPlaying: true })).toBe(true);
    expect(isShortcutHandled("toggle-now-playing", { hasCurrent: true, hasQueue: true, hasNowPlaying: false })).toBe(false);
  });
});

describe("isShortcutHandled: the scope keys", () => {
  it("act only with a search field that has a scope switch", () => {
    const idle = { hasCurrent: false, hasQueue: false };
    expect(isShortcutHandled("search-scope-next", idle)).toBe(false);
    expect(isShortcutHandled("search-scope-prev", { ...idle, hasScope: true })).toBe(true);
  });
});

describe("isShortcutHandled", () => {
  it("leaves transport keys to the browser when nothing is loaded", () => {
    const idle = { hasCurrent: false, hasQueue: false };

    expect(isShortcutHandled("play-pause", idle)).toBe(false);
    expect(isShortcutHandled("seek-back", idle)).toBe(false);
    expect(isShortcutHandled("seek-forward", idle)).toBe(false);
    expect(isShortcutHandled("prev-track", idle)).toBe(false);
    expect(isShortcutHandled("next-track", idle)).toBe(false);
  });

  it("handles transport keys once a track or queue exists", () => {
    expect(isShortcutHandled("play-pause", { hasCurrent: true, hasQueue: false })).toBe(true);
    expect(isShortcutHandled("seek-forward", { hasCurrent: true, hasQueue: false })).toBe(true);
    expect(isShortcutHandled("prev-track", { hasCurrent: false, hasQueue: true })).toBe(true);
    expect(isShortcutHandled("next-track", { hasCurrent: false, hasQueue: true })).toBe(true);
  });

  it("always handles volume, search, history, and escape", () => {
    const idle = { hasCurrent: false, hasQueue: false };
    for (const action of [
      "volume-up",
      "volume-down",
      "toggle-mute",
      "focus-search",
      "history-back",
      "history-forward",
      "toggle-sidebar",
      "toggle-queue",
      "escape",
    ] as const) {
      expect(isShortcutHandled(action, idle)).toBe(true);
    }
  });

  it("leaves Ctrl+B alone where there is no sidebar", () => {
    const idle = { hasCurrent: false, hasQueue: false, hasSidebar: false };
    expect(isShortcutHandled("toggle-sidebar", idle)).toBe(false);
  });
});

describe("escapeTarget", () => {
  const none = {
    menuOpen: false,
    miniActive: false,
    miniQueueOpen: false,
    nowPlayingOpen: false,
    queueOpen: false,
  };

  it("resolves the documented order, most modal first", () => {
    expect(escapeTarget({ ...none, queueOpen: true })).toBe("queue");
    expect(escapeTarget({ ...none, nowPlayingOpen: true, queueOpen: true })).toBe("now-playing");
    expect(
      escapeTarget({ ...none, miniActive: true, nowPlayingOpen: true, queueOpen: true }),
    ).toBe("exit-mini");
    expect(
      escapeTarget({ ...none, miniActive: true, miniQueueOpen: true, nowPlayingOpen: true }),
    ).toBe("mini-queue");
    expect(
      escapeTarget({ ...none, menuOpen: true, miniActive: true, miniQueueOpen: true }),
    ).toBe("menu");
  });

  it("returns null when nothing owns Esc", () => {
    expect(escapeTarget(none)).toBeNull();
  });

  it("ignores a stale mini queue flag when mini is not active", () => {
    expect(escapeTarget({ ...none, miniQueueOpen: true })).toBeNull();
  });
});
