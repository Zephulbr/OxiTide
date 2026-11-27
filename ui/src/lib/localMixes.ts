import { api, type LocalMixOrder, type LocalMixShelf, type TrackSummary } from "./api";
import { errorMessage } from "./errors";
import { t } from "./i18n.svelte";
import { LIBRARY_PAGE } from "./libraryPager.svelte";
import { playLocalRows } from "./localPlayback";
import { hasMixOrders, mixOrderFor } from "./mixOrder";
import { mixTitle } from "./mixTitle";
import type { Nav, Route } from "./nav.svelte";
import type { PlayFrom } from "./playSource.svelte";
import { isLocalRef, refId, type TrackRef } from "./refs";
import { settingsJump } from "./settingsJump.svelte";
import type { Toasts } from "./toasts.svelte";
import { invalidateLocalMixes } from "./viewData";

/// Local's mixes as the pages use them (V2-D15, M6 T45): the "From mix" line, the gone-mix
/// test, and playing a whole mix from a card.

/// What the backend says for a mix id that is not (or is no longer) a mix: a genre or
/// decade shelf drops below its minimum, an artist has too few tracks. Matched by text,
/// as the library's own errors are (`libraryErrorMessage`).
const GONE = "not in the library any more";

export function isMixGone(message: string): boolean {
  return message.includes(GONE);
}

/// What a local track's *Similar vibe* menu entry runs: opening the mix seeded by it (V2-D15,
/// the PC's `similar:<track id>`). `undefined`, so no entry, for another source's track and
/// where the surface cannot open a page.
export function openSimilarVibe(ref: TrackRef, go: ((route: Route) => void) | undefined): (() => void) | undefined {
  if (!go || !isLocalRef(ref)) return undefined;
  return () => go({ name: "local-mix", id: `similar:${refId(ref)}` });
}

/// Settings at *Analyse library*, which the sound mixes need (Home's row, a mix page's empty
/// state).
export function openAnalysisSetting(nav: Pick<Nav, "goto">) {
  settingsJump.request("local-analysis");
  nav.goto({ name: "settings" });
}

/// The player bar's "From mix …" line for a mix, which opens the mix's page.
export function mixOrigin(mix: Pick<LocalMixShelf, "id" | "kind" | "parts">): PlayFrom {
  return { kind: "mix", name: mixTitle(mix), route: { name: "local-mix", id: mix.id } };
}

/// A mix's rows in one order. Only "flow" is passed on, so a default read is the plain
/// call. A mix is at most 100 tracks, so this is one page; the loop stays in case it grows.
export async function loadMixRows(id: string, order: LocalMixOrder = "mix"): Promise<TrackSummary[]> {
  const rows: TrackSummary[] = [];
  for (;;) {
    const range = { offset: rows.length, limit: LIBRARY_PAGE };
    const page = await (order === "flow" ? api.localMix(id, range, order) : api.localMix(id, range));
    rows.push(...page.items.items);
    if (page.items.items.length === 0 || rows.length >= page.items.total) return rows;
  }
}

/// Plays a mix from a card on Home, in the order last chosen on its page for this run
/// (`mixOrder.ts`). A mix that has gone says so, and the shelves are asked again; any
/// other failure is a toast.
export async function playMix(mix: LocalMixShelf, toasts: Toasts, shuffle = false): Promise<void> {
  try {
    const rows = await loadMixRows(mix.id, hasMixOrders(mix.kind) ? mixOrderFor(mix.id) : "mix");
    playLocalRows(mixOrigin(mix), rows, 0, toasts, shuffle);
  } catch (e) {
    if (isMixGone(String(e))) {
      invalidateLocalMixes();
      toasts.show(t("local.mix.gone"), { severity: "info" });
    } else {
      toasts.show(errorMessage(e), { severity: "error" });
    }
  }
}
