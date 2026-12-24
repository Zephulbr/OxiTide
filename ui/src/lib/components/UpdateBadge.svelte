<script lang="ts">
  // An update waiting to be handled (update flow spec UF-D7): a pill left of
  // the caption buttons under custom chrome, or a card in the sidebar under
  // the system frame (an icon on the collapsed rail). It stays until the
  // update is installed or skipped; a click opens the review sheet. Progress
  // updates in place, so nothing re-mounts while downloading.
  import { t } from "../i18n.svelte";
  import type { Updates } from "../updates.svelte";
  import Icon, { type IconName } from "./Icon.svelte";

  let {
    updates,
    placement,
    rail = false,
  }: { updates: Updates; placement: "caption" | "sidebar"; rail?: boolean } = $props();

  const badge = $derived(updates.badge);
  const version = $derived(updates.info?.version ?? "");
  const percent = $derived(t("updates.progress", { fraction: updates.fraction ?? 0 }));

  const label = $derived(
    badge === "available"
      ? t("updates.badge.update")
      : badge === "downloading"
        ? percent
        : badge === "ready"
          ? t("updates.restartToUpdate")
          : t("updates.afterThisTrack"),
  );

  /// The longer line: the pill's tooltip and the card's first line.
  const detail = $derived(
    badge === "available"
      ? t("app.updateAvailable", { version })
      : badge === "downloading"
        ? t("updates.badge.downloading", { version })
        : badge === "ready"
          ? t("updates.readyToast", { version })
          : t("updates.scheduledToast"),
  );

  const icon = $derived<IconName>(
    badge === "available" ? "circle-arrow-up" : badge === "ready" ? "rotate-cw" : "clock",
  );

  const RADIUS = 5.5;
  const CIRCUMFERENCE = 2 * Math.PI * RADIUS;
</script>

{#snippet ring(size: number)}
  <svg class="ring" width={size} height={size} viewBox="0 0 14 14" aria-hidden="true">
    <circle cx="7" cy="7" r={RADIUS} class="track" />
    <circle
      cx="7"
      cy="7"
      r={RADIUS}
      class="fill"
      stroke-dasharray={CIRCUMFERENCE}
      stroke-dashoffset={CIRCUMFERENCE * (1 - (updates.fraction ?? 0))}
    />
  </svg>
{/snippet}

{#if badge}
  {#if placement === "caption"}
    <button class="pill" title={detail} onclick={() => updates.openReview()}>
      {#if badge === "downloading"}{@render ring(14)}{:else}<Icon name={icon} size={14} />{/if}
      <span>{label}</span>
    </button>
  {:else if rail}
    <button class="rail-button" title={detail} aria-label={detail} onclick={() => updates.openReview()}>
      {#if badge === "downloading"}{@render ring(18)}{:else}<Icon name={icon} />{/if}
    </button>
  {:else}
    <button class="card" onclick={() => updates.openReview()}>
      <span class="glyph">{#if badge === "downloading"}{@render ring(16)}{:else}<Icon name={icon} size={16} />{/if}</span>
      <span class="lines">
        <span class="first">{detail}</span>
        <span class="second">{badge === "available" ? t("updates.whatsNew") : label}</span>
        {#if badge === "downloading"}
          <span class="bar"><span style:width={`${(updates.fraction ?? 0) * 100}%`}></span></span>
        {/if}
      </span>
    </button>
  {/if}
{/if}

<style>
  .pill {
    position: fixed;
    top: calc((var(--titlebar-h) - 22px) / 2);
    /* Left of the caption buttons (lib/titlebar.ts); under a dialog's overlay (10). */
    right: calc(var(--caption-right, 0px) + 8px);
    z-index: 9;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 22px;
    padding: 0 10px 0 7px;
    border: 1px solid color-mix(in srgb, var(--accent) 32%, transparent);
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
    font-size: 12px;
    font-weight: 650;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    transition: background var(--dur-state) var(--ease-enter);
    animation: badge-in var(--dur-view) var(--ease-enter);
  }
  .pill:hover {
    background: color-mix(in srgb, var(--accent) 24%, transparent);
  }
  .pill:focus-visible {
    outline-offset: 2px;
  }
  .card {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    width: 100%;
    margin: 4px 0;
    padding: 10px;
    border: 1px solid color-mix(in srgb, var(--accent) 28%, transparent);
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 10%, transparent);
    text-align: left;
    animation: badge-in var(--dur-view) var(--ease-enter);
  }
  .card:hover {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
  }
  .glyph {
    display: inline-grid;
    flex: none;
    margin-top: 1px;
    color: var(--accent);
  }
  .lines {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .first {
    font-size: 13px;
    font-weight: 650;
  }
  .second {
    color: var(--text-muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .bar {
    display: block;
    height: 4px;
    margin-top: 6px;
    overflow: hidden;
    border-radius: 2px;
    background: var(--surface-3);
  }
  .bar > span {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .rail-button {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    margin: 2px 0;
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
  }
  .ring circle {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
  }
  .ring .track {
    stroke-opacity: 0.3;
  }
  .ring .fill {
    stroke-linecap: round;
    transform: rotate(-90deg);
    transform-origin: 50% 50%;
  }
  @keyframes badge-in {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
  }
  @media (forced-colors: active) {
    .pill,
    .card,
    .rail-button {
      border: 1px solid ButtonText;
    }
  }
</style>
