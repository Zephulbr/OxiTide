import type { SourceBlock } from "./searchBlocks";
import type { SourceEntry } from "./sources.svelte";
import { t, type MessageKey } from "./i18n.svelte";

/// The sources that search: enabled and with search, in the source list's order
/// (V2-D11). Each is a scope on the search switch (UP-D1, `searchScope.svelte.ts`);
/// a source that is set up or signed in later gets its scope then.
export function searchSources(list: readonly SourceEntry[]): SourceEntry[] {
  return list.filter((entry) => entry.state !== "disabled" && entry.caps.search);
}

/// Whether a source answers a search now: ready or offline, the two states the
/// backend asks (V2-D36). A source the list does not know yet is asked, as
/// TIDAL's search always was.
export function canAnswer(entry: SourceEntry | undefined): boolean {
  return entry === undefined || entry.state === "ready" || entry.state === "offline";
}

/// What a source's tab or block says in place of results when it cannot answer.
export type SourceNotice =
  | { kind: "signedOut" }
  | { kind: "needsSetup" }
  | { kind: "unavailable" }
  | { kind: "error"; detail: string };

export function sourceNotice(entry: SourceEntry): SourceNotice | null {
  switch (entry.state) {
    case "signed_out":
      return { kind: "signedOut" };
    case "needs_setup":
      return { kind: "needsSetup" };
    case "unavailable":
      return { kind: "unavailable" };
    case "error":
      return { kind: "error", detail: entry.message ?? "" };
    default:
      return null;
  }
}

/// The sources OxiTide ships with are named by their catalog entry; any other
/// source shows the name its own module gives.
const SOURCE_NAMES: Record<string, MessageKey> = { local: "source.local" };

export function sourceLabel(entry: Pick<SourceEntry, "key" | "name">): string {
  const key = SOURCE_NAMES[entry.key];
  return key === undefined ? entry.name : t(key);
}

/// What one source's results or Top block shows, read from its state and its answer.
export interface PanelData {
  /// Its state line, in place of results, when the source cannot answer now.
  notice: SourceNotice | null;
  /// The rows to show; null until an answer (or the last one) has arrived.
  block: SourceBlock | null;
  /// Asked and not answered yet.
  busy: boolean;
  /// The message of a failed answer; "" otherwise.
  error: string;
}
