<script lang="ts">
  import type { Snippet } from "svelte";
  import { dragSource, dropZone, type DropZone, type PayloadGetter } from "../dragDrop.svelte";
  import { menuFor, type MenuItem } from "../menu.svelte";
  import { appearance } from "../appearance.svelte";
  import { t } from "../i18n.svelte";
  import NowPlayingMark from "./NowPlayingMark.svelte";

  /// One row of a sidebar playlist list: TIDAL's tree (its folders and playlists) and
  /// OxiTide's own playlists (2026-12-17) share it, so the two lists look alike. A cover
  /// at the height of the name over its size, then anything trailing and the record; on the
  /// collapsed rail, the cover alone, with the record over it.
  let {
    title,
    count,
    thumb,
    cover = true,
    trailing,
    onclick,
    zone,
    drag = () => null,
    menu,
    rail = false,
    active = false,
    source = false,
    current = false,
    drop = null,
    adding = false,
    marked = false,
    playing = false,
    label,
    attrs = {},
  }: {
    /// The name, also the row's tooltip.
    title: string;
    /// The track count under the name; a row without one has the name alone (a folder).
    count?: number;
    /// What fills the cover square: the cover, or a folder's icon.
    thumb: Snippet;
    /// The square holds a cover, seated on the surface (a well while it has no art); false for
    /// a folder's icon.
    cover?: boolean;
    /// After the text, on full rows only: a folder's chevron, a pinned playlist's pin. Pass none
    /// when there is nothing to show, so the row keeps the width for its name.
    trailing?: Snippet;
    onclick: () => void;
    zone: DropZone;
    drag?: PayloadGetter;
    menu: () => MenuItem[];
    rail?: boolean;
    /// The open page: the accent tint.
    active?: boolean;
    /// The playback source: the accent label.
    source?: boolean;
    /// `aria-current="page"`.
    current?: boolean;
    /// Under a drag: the drop ring, or dimmed when it refuses.
    drop?: "target" | "refused" | null;
    /// An add in flight: a spinning disc over the cover.
    adding?: boolean;
    /// The record at the row's end, over the cover on the rail (the row the queue was started
    /// from). On a full row only its left half shows, centred on the row's edge and fading out
    /// toward it; Settings picks its size and fade (`appearance.sidebarRecord*`).
    marked?: boolean;
    playing?: boolean;
    /// The accessible name, when it says more than the title.
    label?: string;
    /// Data attributes the list keys its rows by.
    attrs?: Record<string, string>;
  } = $props();
</script>

<button
  {...attrs}
  aria-label={label}
  class="row"
  class:rail
  class:active
  class:source
  class:drop-target={drop === "target"}
  class:drop-refused={drop === "refused"}
  data-drop-refused={drop === "refused" ? "" : undefined}
  aria-busy={adding || undefined}
  aria-current={current ? "page" : undefined}
  {onclick}
  use:dropZone={zone}
  use:dragSource={drag}
  use:menuFor={menu}
  {title}
