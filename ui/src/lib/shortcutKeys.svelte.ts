import { api } from "./api";
import { effectiveShortcuts, type BindableAction, type ShortcutTable } from "./shortcuts";

/// The user's changes to the in-app shortcuts (`[shortcuts]`, UP-D2): action id
/// → its keys. Everything else keeps its default.
let changes = $state.raw<Record<string, readonly string[]>>({});

export const shortcutKeys = {
  /// The keys in force for every action.
  get table(): ShortcutTable {
    return effectiveShortcuts(changes);
  },
  /// Whether any action has keys other than its default.
  get changed(): boolean {
    return Object.keys(changes).length > 0;
  },
  /// The config's table at start-up.
  load(stored: Record<string, string[]> | undefined): void {
    changes = { ...(stored ?? {}) };
  },
  /// New keys for `action` (null: back to its default), and with `replace` the
  /// keys another action keeps after giving one up, in one write. Shown at once;
  /// a failed save puts the old keys back and rethrows.
  async set(
    action: BindableAction,
    keys: readonly string[] | null,
    replace: { action: BindableAction; keys: readonly string[] } | null = null,
  ): Promise<void> {
    const before = changes;
    const next = { ...changes };
    if (keys === null) delete next[action];
    else next[action] = keys;
    if (replace) next[replace.action] = replace.keys;
    changes = next;
    try {
      await api.setShortcut(action, keys ? [...keys] : null, replace ? [replace.action, [...replace.keys]] : null);
    } catch (error) {
      changes = before;
      throw error;
    }
  },
  /// Every action back to its default.
  async reset(): Promise<void> {
    const before = changes;
    changes = {};
    try {
      await api.resetShortcuts();
    } catch (error) {
      changes = before;
      throw error;
    }
  },
};
