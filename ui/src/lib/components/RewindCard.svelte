<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import type { RewindLink } from "../api";
  import { errorMessage } from "../errors";
  import { t } from "../i18n.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  /// TIDAL Rewind, the year-in-review site: a link out, not a page or a
  /// playlist (the year's playlist is in the listening-history row). The url is
  /// checked in Rust (`rewind.tidal.com` only, which the opener also allows).
  let { link, onerror }: { link: RewindLink; onerror: (error: unknown) => void } = $props();

  // The year goes in as text: a number argument would be grouped ("2,026").
  const title = $derived(link.year ? t("home.rewindTitle", { year: String(link.year) }) : link.title);

  function open() {
    void openUrl(link.url).catch(onerror);
  }
</script>

<button
  type="button"
  class="rewind"
  onclick={open}
  aria-label={t("home.rewindOpen", { title })}
  title={t("home.rewindOpen", { title })}
>
  <span class="art">
    {#if link.artwork}
      <Cover uuid={link.artwork} size={160} radius={0} alt="" />
    {:else}
      <span class="fallback" aria-hidden="true"><Icon name="sparkles" size={28} /></span>
    {/if}
  </span>
  <span class="text">
    <span class="eyebrow">{t("home.rewindEyebrow")}</span>
    <span class="title">{title}</span>
    <span class="sub muted">{t("home.rewindHint")}</span>
  </span>
  <span class="out" aria-hidden="true"><Icon name="external-link" size={16} /></span>
</button>

<style>
  .rewind {
    position: relative;
    isolation: isolate;
    display: flex;
    align-items: center;
    gap: 16px;
    width: 100%;
    min-width: 0;
    padding: 10px 16px 10px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    background: var(--surface-1);
    color: inherit;
    text-align: left;
    cursor: pointer;
    transition:
      background var(--dur-state) var(--ease-enter),
      border-color var(--dur-state) var(--ease-enter);
  }
  .rewind:hover,
  .rewind:focus-visible {
    background: var(--surface-2);
    border-color: color-mix(in srgb, var(--accent) 45%, var(--line));
  }
  .rewind:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .art {
    flex: 0 0 auto;
    width: 88px;
    aspect-ratio: 1;
    overflow: hidden;
    border-radius: var(--radius-card-sharp);
    background: var(--surface-2);
    box-shadow: 0 0 0 1px var(--line), var(--shadow-cover);
    transition: transform var(--dur-state) var(--ease-enter);
  }
  .rewind:hover .art,
  .rewind:focus-visible .art {
    transform: translateY(-2px);
  }
  .fallback {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    color: var(--accent);
  }
  .text {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .eyebrow {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--accent);
  }
  .title {
    font-size: 17px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .out {
    flex: 0 0 auto;
    color: var(--text-muted);
    transition: color var(--dur-state) var(--ease-enter);
  }
  .rewind:hover .out,
  .rewind:focus-visible .out {
    color: var(--text);
  }
  @media (forced-colors: active) {
    .rewind:hover,
    .rewind:focus-visible {
      outline: 2px solid Highlight;
    }
  }
</style>
