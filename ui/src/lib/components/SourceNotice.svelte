<script lang="ts">
  import { t } from "../i18n.svelte";
  import type { SourceNotice as NoticeState } from "../searchTabs";

  let {
    name,
    notice,
    onSetUp,
  }: {
    /// The source's name, as its tab shows it.
    name: string;
    notice: NoticeState;
    /// Set up a source that was enabled but never configured.
    onSetUp?: () => void;
  } = $props();

  function textOf(state: NoticeState): string {
    if (state.kind === "signedOut") return t("search.source.signedOut", { source: name });
    if (state.kind === "needsSetup") return t("search.source.needsSetup", { source: name });
    if (state.kind === "unavailable") return t("nav.source.unavailable");
    return t("nav.source.error");
  }
</script>

<div class="notice">
  <p class="state">{textOf(notice)}</p>
  {#if notice.kind === "error" && notice.detail}
    <p class="detail">{notice.detail}</p>
  {/if}
  {#if notice.kind === "needsSetup" && onSetUp}
    <button type="button" class="tool-btn" onclick={onSetUp}>{t("nav.local.setUp")}</button>
  {/if}
</div>

<style>
  /* A source that cannot answer says so in its place: one muted line, the
     detail under it when the source gave one. */
  .notice {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    padding: 4px 0;
  }
  .state {
    margin: 0;
    color: var(--text-muted);
    font-size: 13px;
  }
  .detail {
    margin: 0;
    color: var(--text-muted);
    font-size: 12.5px;
  }
</style>
