<script lang="ts" generics="T">
  import type { Snippet } from "svelte";
  import { t } from "../i18n.svelte";

  /// An artists grid in name order (UP plan T6), shared by TIDAL's Artists page and
  /// Local's. One flowing grid: each letter's first artist carries a small letter tag,
  /// instead of a full-width divider row per letter, so a library with a few artists
  /// per letter no longer reads as mostly empty rows. A row of the letters present
  /// jumps to each one. `lead` is a card before the first letter (the own profile).
  let {
    groups,
    key,
    cell,
    lead,
    arrive = false,
  }: {
    groups: readonly { letter: string; artists: readonly T[] }[];
    key: (item: T) => string | number;
    cell: Snippet<[T]>;
    lead?: Snippet;
    arrive?: boolean;
  } = $props();

  let grid = $state<HTMLElement | undefined>();

  /// Scrolls to a letter's first artist and focuses it, so the keyboard lands there too.
  function jump(letter: string) {
    const target = grid?.querySelector<HTMLElement>(`[data-letter="${CSS.escape(letter)}"]`);
    if (!target) return;
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    target.scrollIntoView({ block: "center", behavior: reduced ? "auto" : "smooth" });
    target.querySelector<HTMLElement>("button")?.focus({ preventScroll: true });
  }
</script>

{#if groups.length > 1}
  <nav class="letters" class:arrive aria-label={t("artists.jumpTo")}>
    {#each groups as group (group.letter)}
      <button type="button" class="letter" onclick={() => jump(group.letter)}>{group.letter}</button>
    {/each}
  </nav>
{/if}
<div class="grid pane" class:arrive role="list" bind:this={grid}>
  {#if lead}<div class="cell" role="listitem">{@render lead()}</div>{/if}
  {#each groups as group (group.letter)}
    {#each group.artists as item, i (key(item))}
      <div class="cell" role="listitem" data-letter={i === 0 ? group.letter : undefined}>
        {#if i === 0}<span class="letter-tag" aria-hidden="true">{group.letter}</span>{/if}
        {@render cell(item)}
      </div>
    {/each}
  {/each}
</div>

<style>
  /* The letters present, as a wrapping row of small keys under the header. */
  .letters {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin: 0 0 16px;
  }
  .letter {
    min-width: 28px;
    height: 28px;
    padding: 0 6px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 13px;
    font-weight: 600;
    transition:
      background var(--dur-state) var(--ease-enter),
      color var(--dur-state) var(--ease-enter);
  }
  .letter:hover,
  .letter:focus-visible {
    background: var(--surface-2);
    color: var(--text);
  }
  /* Albums' columns: eight across a wide window, stepping down as the page narrows
     (the page is the size container; a query, not a JS count). */
  .grid {
    display: grid;
    grid-template-columns: repeat(var(--cols, 8), minmax(0, 1fr));
    gap: 18px 14px;
  }
  @container (max-width: 1240px) {
    .grid { --cols: 7; }
  }
  @container (max-width: 1080px) {
    .grid { --cols: 6; }
  }
  @container (max-width: 920px) {
    .grid { --cols: 5; }
  }
  @container (max-width: 760px) {
    .grid { --cols: 4; }
  }
  @container (max-width: 600px) {
    .grid { --cols: 3; }
  }
  @container (max-width: 440px) {
    .grid { --cols: 2; }
  }
  .cell {
    position: relative;
    min-width: 0;
    scroll-margin-block: 80px;
  }
  /* A letter's first artist: its letter sits on the portrait's top left. */
  .letter-tag {
    position: absolute;
    top: 4px;
    left: 4px;
    z-index: 1;
    display: grid;
    place-items: center;
    min-width: 26px;
    height: 26px;
    padding: 0 6px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--surface-2);
    color: var(--text);
    font-size: 13px;
    font-weight: 700;
    pointer-events: none;
  }
</style>
