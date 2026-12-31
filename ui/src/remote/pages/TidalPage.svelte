<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import { withoutVideoLinks, type PagePath } from "../../lib/pageLinks";
  import Loader from "../components/Loader.svelte";
  import Sections from "../components/Sections.svelte";
  import { useRemote } from "../context";
  import { t } from "../i18n.svelte";

  /// A TIDAL page a page link opens (a genre, mood or decade from Explore). Its own
  /// links (sub-genres) open further pages the same way.
  let { path, title }: { path: PagePath; title: string } = $props();
  const { api, actions } = useRemote();

  async function load() {
    return withoutVideoLinks(await api.getPage(path)).filter((section) => section.items.length > 0);
  }
</script>

<div class="page">
  <header class="page-head">
    <button class="icon-btn" aria-label={t("common.back")} onclick={() => actions.back()}>
      <Icon name="chevron-left" size={22} />
    </button>
    <h1>{title || t("feed.explore")}</h1>
  </header>
  <Loader {load} key={path}>
    {#snippet children(sections)}
      {#if sections.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {/if}
      <Sections {sections} />
    {/snippet}
  </Loader>
</div>