>
  <span class="thumb" class:seated={cover}>
    {@render thumb()}
    {#if adding}
      <span class="adding" aria-hidden="true"><span class="disc"></span></span>
    {:else if marked && rail}
      <span class="playing-mark" aria-hidden="true"><NowPlayingMark {playing} size={16} /></span>
    {/if}
  </span>
  {#if !rail}
    <span class="text">
      <span class="label">{title}</span>
      {#if count !== undefined}
        <span class="count tnum">{t("common.trackCount", { count })}</span>
      {/if}
    </span>
    {#if trailing || marked}
      <span class="end">
        {@render trailing?.()}
        {#if marked}
          <span
            class="row-mark"
            class:medium={appearance.sidebarRecordSize === "medium"}
            class:held={appearance.sidebarRecordFade === "medium"}
            aria-hidden="true"
          ><NowPlayingMark {playing} size="var(--record)" /></span>
        {/if}
      </span>
    {/if}
  {/if}
</button>

<style>
  .row {
    /* Full rows carry a two-line label (title over track count), so the cover grows
       to its height; the collapsed rail keeps the list thumb size its centring is
       built on. The cover sits 7px in on every side (2026-12-18: 5px over and under
       but 9px beside it read as touching the row's top and bottom). */
    --tree-thumb: calc(var(--thumb-size) + 14px);
    --row-pad: 7px;
    display: flex;
    align-items: center;
    gap: 11px;
    width: 100%;
    padding: var(--row-pad);
    border-radius: var(--radius-control);
    color: var(--text-muted);
    text-align: left;
  }
  .row:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .row.active {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--accent);
  }
  /* The playback source: accent label + the record at the row's end. It gets the row
     background only when it is also the open page (.active), so the open highlight
     is never lost to the playing marker; a source-only row still takes the hover
     surface tint. */
  .row.source {
    color: var(--accent);
  }
  /* The covers clip themselves (Cover, the mosaics), so the square lets a seated
     cover's shadow out. */
  .thumb {
    position: relative;
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: var(--tree-thumb);
    height: var(--tree-thumb);
    border-radius: 6px;
  }
  /* A cover seated on the surface (2026-12-18): the raised key's light, a lit top edge
     and rim over the art with a contact and a soft drop shadow under it. A layer over the
     art draws it, since an inset shadow would sit under the image. */
  .thumb.seated::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: inherit;
    box-shadow: var(--shadow-raised);
    pointer-events: none;
  }
  /* A cover without art (an empty playlist) is a well instead (DESIGN §2.19). */
  .thumb.seated:has(:global(.fallback))::after {
    display: none;
  }
  .thumb.seated :global(.fallback) {
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  .row.rail {
    --tree-thumb: calc(var(--thumb-size) + 2px);
    padding: 6px 9px;
  }
  .playing-mark {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    border-radius: inherit;
    background: color-mix(in srgb, var(--bg) 55%, transparent);
  }
  /* After the text: the trailing mark (a pin, a folder's chevron), then the record,
     8px apart. */
  .end {
    display: flex;
    flex: none;
    align-items: center;
    gap: 8px;
  }
  /* The record's left half (2026-12-19): its centre sits on the row's edge (the box reaches
     through the row's padding), so it reads as a record going past the edge, and it fades out
     toward that edge the way a card cut at Home's carousel edge does. Large is the cover's
     height (it follows the density), Medium 30px; the long fade runs across the whole half,
     the medium one keeps its first third solid. */
  .row-mark {
    --record: var(--tree-thumb);
    --record-solid: 0%;
    display: block;
    flex: none;
    width: calc(var(--record) / 2);
    height: var(--record);
    margin-right: calc(-1 * var(--row-pad));
    overflow: hidden;
    mask-image: linear-gradient(to right, #000 var(--record-solid), transparent);
  }
  .row-mark.medium {
    --record: 30px;
  }
  .row-mark.held {
    --record-solid: 35%;
  }
  /* Drop targets (drag-to-playlist spec §7): an accent ring on the row a drop would
     add to; a refusing row dims. */
  .row.drop-target {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    box-shadow: inset 0 0 0 2px var(--accent);
    color: var(--text);
  }
  .row.drop-refused {
    opacity: 0.55;
  }
  /* Windows contrast themes (A-3): tints and the inset ring are dropped, so the open
     page and a drop target are framed in Highlight. */
  @media (forced-colors: active) {
    .row.active {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
    .row.drop-target {
      outline: 2px solid Highlight;
      outline-offset: -2px;
    }
  }
  /* An add in flight: a small spinning disc over the cover. */
  .adding {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    border-radius: inherit;
    background: color-mix(in srgb, var(--bg) 55%, transparent);
  }
  .adding .disc {
    width: 14px;
    height: 14px;
    border: 2px solid var(--line);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: adding-spin 0.9s linear infinite;
  }
  @keyframes adding-spin {
    to {
      transform: rotate(360deg);
    }
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
    line-height: 1.3;
  }
  /* Names lead (full text colour, heavier, a touch larger) so they stand apart from
     the muted track counts; the open / playing rows keep their accent. */
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
    font-size: 14.5px;
    font-weight: 550;
  }
  .row.active .label,
  .row.source .label {
    color: inherit;
  }
  .count {
    font-size: 12px;
    color: var(--text-muted);
    opacity: 0.8;
    white-space: nowrap;
  }
  .row :global(svg) {
    flex: none;
  }
</style>
