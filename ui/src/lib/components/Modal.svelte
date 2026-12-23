<script lang="ts">
  import type { Snippet } from "svelte";
  import { dialogs } from "../dialogs.svelte";
  import { focusTrap } from "../focusTrap";
  import { portal } from "../portal";
  import { t } from "../i18n.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  let {
    title,
    onclose,
    form = false,
    width = 760,
    children,
    icon,
    wide = false,
  }: {
    title: string;
    onclose: () => void;
    /// A form dialog (the tag editor, a tag fix): `width` px wide (94vw at most), and the
    /// panel itself does not scroll; its content keeps the header and its own footer
    /// (`DialogFooter`) in view and scrolls between them.
    form?: boolean;
    width?: number;
    children: Snippet;
    /// An accent chip before the title (the settings-card chip).
    icon?: IconName;
    /// A 600px sheet whose content lays out as a column: the children manage
    /// their own scrolling (a scrolling body over a fixed footer).
    wide?: boolean;
  } = $props();

  let panel = $state<HTMLDivElement | null>(null);

  $effect(() => dialogs.register());
</script>

<svelte:window
  onkeydown={(event) => {
    if (event.key === "Escape") onclose();
  }}
  onmousedown={(event) => {
    if (!panel || !(event.target instanceof Node) || panel.contains(event.target)) return;
    onclose();
  }}
/>

<div class="overlay" use:portal>
  <div
    class="panel"
    class:form
    class:wide
    style:--modal-width={form ? `${width}px` : undefined}
    role="dialog"
    aria-modal="true"
    aria-label={title}
    tabindex="-1"
    use:focusTrap
    bind:this={panel}
  >
    <header>
      {#if icon}<span class="chip" aria-hidden="true"><Icon name={icon} size={16} /></span>{/if}
      <strong>{title}</strong>
      <button onclick={onclose} aria-label={t("common.close")}><Icon name="x" size={16} /></button>
    </header>
    {@render children()}
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 10;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgb(0 0 0 / 0.5);
  }
  .panel {
    --modal-fill: color-mix(in srgb, var(--accent) 8%, var(--surface-float));
    max-width: min(560px, 90vw);
    max-height: 80vh;
    overflow: auto;
    padding: 16px;
    border: 1px solid transparent;
    border-radius: var(--radius-sheet);
    background:
      linear-gradient(var(--modal-fill), var(--modal-fill)) padding-box,
      var(--edge-lit) border-box;
    backdrop-filter: blur(var(--glass-blur)) var(--glass-frost,);
  }
  .panel.form {
    display: flex;
    flex-direction: column;
    width: min(var(--modal-width), 94vw);
    max-width: none;
    max-height: 88vh;
    overflow: hidden;
    padding: 20px 20px 16px;
  }
  .panel.form header {
    flex: none;
  }
  .panel.wide {
    display: flex;
    flex-direction: column;
    width: min(600px, 90vw);
    max-width: none;
    overflow: hidden;
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 12px;
  }
  header > button {
    margin-left: auto;
  }
  .chip {
    display: grid;
    flex: none;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
  }
  header strong {
    font-family: var(--font-display);
    font-size: 20px;
    font-weight: var(--display-weight);
    letter-spacing: var(--display-tracking);
  }
</style>
