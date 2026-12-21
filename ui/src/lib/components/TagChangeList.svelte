<script lang="ts">
  import { t } from "../i18n.svelte";
  import { PAIRS_MAX, type FieldChange } from "../tagFixView";
  import Icon from "./Icon.svelte";

  /// What a tag fix changes, field by field: the old value struck through, an arrow, the new
  /// one. Old values that become the same thing share the field's line, each with its files
  /// when there are several. Every value is a tag value: text only.
  let { changes }: { changes: readonly FieldChange[] } = $props();
</script>

<dl class="changes">
  {#each changes as change (change.field)}
    <dt>{change.label}</dt>
    <dd>
      {#each change.pairs.slice(0, PAIRS_MAX) as pair, index (index)}
        <span class="pair">
          {#if pair.old !== null}
            <del>{pair.old}</del>
            <Icon name="chevron-right" size={13} />
          {/if}
          <ins>{pair.value}</ins>
          {#if change.pairs.length > 1}
            <span class="count tnum">{t("tagHealth.fileCount", { count: pair.count })}</span>
          {/if}
        </span>
      {/each}
      {#if change.pairs.length > PAIRS_MAX}
        <span class="count">{t("tagHealth.more", { count: change.pairs.length - PAIRS_MAX })}</span>
      {/if}
    </dd>
  {/each}
</dl>

<style>
  .changes {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 7px 14px;
    margin: 0;
    font-size: 13px;
  }
  dt {
    color: var(--text-muted);
  }
  dd {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    margin: 0;
  }
  .pair {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 6px;
    min-width: 0;
  }
  .pair :global(svg) {
    flex: none;
    color: var(--text-muted);
  }
  del,
  ins {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  del {
    color: var(--text-muted);
    text-decoration-color: color-mix(in srgb, var(--text) 38%, transparent);
  }
  ins {
    font-weight: 600;
    text-decoration: none;
  }
  .count {
    color: var(--text-muted);
    font-size: 12px;
  }
</style>
