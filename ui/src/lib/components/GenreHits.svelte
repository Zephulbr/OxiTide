<script lang="ts">
  import type { GenreHit } from "../api";
  import { t } from "../i18n.svelte";

  /// The genres a search matched, each with how many songs it has: "rock" finds Rock, Hard Rock,
  /// Punk Rock. They stand for their songs, which can be most of a library, so the songs the
  /// search lists are the ones with the word in their own names.
  let { genres, onOpen }: { genres: readonly GenreHit[]; onOpen: (genre: string) => void } = $props();

  const FIRST = 8;
  let all = $state(false);
  // Another search starts short again.
  $effect(() => {
    void genres;
    all = false;
  });
  const shown = $derived(all ? genres : genres.slice(0, FIRST));
</script>

<section class="genres">
  <h3>{t("tagEditor.field.genres")}</h3>
  <ul>
    {#each shown as genre (genre.name)}
      <li>
        <button type="button" class="genre" title={t("common.trackCount", { count: genre.tracks })} onclick={() => onOpen(genre.name)}>
          <span class="name">{genre.name}</span>
          <span class="count tnum">{genre.tracks}</span>
        </button>
      </li>
    {/each}
    {#if genres.length > shown.length}
      <li>
        <button type="button" class="genre more" onclick={() => (all = true)}>
          {t("tagHealth.more", { count: genres.length - shown.length })}
        </button>
      </li>
    {/if}
  </ul>
</section>

<style>
  .genres {
    margin-bottom: 24px;
  }
  ul {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin: 8px 0 0;
    padding: 0;
    list-style: none;
  }
  li {
    min-width: 0;
  }
  .genre {
    display: inline-flex;
    align-items: baseline;
    gap: 8px;
    max-width: 100%;
    padding: 7px 13px;
    border-radius: var(--radius-control);
    background: var(--surface-key);
    box-shadow: var(--shadow-raised);
    color: var(--text);
    font: inherit;
    font-size: 13.5px;
    font-weight: 600;
    transition: background var(--dur-state) var(--ease-enter);
  }
  .genre:hover {
    background: var(--surface-raised);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count,
  .more {
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 500;
  }
  @media (forced-colors: active) {
    .genre {
      border: 1px solid ButtonText;
    }
  }
</style>
