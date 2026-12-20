import { parseRef } from "./refs";

/// The sizes art is asked for. Local covers are rendered at the same steps
/// (`local_art::SIZES` on the PC), so any of them works for a `local:` ref too.
export type CoverSize = 80 | 160 | 320 | 480 | 640 | 750 | 1280;

/// Artist pictures come in two CDN families (checked live 2026-12-19):
/// older ones are served only at 160/320/480/750 (403 at 640), newer uploads
/// at 80/160/320/640/750/1080/1280 (403 at 480). Only 160, 320 and 750 work
/// for both, so a picture is always asked for at one of them. Album covers
/// keep using 640.
export const ARTIST_PICTURE_SIZE: CoverSize = 750;

/// The size to ask for an artist picture drawn at about `shown` px: the
/// smallest of 160/320/750 that covers it, which both families serve.
export function artistPictureSize(shown: CoverSize): CoverSize {
  if (shown <= 160) return 160;
  if (shown <= 320) return 320;
  return ARTIST_PICTURE_SIZE;
}

/// An artist's image: the picture, else the album cover TIDAL falls back to.
/// The fallback is an album image (403 at 480), so it pairs with 640.
export function artistArt(artist: {
  picture?: string | null;
  cover_fallback?: string | null;
}): { uuid: string | null; size: CoverSize } {
  if (artist.picture) return { uuid: artist.picture, size: ARTIST_PICTURE_SIZE };
  return { uuid: artist.cover_fallback ?? null, size: 640 };
}

/// TIDAL serves artwork from an unauthenticated CDN keyed by the dashed
/// uuid exploded into a path. Mix rows from `pages/*` endpoints instead carry
/// a ready-made absolute url (the `images` object); pass those through.
/// An `ArtRef` names the same two forms by source: `tidal:<uuid>` is the CDN
/// key, `url:<url>` the ready-made image. `local:<hash>` is served by the
/// `oxiart` protocol (V2-D30). Verified against the live API in the smoke
/// checklist (plan10-smoke.md).
export function coverUrl(art: string, size: CoverSize): string {
  if (!art) return "";
  const ref = parseRef(art);
  if (ref) {
    if (ref.source === "tidal") return ref.id === "" ? "" : cdnUrl(ref.id, size);
    if (ref.source === "url") return isHttpUrl(ref.id) ? ref.id : "";
    if (ref.source === "local") return ref.id === "" ? "" : localUrl(ref.id, size);
    return "";
  }
  if (isHttpUrl(art)) return art;
  // Every other source is unserved for now, and a ref always has a colon;
  // a colonless value is the 1.x bare uuid.
  if (art.includes(":")) return "";
  return cdnUrl(art, size);
}

function cdnUrl(uuid: string, size: CoverSize): string {
  return `https://resources.tidal.com/images/${uuid.replace(/-/g, "/")}/${size}x${size}.jpg`;
}

/// The part of Tauri's injected runtime that builds asset URLs. `@tauri-apps/api/core`'s
/// `convertFileSrc` delegates to it; this module reads it from the global instead of
/// importing the package, because the phone bundle imports this file and may not import
/// anything from `@tauri-apps`. A page without the desktop runtime has no local covers.
interface TauriInternals {
  convertFileSrc?: (filePath: string, protocol?: string) => string;
}

/// The `oxiart` URL of a local cover at a size (V2-D30). The id is the content hash
/// the scanner wrote; `convertFileSrc` percent-encodes the separator, and the protocol
/// decodes it.
function localUrl(id: string, size: CoverSize): string {
  const runtime = (globalThis as { __TAURI_INTERNALS__?: TauriInternals }).__TAURI_INTERNALS__;
  return runtime?.convertFileSrc ? runtime.convertFileSrc(`${id}/${size}`, "oxiart") : "";
}

function isHttpUrl(value: string): boolean {
  return value.startsWith("http://") || value.startsWith("https://");
}

/// Pick the tiles for an imageless playlist's collage: album covers in track
/// order, deduplicated, repeat-filled up to `tiles` entries. One distinct
/// album stays a single tile; none yields an empty list (caller falls back).
export function collageCovers(
  covers: (string | null | undefined)[],
  tiles = 4,
): string[] {
  const distinct: string[] = [];
  for (const cover of covers) {
    if (!cover || distinct.includes(cover)) continue;
    distinct.push(cover);
    if (distinct.length === tiles) break;
  }
  if (distinct.length <= 1) return distinct;
  return Array.from({ length: tiles }, (_, i) => distinct[i % distinct.length]);
}
