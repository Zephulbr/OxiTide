<script lang="ts">
  import type { Favorites } from "../favorites.svelte";
  import type { Nav } from "../nav.svelte";
  import type { Player } from "../player.svelte";
  import type { PlaylistActions } from "../playlists.svelte";
  import type { TrackRow } from "../rows";
  import type { BlockKind } from "../searchBlocks";
  import type { PanelData } from "../searchTabs";
  import type { Toasts } from "../toasts.svelte";
  import { t } from "../i18n.svelte";
  import EmptyState from "./EmptyState.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import SourcePanel from "./SourcePanel.svelte";

  /// One source's block on Top: its mark and name, and what it shows.
  interface TopBlock {
    key: string;
    label: string;
    icon: IconName;
    /// The mark's colour (`data-source-tone`): the source's kind.
    tone: string;
    data: PanelData;
  }

  let {
    blocks,
    query,
    onOpen,
    onPlay,
    onRetry,
    onSetUp,
    nav,
    player,
    favorites,
    playlistActions,
    toasts,
  }: {
    blocks: readonly TopBlock[];
    /// The query the blocks answer.
    query: string;
    /// Opens a source's tab on a type (`all` for its whole overview).
    onOpen: (key: string, kind: BlockKind) => void;
    onPlay: (key: string, track: TrackRow | undefined, shuffle: boolean) => void;
    onRetry: (key: string) => void;
    onSetUp: (key: string) => (() => void) | undefined;
    nav: Nav;
    player: Player;
    favorites: Favorites;
    playlistActions: PlaylistActions;
    toasts: Toasts;
  } = $props();
</script>

{#if blocks.length === 0}
  <EmptyState message={t("search.noSources")} />
{:else}
  {#each blocks as block (block.key)}
    <section class="source-block" aria-labelledby={`top-${block.key}`}>
      <div class="block-head">
        <h3 id={`top-${block.key}`}>
          <span class="mark" data-source-tone={block.tone} aria-hidden="true"><Icon name={block.icon} size={18} /></span>
          {block.label}
        </h3>
        <button
          type="button"
          class="view-all"
          aria-label={t("search.seeAllIn", { source: block.label })}
          onclick={() => onOpen(block.key, "all")}
        >{t("search.seeAll")}</button>
      </div>
      <SourcePanel
        name={block.label}
        data={block.data}
        {query}
        kind="all"
        compact
        onKind={(kind) => onOpen(block.key, kind)}
        onPlay={(track, shuffle) => onPlay(block.key, track, shuffle)}
        onRetry={() => onRetry(block.key)}
        onSetUp={onSetUp(block.key)}
        {nav}
        {player}
        {favorites}
        {playlistActions}
        {toasts}
      />
    </section>
  {/each}
{/if}

<style>
  /* One block per source, in the tabs' order; each heads its own rows. */
  .source-block {
    margin-bottom: 28px;
  }
  .block-head {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 6px;
  }
  .block-head h3 {
    display: flex;
    align-items: center;
    gap: 9px;
    flex: 1;
    min-width: 0;
  }
  /* The source's mark in its colour, as on the scope switch. */
  .mark {
    display: grid;
    place-items: center;
    flex: none;
    color: var(--tone);
  }
  .view-all {
    margin-right: 6px;
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .view-all:hover {
    color: var(--text);
  }
</style>
