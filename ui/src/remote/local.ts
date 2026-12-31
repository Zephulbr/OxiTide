import type { RemoteApi } from "./api";
import { localMixTile, type Tile } from "./convert";

/// Local's mixes (V2-D15) as tiles: one per shelf the PC lists, the mixes by sound after the others.
export async function localMixTiles(api: Pick<RemoteApi, "localMixes" | "localSoundMixes">): Promise<Tile[]> {
  const [shelves, sound] = await Promise.all([
    api.localMixes(),
    // The others still show when the mixes by sound cannot be read.
    api.localSoundMixes().then(
      (answer) => answer.shelves,
      () => [],
    ),
  ]);
  return [...shelves, ...sound].map(localMixTile);
}
