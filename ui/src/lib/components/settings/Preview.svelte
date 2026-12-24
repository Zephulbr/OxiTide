<script lang="ts">
  import type { Snippet } from "svelte";

  /// One picture beside the controls that change it (SP-D9), inside a stacked `SettingRow`: the
  /// picture in a shaded well, the `PreviewPick`s next to it, under it once the row is too narrow. The
  /// picture is hidden from assistive tech, so each pick keeps its words.
  let {
    picture,
    children,
    note,
    bare = false,
  }: {
    picture: Snippet;
    children: Snippet;
    /// A line under both, for what a still picture cannot show.
    note?: string;
    /// The picture is a surface of its own and runs to the well's edge.
    bare?: boolean;
  } = $props();
</script>

<div class="preview">
  <div class="well" class:bare aria-hidden="true">{@render picture()}</div>
  <div class="picks">{@render children()}</div>
  {#if note}<p class="note">{note}</p>{/if}
</div>

<style>
  .preview {
    display: flex;
    flex: 1 1 100%;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px 16px;
    min-width: 0;
  }
  .well {
    flex: 1 1 170px;
    min-width: 0;
    max-width: 300px;
    padding: 8px;
    border-radius: var(--radius-control);
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  .well.bare {
    padding: 0;
    overflow: hidden;
  }
  /* Names and controls in two columns the picks share (`PreviewPick` is a subgrid). The width is
     what they come to anyway, but said out loud: with `auto` WebKitGTK keeps the first one it
     measured, so a label that grows (the chosen option is bolder, another language) made its
     control wrap. */
  .picks {
    display: grid;
    flex: 0 1 auto;
    width: max-content;
    max-width: 100%;
    grid-template-columns: fit-content(120px) minmax(0, max-content);
    align-items: center;
    gap: 9px 14px;
    min-width: 0;
  }
  /* A choice that needs no name of its own: the row has it. */
  .picks > :global(.segmented) {
    grid-column: 1 / -1;
  }
  .note {
    flex: 1 1 100%;
    max-width: 62ch;
    margin: 0;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.45;
  }
  /* Windows contrast themes (A-3): a picture is drawn in the tokens' system colours. */
  @media (forced-colors: active) {
    .well {
      forced-color-adjust: none;
      outline: 1px solid GrayText;
    }
  }
</style>