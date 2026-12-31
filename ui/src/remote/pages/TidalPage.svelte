<script lang="ts">
  import { withoutVideoLinks, type PagePath } from "../../lib/pageLinks";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import Sections from "../components/Sections.svelte";
  import { useRemote } from "../context";
  import { t } from "../i18n.svelte";

  /// A TIDAL page a page link opens (a genre, mood or decade from Explore). Its own
  /// links (sub-genres) open further pages the same way.
  let { path, title }: { path: PagePath; title: string } = $props();
  const { api } = useRemote();

  async function load() {
    return withoutVideoLinks(await api.getPage(path)).filter((section) => section.items.length > 0);
  }
</script>

<div class="page">
  <PageHead title={title || t("feed.explore")} />
  <Loader {load} key={path}>
    {#snippet children(sections)}
      {#if sections.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {/if}
      <Sections {sections} />
    {/snippet}
  </Loader>
</div>
