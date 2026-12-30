<script lang="ts">
  import type { PageItem, PageSection } from "../../lib/api";
  import PageLinkGrid from "../../lib/components/PageLinkGrid.svelte";
  import { classifySection, isPlayableTrack } from "../../lib/media";
  import { useRemote } from "../context";
  import { fromPageItem, tileForItem, type Tile } from "../convert";
  import { t } from "../i18n.svelte";
  import { hrefFor, routeForItem } from "../routes";
  import Shelf from "./Shelf.svelte";
  import TrackRow from "./TrackRow.svelte";

  let { sections }: { sections: PageSection[] } = $props();
  const { actions, store } = useRemote();

  const LIST_CAP = 8;
  const playingId = $derived(store.state?.current?.trackId ?? null);

  function playTile(tile: Tile) {
    if (tile.track) void actions.play([tile.track]);
  }

  function openLink(item: PageItem): (() => void) | undefined {
    const route = routeForItem(item);
    return route ? () => (location.hash = hrefFor(route).slice(1)) : undefined;
  }
</script>

{#each sections as section, si (`${section.title}-${si}`)}
  {#if section.items.length > 0}
    {@const treatment = classifySection(section.kind, section.items)}
    {#if treatment === "list"}
      {@const rows = section.items.filter(isPlayableTrack).slice(0, LIST_CAP).map(fromPageItem)}
      <h2 class="section-title">{section.title}</h2>
      {#each rows as row, i (`${row.trackId}-${i}`)}
        <TrackRow
          track={row}
          index={i}
          active={row.trackId === playingId}
          onplay={() => actions.play(rows, i)}
          onmenu={() => actions.openTrack(row)}
        />
      {/each}
    {:else if treatment === "links"}
      <!-- Genres, moods and decades: TIDAL sends names without artwork. -->
      {#if section.title.trim()}<h2 class="section-title">{section.title}</h2>{/if}
      <PageLinkGrid items={section.items} label={section.title || t("feed.explore")} open={openLink} />
    {:else}
      <Shelf title={section.title} tiles={section.items.map(tileForItem)} onplay={playTile} />
    {/if}
  {/if}
{/each}
