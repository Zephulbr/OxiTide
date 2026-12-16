<script lang="ts">
  import { tick } from "svelte";
  import type { CollectionEntry } from "../api";
  import { t } from "../i18n.svelte";
  import { LINE } from "../sidebarLayout.svelte";
  import { createSortable } from "../sortable.svelte";
  import ArrangeLine from "./ArrangeLine.svelte";
  import Icon from "./Icon.svelte";

  /// Arrange sidebar's line for a source's playlist tree (SB-D11, TIDAL's): its top-level entries
  /// as the tree sorts and filters them, with the line among them. Only the line moves; the
  /// entries keep the tree's own order. Its place is how many entries show.
  let {
    entries,
    split,
    label,
    describedBy,
    onSplit,
  }: {
    /// The tree's top-level entries, sorted and filtered as it draws them.
    entries: readonly CollectionEntry[];
    split: number;
    /// The list's accessible name.
    label: string;
    /// The hint the line's description points at.
    describedBy: string;
    onSplit: (split: number) => void;
  } = $props();

  let listEl = $state<HTMLElement | null>(null);
  let announce = $state("");

  type Row = CollectionEntry | typeof LINE;
  const at = $derived(Math.min(split, entries.length));
  const rows = $derived<Row[]>([...entries.slice(0, at), LINE, ...entries.slice(at)]);

  function keyOf(row: Row): string {
    return row === LINE ? LINE : row.kind === "folder" ? `f:${row.id}` : `p:${row.uuid}`;
  }

  /// The line moves anywhere; an entry does not.
  function range(index: number): readonly [number, number] {
    return rows[index] === LINE ? [0, rows.length - 1] : [index, index];
  }

  function move(from: number, to: number) {
    if (rows[from] !== LINE || from === to) return;
    onSplit(to);
    announce = t("nav.collection.moved", { item: t("nav.collection.line"), position: to + 1, total: rows.length, state: "line" });
  }

  const sort = createSortable({ list: () => listEl, onMove: move, range });

  async function onKey(event: KeyboardEvent, index: number) {
    if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
    event.preventDefault();
    event.stopPropagation();
    const to = index + (event.key === "ArrowUp" ? -1 : 1);
    if (to < 0 || to >= rows.length) return;
    move(index, to);
    await tick();
    listEl?.querySelector<HTMLElement>('[data-tree-row="line"]')?.focus();
  }

  $effect(() => () => sort.cancel());
</script>

<ul
  class="list"
  class:dragging={sort.dragging !== null}
  class:settling={sort.settling}
  bind:this={listEl}
  aria-label={label}
>
  {#each rows as row, j (keyOf(row))}
    <li class="slot" data-slot class:lifted={sort.dragging?.from === j} style:transform={sort.transform(j)}>
      {#if row === LINE}
        <ArrangeLine
          lifted={sort.dragging?.from === j}
          data-tree-row={LINE}
          aria-describedby={describedBy}
          onpointerdown={(event) => sort.press(event, j)}
          onkeydown={(event) => onKey(event, j)}
        />
      {:else}
        <div class="row" class:below={j > at}>
          <Icon name={row.kind === "folder" ? "folder" : "list-music"} size={16} />
          <span class="name">{row.kind === "folder" ? row.name : row.title}</span>
        </div>
      {/if}
    </li>
  {/each}
</ul>
<div class="sr-only" aria-live="polite">{announce}</div>

<style>
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 2px 0 2px 8px;
    padding: 0;
    list-style: none;
    user-select: none;
    touch-action: none;
  }
  .slot {
    position: relative;
    transition: transform var(--dur-micro) var(--ease-enter);
  }
  .settling > .slot,
  .slot.lifted {
    transition: none;
  }
  .slot.lifted {
    z-index: 1;
  }
  /* An entry: its icon and name, in the tree's order. It does not move; under the line it dims. */
  .row {
    display: flex;
    align-items: center;
    gap: 11px;
    height: 33px;
    padding: 0 8px;
    color: var(--text-muted);
    font-size: 14px;
  }
  .row > :global(svg) {
    flex: none;
  }
  .row.below {
    opacity: 0.6;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @media (prefers-reduced-motion: reduce) {
    .slot {
      transition: none;
    }
  }
</style>
