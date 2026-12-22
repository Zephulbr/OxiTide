<script lang="ts">
  import { t } from "../i18n.svelte";
  import Icon from "./Icon.svelte";

  /// A change at a glance: the old value struck through, an arrow, the new one in the accent's
  /// outline. A value that is not there is a dashed place, and so is one still to choose. With no
  /// `to` the values just stand side by side. Every value is a tag value: text only.
  let {
    from = [],
    more = 0,
    to,
    stays = false,
    narrow = false,
  }: {
    /// `null` is a value that is not set.
    from?: readonly (string | null)[];
    /// Old values that are not shown.
    more?: number;
    /// The new value; `null` while it is the user's to choose, absent for no change at all.
    to?: string | null;
    /// This one is left out: only the old value shows, as it is.
    stays?: boolean;
    /// Numbers: chips of one width, so they line up.
    narrow?: boolean;
  } = $props();

  /// Struck through only once it is known what comes in its place: before that one of them may stay.
  const changes = $derived(typeof to === "string" && !stays);
</script>

<span class="change" class:narrow>
  {#each from as value, index (index)}
    {#if value === null}
      <span class="chip nothing">{t("tagHealth.value.notSet")}</span>
    {:else if changes}
      <del class="chip old" title={value}>{value}</del>
    {:else}
      <span class="chip" title={value}>{value}</span>
    {/if}
  {/each}
  {#if more > 0}<span class="more">{t("tagHealth.more", { count: more })}</span>{/if}
  {#if stays}
    <span class="more">{t("tagHealth.bench.stays")}</span>
  {:else if to !== undefined}
    <Icon name="arrow-right" size={15} />
    {#if to === null}
      <span class="chip open">{t("tagHealth.change.open")}</span>
    {:else}
      <ins class="chip new" title={to}>{to}</ins>
    {/if}
  {/if}
</span>

<style>
  .change {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    max-width: 100%;
    font-size: 13px;
  }
  .change :global(svg) {
    flex: none;
    color: var(--accent);
  }
  .chip {
    min-width: 0;
    max-width: 210px;
    overflow: hidden;
    padding: 3px 9px;
    border: 1px solid transparent;
    border-radius: 7px;
    background: var(--surface-sunken);
    color: var(--text-muted);
    text-decoration: none;
    text-overflow: ellipsis;
    /* A space too many at the end of a name is what some of these are about. */
    white-space: pre;
  }
  .old {
    text-decoration: line-through;
    text-decoration-color: color-mix(in srgb, var(--text) 42%, transparent);
  }
  .nothing,
  .open {
    flex: none;
    border: 1px dashed color-mix(in srgb, var(--text) 30%, transparent);
    background: none;
  }
  .open {
    border-color: var(--accent);
  }
  .new {
    border-color: color-mix(in srgb, var(--accent) 55%, transparent);
    background: color-mix(in srgb, var(--accent) 17%, transparent);
    color: var(--text);
    font-weight: 600;
  }
  .narrow .chip {
    min-width: 38px;
    font-variant-numeric: tabular-nums;
    text-align: center;
  }
  .more {
    flex: none;
    color: var(--text-muted);
    font-size: 12px;
  }
  @media (forced-colors: active) {
    .chip {
      border-color: GrayText;
    }
    .new {
      border-color: Highlight;
    }
  }
</style>
