<script lang="ts">
  import { tick } from "svelte";
  import type { OxitidePlaylist } from "../api";
  import { t } from "../i18n.svelte";
  import { LINE, type OwnArrangement, type SidebarLayout } from "../sidebarLayout.svelte";
  import { createSortable } from "../sortable.svelte";
  import ArrangeLine from "./ArrangeLine.svelte";
  import Icon from "./Icon.svelte";
  import NowPlayingMark from "./NowPlayingMark.svelte";

  /// Arrange sidebar's OxiTide playlists part (SB-D11): every playlist with the line among them.
  /// The pin on each row pins or unpins it; pinned rows drag (or Alt+Up/Down) within the pins,
  /// which writes the pin order; the line moves from under the last pin to the bottom, and its
  /// place is how many show. Unpinned rows keep the list's order (most recently changed first).
  let {
    arranged,
    layout,
    playingFrom,
    playing = false,
  }: {
    arranged: OwnArrangement<OxitidePlaylist>;
    layout: SidebarLayout;
    /// The playlist the queue was started from (its row shows the record).
    playingFrom: string | null;
    playing?: boolean;
  } = $props();

  let listEl = $state<HTMLElement | null>(null);
  let announce = $state("");

  type Row = OxitidePlaylist | typeof LINE;
  const rows = $derived<Row[]>([...arranged.order.slice(0, arranged.split), LINE, ...arranged.order.slice(arranged.split)]);
  const pinCount = $derived(arranged.pinned.length);

  function keyOf(row: Row): string {
    return row === LINE ? LINE : row.id;
  }

  /// Where a row may land: the line from just under the last pin to the bottom, a pin among
  /// the pins. Unpinned rows do not move.
  function range(index: number): readonly [number, number] {
    if (rows[index] === LINE) return [pinCount, rows.length - 1];
    return index < pinCount ? [0, pinCount - 1] : [index, index];
  }

  function move(from: number, to: number) {
    const row = rows[from];
    if (row === undefined || from === to) return;
    if (row === LINE) {
      layout.setOwnSplit(to);
      announce = t("nav.collection.moved", { item: t("nav.collection.line"), position: to + 1, total: rows.length, state: "line" });
    } else {
      layout.movePin(arranged.pinned, from, to);
      announce = t("nav.collection.moved", { item: row.name, position: to + 1, total: rows.length, state: "shown" });
    }
  }

  const sort = createSortable({ list: () => listEl, onMove: move, range });

  async function onKey(event: KeyboardEvent, index: number) {
    if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
    event.preventDefault();
    event.stopPropagation();
    const [lo, hi] = range(index);
    const to = index + (event.key === "ArrowUp" ? -1 : 1);
    if (to < lo || to > hi) return;
    const key = keyOf(rows[index]);
    move(index, to);
    await tick();
    listEl?.querySelector<HTMLElement>(`[data-own-row="${CSS.escape(key)}"]`)?.focus();
  }

  $effect(() => () => sort.cancel());
</script>

<p class="hint" id="own-arrange-hint">{t("nav.arrange.ownHint")}</p>
<ul
  class="list"
  class:dragging={sort.dragging !== null}
  class:settling={sort.settling}
  bind:this={listEl}
  aria-label={t("nav.oxitidePlaylists")}
>
  {#each rows as row, j (keyOf(row))}
    <li class="slot" data-slot class:lifted={sort.dragging?.from === j} style:transform={sort.transform(j)}>
      {#if row === LINE}
        <ArrangeLine
          lifted={sort.dragging?.from === j}
          data-own-row={LINE}
          aria-describedby="own-arrange-hint"
          onpointerdown={(event) => sort.press(event, j)}
          onkeydown={(event) => onKey(event, j)}
        />
      {:else}
        {@const pinned = j < pinCount}
        {@const from = playingFrom === row.id}
        <div class="row" class:below={j > arranged.split} class:from>
          <button
            class="pin"
            aria-pressed={pinned}
            aria-label={pinned ? t("nav.own.unpinNamed", { playlist: row.name }) : t("nav.own.pinNamed", { playlist: row.name })}
            title={pinned ? t("nav.own.unpin") : t("nav.own.pin")}
            onclick={() => layout.setPinned(row.id, !pinned)}
          >
            <Icon name="pin" size={16} />
          </button>
          {#if pinned}
            <button
              class="grab"
              data-own-row={row.id}
              aria-label={t("nav.collection.rowLabel", { item: row.name, state: "shown" })}
              aria-describedby="own-arrange-hint"
              onpointerdown={(event) => sort.press(event, j)}
              onkeydown={(event) => onKey(event, j)}
            >
              <span class="name">{row.name}</span>
              {#if from}<NowPlayingMark {playing} size={16} />{/if}
              <Icon name="grip-vertical" size={16} />
            </button>
          {:else}
            <span class="name">{row.name}</span>
            {#if from}<NowPlayingMark {playing} size={16} />{/if}
          {/if}
        </div>
      {/if}
    </li>
  {/each}
</ul>
<div class="sr-only" aria-live="polite">{announce}</div>

<style>
  .hint {
    margin: 0 9px 4px;
    color: var(--text-muted);
    font-size: 12px;
    line-height: 1.4;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0;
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

  /* A playlist: its pin, its name (and the record while played from), and a grip when pinned. */
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 33px;
    padding: 0 4px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 14px;
  }
  .row:hover,
  .row:has(.grab:focus-visible) {
    background: var(--surface-2);
    color: var(--text);
  }
  .row.below {
    opacity: 0.6;
  }
  .row.below:hover,
  .row.below:focus-within {
    opacity: 1;
  }
  .row.from .name {
    color: var(--accent);
  }
  .list.dragging .row:hover {
    background: none;
  }
  .slot.lifted > .row,
  .list.dragging .slot.lifted > .row:hover {
    background: var(--surface-2);
    color: var(--text);
    opacity: 1;
    box-shadow: var(--shadow-panel);
  }
  /* The pin: faint on an unpinned row, the accent (filled) on a pinned one. */
  .pin {
    display: grid;
    flex: none;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    opacity: 0.42;
  }
  .row:hover .pin {
    opacity: 0.7;
  }
  .pin:hover,
  .pin:focus-visible,
  .row:hover .pin:hover {
    background: var(--surface-2);
    color: var(--text);
    opacity: 1;
  }
  .pin[aria-pressed="true"] {
    color: var(--accent);
    opacity: 1;
  }
  .pin[aria-pressed="true"] :global(svg) {
    fill: color-mix(in srgb, var(--accent) 30%, transparent);
  }
  .grab {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 8px;
    min-width: 0;
    height: 100%;
    padding-right: 2px;
    border-radius: var(--radius-control);
    color: inherit;
    text-align: left;
    cursor: grab;
  }
  .grab > :global(svg:last-child) {
    flex: none;
    opacity: 0.7;
  }
  .list.dragging .grab {
    cursor: grabbing;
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
  @media (forced-colors: active) {
    .pin[aria-pressed="true"] {
      color: Highlight;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .slot {
      transition: none;
    }
  }
</style>
