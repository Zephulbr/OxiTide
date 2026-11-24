/// Tracks, albums, artists, playlists and artwork cross the app as typed
/// refs over one string form, `<source>:<id>` (V2-D19). The kind aliases are
/// documentation: TypeScript sees them all as `Ref`.
export type Ref = `${string}:${string}`;
export type TrackRef = Ref;
export type AlbumRef = Ref;
export type ArtistRef = Ref;
export type PlaylistRef = Ref;
export type ArtRef = Ref;

/// Source instance keys are lowercase words with dashes; `http` and `https`
/// stay unavailable because 1.x stored absolute URLs where a source goes.
const SOURCE_KEY = /^[a-z][a-z0-9-]{0,31}$/;
const DIGITS = /^\d+$/;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function isSourceKey(source: string): boolean {
  return SOURCE_KEY.test(source) && source !== "http" && source !== "https";
}

function isHttpUrl(value: string): boolean {
  return value.startsWith("http://") || value.startsWith("https://");
}

/// Builds a ref from an explicit source and id. `url` and `oxitide` are
/// reserved for absolute image URLs and app-owned items but are valid here.
export function makeRef(source: string, id: string): Ref | null {
  if (!isSourceKey(source) || id === "") return null;
  return `${source}:${id}`;
}

/// TIDAL's numeric ids as a ref. A string id must be all digits; a number
/// must be a non-negative safe integer.
export function tidalRef(id: number | string): Ref | null {
  if (typeof id === "number") {
    return Number.isSafeInteger(id) && id >= 0 ? `tidal:${id}` : null;
  }
  return DIGITS.test(id) ? `tidal:${id}` : null;
}

/// A TIDAL DTO's own id as a ref. `tidalRef` validates ids that come from
/// outside; a field typed `number` by a TIDAL model is the source's own id and
/// the boundary trusts it, so this never fails.
export function tidalDtoRef(id: number): Ref {
  return `tidal:${id}`;
}

/// A TIDAL catalogue artist list as shared-surface artist links (core's
/// `ArtistLink` shape). TIDAL's DTOs keep `{ id, name }` (V2-D20).
export function tidalArtistLinks(
  artists: readonly { id: number; name: string }[],
): { ref: Ref; name: string }[] {
  return artists.map((artist) => ({ ref: tidalDtoRef(artist.id), name: artist.name }));
}

/// Splits a ref at its first colon; the id may contain colons of its own.
/// Returns null for anything that is not a canonical ref.
export function parseRef(value: string): { source: string; id: string } | null {
  const colon = value.indexOf(":");
  if (colon <= 0) return null;
  const source = value.slice(0, colon);
  const id = value.slice(colon + 1);
  if (id === "" || !isSourceKey(source)) return null;
  return { source, id };
}

/// The source key of a ref, or "" when the value has no colon.
export function refSource(ref: Ref): string {
  const colon = ref.indexOf(":");
  return colon < 0 ? "" : ref.slice(0, colon);
}

/// The source key of the user's own music folders (V2-D11). It lives with the ref helpers
/// so the phone remote can read it without the desktop catalog.
export const LOCAL_SOURCE = "local";

/// True when a ref names a local file. Every stream readout asks this one question (V2-D18):
/// a local stream shows its format line, never a TIDAL tier.
export function isLocalRef(ref: Ref | null | undefined): boolean {
  return ref != null && refSource(ref) === LOCAL_SOURCE;
}

/// The id of a ref: everything after the first colon, colons included.
export function refId(ref: Ref): string {
  const colon = ref.indexOf(":");
  return colon < 0 ? "" : ref.slice(colon + 1);
}

/// The numeric TIDAL id behind a ref, for the TIDAL-only pages and commands
/// that still take numbers (V2-D20). Other sources, and ids that do not fit a
/// JavaScript safe integer, have none.
export function tidalId(ref: Ref): number | null {
  const parsed = parseRef(ref);
  if (!parsed || parsed.source !== "tidal" || !DIGITS.test(parsed.id)) return null;
  const id = Number(parsed.id);
  return Number.isSafeInteger(id) ? id : null;
}

/// True for a string in canonical ref form.
export function isRef(value: unknown): value is Ref {
  return typeof value === "string" && parseRef(value) !== null;
}

/// 1.x track ids: a number or an all-digit string (map keys) become
/// `tidal:<n>`; a canonical ref passes through (V2-D34).
export function trackRefFromLegacy(value: number | string): TrackRef | null {
  if (typeof value === "number") return tidalRef(value);
  if (isRef(value)) return value;
  return DIGITS.test(value) ? tidalRef(value) : null;
}

/// 1.x artwork: a dashed TIDAL UUID becomes `tidal:<uuid>`, an absolute
/// `http(s)` URL becomes `url:<url>`, a canonical ref passes through, and
/// anything else (including null) is unreadable (V2-D34).
export function artRefFromLegacy(value: string | null | undefined): ArtRef | null {
  if (!value) return null;
  if (isRef(value)) return value;
  if (UUID.test(value)) return `tidal:${value}`;
  if (isHttpUrl(value)) return `url:${value}`;
  return null;
}

/// 1.x session play sources: a dashed TIDAL playlist UUID becomes
/// `tidal:<uuid>`; `oxitide:<uuid>` refs pass through (V2-D34).
export function playlistRefFromLegacy(value: string): PlaylistRef | null {
  if (isRef(value)) return value;
  return UUID.test(value) ? `tidal:${value}` : null;
}

/// The source key of OxiTide's own playlists (V2-D21). A playlist route carries the
/// full ref (`oxitide:<uuid>`); TIDAL's keeps its bare UUID.
export const OXITIDE_SOURCE = "oxitide";

/// True for an `oxitide:` playlist ref. A bare UUID (TIDAL's playlist route id) and
/// any other ref are not.
export function isOxitidePlaylistRef(value: string): value is PlaylistRef {
  return parseRef(value)?.source === OXITIDE_SOURCE;
}

/// A stable numeric seed for visuals derived from a ref. A TIDAL ref keeps its
/// own id, so the wave drawn for a TIDAL track does not change; any other
/// source is hashed from its text (FNV-1a, a positive 32-bit result).
export function refSeed(ref: Ref): number {
  const id = tidalId(ref);
  if (id !== null) return id;
  let hash = 2166136261;
  for (let i = 0; i < ref.length; i++) {
    hash ^= ref.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}
