import { untrack } from "svelte";
import { api } from "./api";
import type { IconName } from "./components/Icon.svelte";
import { t } from "./i18n.svelte";
import { searchSources, sourceLabel } from "./searchTabs";
import type { SourceEntry } from "./sources.svelte";

/// The scope that asks every source that searches (UP-D1). A source's scope is
/// its own key.
export const ALL = "all";

/// The scope picked last, kept in `[ui] search_scope` so a restart starts on it.
let remembered = $state(ALL);

/// The search field on screen that answers the scope keys (UP-D2), newest last.
let steppers = $state.raw<((step: 1 | -1) => void)[]>([]);

export const searchScope = {
  /// A search field is on screen whose scope the scope keys can move.
  get canStep(): boolean {
    return steppers.length > 0;
  },
  /// A page with a search field takes the scope keys while it is mounted; the
  /// newest one answers. Returns its release.
  attach(step: (step: 1 | -1) => void): () => void {
    // Called from a mount effect: the list is read untracked, or the effect would
    // depend on the list it writes and run again.
    untrack(() => {
      steppers = [...steppers, step];
    });
    return () => {
      untrack(() => {
        steppers = steppers.filter((entry) => entry !== step);
      });
    };
  },
  /// The scope keys: the field on screen moves its scope one step.
  step(step: 1 | -1): void {
    steppers[steppers.length - 1]?.(step);
  },
  get value(): string {
    return remembered;
  },
  /// The config's value at start-up.
  load(value: string | undefined): void {
    if (value) remembered = value;
  },
  /// A pick on the switch or by its keys: remembered, and saved in the background.
  pick(scope: string): void {
    if (scope === remembered) return;
    remembered = scope;
    void api.setSearchScope(scope).catch(() => {});
  },
  /// Tests: back to All, nothing saved, no field attached.
  reset(): void {
    remembered = ALL;
    steppers = [];
  },
};

export interface ScopeOption {
  value: string;
  label: string;
  icon: IconName;
  /// The colour it takes (`data-source-tone`): the source's kind, or "all".
  tone: string;
}

/// A source's mark: on the scope switch, in the search field, and on its
/// block of results.
export function sourceIcon(entry: Pick<SourceEntry, "kind">): IconName {
  return entry.kind === "tidal" ? "tidal" : "hard-drive";
}

/// The switch's options: All, then each source that searches, in the source list's
/// order. Empty while fewer than two sources search: there is nothing to pick.
export function scopeOptions(list: readonly SourceEntry[]): ScopeOption[] {
  const searching = searchSources(list);
  if (searching.length < 2) return [];
  return [
    { value: ALL, label: t("search.scope.all"), icon: "library", tone: ALL },
    ...searching.map((entry) => ({ value: entry.key, label: sourceLabel(entry), icon: sourceIcon(entry), tone: entry.kind })),
  ];
}

/// The scope in force: the wanted one while its source still searches, else All.
/// With one source that searches it is that source (no switch shows, and its own
/// results view beats a one-block overview). The wanted scope is not changed, so a
/// source that comes back gets its scope again.
export function resolveScope(list: readonly SourceEntry[], wanted: string): string {
  const keys = searchSources(list).map((entry) => entry.key);
  if (keys.length === 1) return keys[0];
  return wanted === ALL || keys.includes(wanted) ? wanted : ALL;
}

/// Whether `scope` asks source `key`.
export function inScope(scope: string, key: string): boolean {
  return scope === ALL || scope === key;
}

/// The scope after `current`, one step forward or back, wrapping; null when there
/// is no switch.
export function stepScope(list: readonly SourceEntry[], current: string, step: 1 | -1): string | null {
  const options = scopeOptions(list);
  if (options.length === 0) return null;
  const at = Math.max(
    0,
    options.findIndex((option) => option.value === current),
  );
  return options[(at + step + options.length) % options.length].value;
}

/// The search field's placeholder for a scope: "Search TIDAL", "Search Local", or
/// "Search your sources" for All.
export function scopePlaceholder(list: readonly SourceEntry[], scope: string): string {
  const resolved = resolveScope(list, scope);
  if (resolved === ALL) {
    const keys = searchSources(list).map((entry) => entry.key);
    return keys.length > 0 && keys.every((key) => key === "tidal") ? t("search.placeholder") : t("search.placeholderAll");
  }
  if (resolved === "tidal") return t("search.placeholder");
  const entry = list.find((source) => source.key === resolved);
  return entry ? t("search.placeholderIn", { source: sourceLabel(entry) }) : t("search.placeholderAll");
}
