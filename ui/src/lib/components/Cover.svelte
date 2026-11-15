<script lang="ts">
  import { untrack } from "svelte";
  import { coverUrl, type CoverSize } from "../artwork";
  import { sources } from "../sources.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "../i18n.svelte";

  /// `uuid` takes an art ref (`<source>:<id>`) or a bare uuid saved before refs
  /// existed; both go through coverUrl.
  let {
    uuid,
    size = 320,
    radius = 6,
    alt = "",
  }: { uuid: string | null | undefined; size?: CoverSize; radius?: number; alt?: string } = $props();

  let failed = $state(false);
  /// The source list's settled count when a library cover failed.
  let failedAt = 0;
  const local = $derived(typeof uuid === "string" && uuid.startsWith("local:"));
  $effect(() => {
    uuid;
    failed = false;
  });
  // A library cover asked for before its library opened fails, and the webview
  // does not retry it (the library answers 503 until it opens). When a source
  // settles again, a failed library cover tries once more. Only a failed one
  // reads the count, so the rest of the page does not re-run with it.
  $effect(() => {
    if (!failed || !local) return;
    if (sources.settled === failedAt) return;
    untrack(() => {
      failed = false;
    });
  });
  const src = $derived(uuid && !failed ? coverUrl(uuid, size) : "");
</script>

{#if src}
  <img
    class="cover"
    style:border-radius="{radius}px"
    {src}
    {alt}
    loading="lazy"
    draggable="false"
    onerror={() => {
      failed = true;
      failedAt = sources.settled;
    }}
  />
{:else}
  <div class="cover fallback" style:border-radius="{radius}px" role="img" aria-label={alt || t("cover.none")}>
    <Icon name="music" size={20} />
  </div>
{/if}

<style>
  .cover {
    display: block;
    width: 100%;
    aspect-ratio: 1;
    object-fit: cover;
    background: var(--surface-2);
  }
  .fallback {
    display: grid;
    place-items: center;
    color: var(--text-muted);
    background: linear-gradient(135deg, var(--surface-2), var(--surface-3));
  }
</style>
