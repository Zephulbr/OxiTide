<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import { useRemote } from "../context";
  import { art } from "../convert";
  import { t, type RemoteKey } from "../i18n.svelte";
  import { hrefFor } from "../routes";
  import { rowsOf } from "../rowsOf";
  import type { Best } from "../search.svelte";
  import Art from "./Art.svelte";

  /// A search's best match, large and with its own Play key (RM2-D24).
  let { best }: { best: Best } = $props();
  const { api, actions } = useRemote();

  const KINDS = {
    track: "kind.track",
    album: "kind.album",
    artist: "kind.artist",
    playlist: "kind.playlist",
  } as const satisfies Record<Best["kind"], RemoteKey>;

  const shown = $derived(
    best.kind === "track"
      ? { title: best.row.title, line: best.row.artist, image: art(best.row.cover, 320), href: null }
      : {
          title: best.tile.title,
          // An artist's own line says only that it is one.
          line: best.kind === "artist" ? "" : best.tile.subtitle,
          image: best.tile.image,
          href: best.tile.route ? hrefFor(best.tile.route) : null,
        },
  );
  const line = $derived([t(KINDS[best.kind]), shown.line].filter(Boolean).join(" · "));
  let busy = $state(false);

  async function play() {
    if (busy) return;
    busy = true;
    try {
      const rows = best.kind === "track" ? [best.row] : best.tile.route ? await rowsOf(api, best.tile.route) : [];
      await actions.play(rows);
    } catch (e) {
      actions.fail(e);
    } finally {
      busy = false;
    }
  }
</script>

{#snippet what()}
  <Art src={shown.image} size={88} round={best.kind === "artist"} />
  <span class="words">
    <span class="title">{shown.title}</span>
    <span class="line muted">{line}</span>
  </span>
{/snippet}

<h2 class="label">{t("search.best")}</h2>
<div class="best">
  {#if shown.href}
    <a class="what" href={shown.href}>{@render what()}</a>
  {:else}
    <button class="what" onclick={play} aria-hidden="true" tabindex="-1">{@render what()}</button>
  {/if}
  <button class="key primary round" disabled={busy} aria-label={t("common.playNamed", { title: shown.title })} onclick={play}>
    <Icon name="play" size={21} />
  </button>
</div>

<style>
  .label {
    margin: 12px 0 8px;
    font-size: 19px;
  }
  .best {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px;
    border-radius: 16px;
    background: var(--lit-fill);
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 14px;
    text-align: left;
  }
  .what :global(.art) {
    border-radius: 12px;
    box-shadow: 0 6px 16px rgb(var(--drop-ink) / calc(0.35 * var(--drop-depth)));
  }
  .what :global(.art.round) {
    border-radius: 50%;
  }
  .words {
    min-width: 0;
  }
  .title {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    font-size: 19px;
    font-weight: 750;
    letter-spacing: -0.01em;
    line-height: 1.2;
  }
  .line {
    display: block;
    margin-top: 3px;
    font-size: 13px;
  }
  .round {
    width: 48px;
    height: 48px;
  }
  .round :global(svg path),
  .round :global(svg polygon) {
    fill: currentColor;
  }
</style>
