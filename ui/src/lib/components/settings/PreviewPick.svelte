<script lang="ts">
  import type { Snippet } from "svelte";
  import { expand as open } from "../../expand";

  /// One setting beside a picture (`Preview`): its name and its control. What a `SettingRow`
  /// says under the name is here the name's tooltip, and text for screen readers.
  let {
    id,
    label,
    description,
    minor = false,
    tag = "div",
    expand = false,
    children,
  }: {
    /// Search target: the settings search scrolls to [data-setting=id].
    id?: string;
    label: string;
    description?: string;
    /// Part of one setting (the record's Size and Fade), so its name is quieter.
    minor?: boolean;
    /// "label" makes the name click a switch, as a toggle row does.
    tag?: "div" | "label";
    /// The pick comes and goes with another setting: it opens and closes in place.
    expand?: boolean;
    children: Snippet;
  } = $props();
</script>

<svelte:element this={tag} class="pick" class:minor data-setting={id} transition:open={{ on: expand, gap: 9 }}>
  <span class="key" title={description}>{label}{#if description}<span class="sr-only">{description}</span>{/if}</span>
  <span class="control">{@render children()}</span>
</svelte:element>

<style>
  .pick {
    position: relative;
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
    align-items: center;
  }
  label.pick {
    cursor: pointer;
  }
  .key {
    min-width: 0;
    font-size: 13.5px;
    font-weight: 550;
    line-height: 1.35;
  }
  .minor .key {
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 600;
  }
  .control {
    display: flex;
    min-width: 0;
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  /* The search's ring, as on a row (`SettingRow`), held off the controls. */
  .pick:global([data-found])::after {
    content: "";
    position: absolute;
    inset: -5px -8px;
    border-radius: var(--radius-control);
    box-shadow: inset 0 0 0 2px var(--accent);
    pointer-events: none;
    animation: found 1.6s var(--ease-enter) forwards;
  }
  @keyframes found {
    0%,
    35% {
      opacity: 1;
    }
    100% {
      opacity: 0;
    }
  }
</style>