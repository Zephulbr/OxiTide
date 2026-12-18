import { sortName } from "./artistSort";
import type { ArtistRef, ArtRef } from "./refs";

/// One artist as the Artists page's name index (`ArtistIndex`) and its panel
/// (`ArtistSpotlight`) draw it, whichever source it comes from.
export interface IndexArtist {
  /// Unique within the list (the `{#each}` key).
  key: string;
  /// The artist's ref; null for an own profile that has no artist page.
  ref: ArtistRef | null;
  name: string;
  picture: ArtRef | string | null | undefined;
  covers: readonly ArtRef[];
  /// A quiet line under the name ("Your profile").
  sub?: string;
}

/// A name split where its leading "The" ends, so the index can set the article
/// lighter: `["The", "Animals"]`; `["", name]` when there is none.
export function articleSplit(name: string): [string, string] {
  const trimmed = name.trim();
  const rest = sortName(trimmed);
  if (rest === trimmed) return ["", name];
  return [trimmed.slice(0, trimmed.length - rest.length).trim(), rest];
}
