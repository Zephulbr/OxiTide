<script lang="ts">
  import type { M3u8MissReason } from "../api";
  import { t } from "../i18n.svelte";
  import { getM3u8Transfer, type M3u8Transfer } from "../m3u8Transfer.svelte";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";

  /// The report of an M3U8 import (V2-D22): what became a playlist and the lines that did not.
  /// Mounted once in App; `transfer.importPlaylist()` fills it. The lines name the user's own
  /// files: they are shown and copied here, and nothing logs them.
  let { transfer: given }: { transfer?: M3u8Transfer } = $props();
  // svelte-ignore state_referenced_locally
  const transfer = given ?? getM3u8Transfer();

  const report = $derived(transfer?.report ?? null);

  function reasonText(reason: M3u8MissReason): string {
    switch (reason) {
      case "remote":
        return t("m3u8.reason.remote");
      case "url":
        return t("m3u8.reason.url");
      case "path":
        return t("m3u8.reason.path");
      case "not_found":
        return t("m3u8.reason.notFound");
      case "unsupported":
        return t("m3u8.reason.unsupported");
      case "unreadable":
        return t("m3u8.reason.unreadable");
      default:
        return t("m3u8.reason.notInLibrary");
    }
  }
</script>

{#if transfer && report}
  <Modal title={t("m3u8.report.title")} onclose={() => transfer.closeReport()}>
    <div class="report">
      <p class="summary" role="status">
        {#if report.playlist}
          {t("m3u8.report.summary", { name: report.playlist.name, added: report.added, total: report.total })}
        {:else}
          {t("m3u8.report.none", { total: report.total })}
        {/if}
      </p>
      {#if report.misses.length > 0}
        <p class="label" id="m3u8-misses">
          {t("m3u8.report.listLabel", { count: report.misses.length })}
        </p>
        <ul class="misses" aria-labelledby="m3u8-misses">
          {#each transfer.shown as miss (miss.line)}
            <li>
              <span class="line tnum">{t("m3u8.report.line", { line: miss.line })}</span>
              <span class="what" title={miss.text}>{miss.label ?? miss.text}</span>
              {#if miss.label !== null}
                <span class="path" title={miss.text}>{miss.text}</span>
              {/if}
              <span class="why">{reasonText(miss.reason)}</span>
            </li>
          {/each}
        </ul>
        {#if transfer.hidden > 0}
          <p class="more muted">{t("m3u8.report.more", { count: transfer.hidden })}</p>
        {/if}
      {/if}
      <p class="actions">
        {#if report.misses.length > 0}
          <button type="button" onclick={() => void transfer.copyMisses()}>
            <Icon name="copy" size={14} />{t("m3u8.report.copy")}
          </button>
        {/if}
        <button type="button" class="primary" onclick={() => transfer.closeReport()}>{t("common.close")}</button>
      </p>
    </div>
  </Modal>
{/if}

<style>
  .report {
    display: grid;
    gap: 8px;
    min-width: min(460px, 76vw);
  }
  .summary {
    margin: 0;
    font-weight: 600;
  }
  .label {
    margin: 4px 0 0;
    color: var(--text-muted);
    font-size: 12px;
  }
  .misses {
    display: grid;
    gap: 2px;
    max-height: 280px;
    margin: 0;
    padding: 0;
    overflow: auto;
    list-style: none;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  .misses li {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 0 10px;
    padding: 6px 10px;
  }
  .misses li + li {
    border-top: 1px solid var(--line);
  }
  .line {
    grid-row: span 3;
    color: var(--text-muted);
    font-size: 12px;
    white-space: nowrap;
  }
  .what,
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .path,
  .why {
    color: var(--text-muted);
    font-size: 12px;
  }
  .more {
    margin: 0;
    font-size: 12px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin: 8px 0 0;
  }
  .actions button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 36px;
    padding: 0 16px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text);
    font-weight: 600;
  }
  .actions button.primary {
    border-color: color-mix(in srgb, var(--accent) 45%, transparent);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    color: var(--accent);
  }
</style>
