import type { SourceInfo } from "../lib/api";

/// Which sources the phone can browse (V2-D13). The PC answers `get_sources`; the phone
/// only decides what to offer. Pure, so the Library page and its tests share one rule.

/// The Local library can be browsed: it is switched on and its index can answer. A drive
/// that is away still lists (the rows say "Unavailable"); a source that is off, has no
/// folder yet, or failed to open has nothing to show.
export function localBrowsable(sources: readonly SourceInfo[] | null): boolean {
  const local = sources?.find((source) => source.key === "local");
  return !!local && (local.state === "ready" || local.state === "unavailable");
}

/// What the tabs' pages were built from. A different answer means they are built again.
export function sourcesKey(sources: readonly SourceInfo[]): string {
  return sources.map((source) => `${source.key}:${source.state}`).join(" ");
}

/// TIDAL's pages are offered unless TIDAL is known to be off or signed out. With no
/// answer from the PC the phone offers them, as it did before sources existed.
export function tidalBrowsable(sources: readonly SourceInfo[] | null): boolean {
  if (sources === null) return true;
  const tidal = sources.find((source) => source.key === "tidal");
  return !!tidal && tidal.state !== "disabled" && tidal.state !== "signed_out";
}
