<script lang="ts">
  import { api, type LocalTrackFile } from "../api";
  import { formatDuration, formatNumber } from "../format";
  import { factsOf, formatSize, neutralFormatLine } from "../localFormat";
  import { libraryErrorMessage } from "../localLibrary";
  import { t } from "../i18n.svelte";
  import type { TrackRef } from "../refs";
  import ErrorState from "./ErrorState.svelte";
  import Icon from "./Icon.svelte";

  let { track }: { track: TrackRef } = $props();

  let file = $state<LocalTrackFile | null>(null);
  let loading = $state(true);
  let error = $state("");
  let revealError = $state("");
  /// Each open asks the source afresh: no cache, since a drive can come or go while the
  /// panel is open. A reply that arrives after a newer request is dropped.
  let loadToken = 0;

  $effect(() => {
    const ref = track;
    const token = ++loadToken;
    loading = true;
    error = "";
    revealError = "";
    file = null;
    api.localTrackFile(ref).then(
      (loaded) => {
        if (token !== loadToken) return;
        file = loaded;
        loading = false;
      },
      (failure) => {
        if (token !== loadToken) return;
        error = libraryErrorMessage(String(failure));
        loading = false;
      },
    );
  });

  const badge = $derived(
    file?.badge === "usb" ? t("onboarding.badgeUsb") : file?.badge === "this_pc" ? t("onboarding.badgeThisPc") : null,
  );
  const line = $derived(file ? neutralFormatLine(factsOf(file.format)) : "");

  async function reveal() {
    revealError = "";
    try {
      await api.localShowInFolder(track);
    } catch (failure) {
      revealError = libraryErrorMessage(String(failure));
    }
  }
</script>

{#if loading}
  <p class="muted pad">{t("info.loading")}</p>
{:else if error}
  <ErrorState message={error} />
{:else if file}
  <div class="local-info">
    <dl class="facts">
      <div>
        <dt>{t("localInfo.path")}</dt>
        <dd class="path">{file.path ?? "—"}</dd>
      </div>
      <div>
        <dt>{t("localInfo.drive")}</dt>
        <dd class="drive">
          <span>{file.volume_label ?? t("localInfo.unknownDrive")}</span>
          {#if badge}<span class="badge">{badge}</span>{/if}
          <span class="status" class:away={!file.connected}>
            {file.connected ? t("localInfo.connected") : t("player.notConnected")}
          </span>
        </dd>
      </div>
      <div>
        <dt>{t("table.column.quality")}</dt>
        <dd>{line}</dd>
      </div>
      {#if file.format.bitrate_kbps !== null}
        <div>
          <dt>{t("localInfo.bitrate")}</dt>
          <dd>{t("format.kbps", { kbps: formatNumber(file.format.bitrate_kbps) })}</dd>
        </div>
      {/if}
      <div>
        <dt>{t("localInfo.size")}</dt>
        <dd>{formatSize(file.size_bytes)}</dd>
      </div>
      <div>
        <dt>{t("info.duration")}</dt>
        <dd>{formatDuration(file.duration_secs)}</dd>
      </div>
      <div>
        <dt>{t("localInfo.copies")}</dt>
        <dd>{t("localInfo.copiesCount", { count: file.copies })}</dd>
      </div>
    </dl>

    <div class="reveal">
      <button
        type="button"
        class="tool-btn"
        disabled={!file.connected}
        aria-describedby={file.connected ? undefined : "local-info-away"}
        onclick={reveal}
      >
        <Icon name="folder" size={16} />{t("menu.showInFolder")}
      </button>
      {#if !file.connected}<p id="local-info-away" class="muted">{t("localInfo.driveAway")}</p>{/if}
      {#if revealError}<p class="error">{revealError}</p>{/if}
    </div>
  </div>
{:else}
  <p class="muted pad">{t("info.notFound")}</p>
{/if}

<style>
  .local-info {
    display: flex;
    flex-direction: column;
    gap: 20px;
    min-height: 0;
    overflow-y: auto;
    padding-right: 4px;
  }
  .pad {
    padding: 8px 0;
  }
  .facts {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin: 0;
    padding: 0;
  }
  .facts div {
    display: grid;
    grid-template-columns: 88px minmax(0, 1fr);
    gap: 8px;
    align-items: baseline;
  }
  .facts dt {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  .facts dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* The drive's name, its USB or This PC badge and whether it is connected, on one line. */
  .drive {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 8px;
  }
  .badge {
    padding: 1px 8px;
    border-radius: 999px;
    background: var(--surface-3);
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .status {
    color: var(--text-muted);
  }
  .status.away {
    color: var(--warning);
  }
  .path {
    font-variant-numeric: tabular-nums;
  }
  .reveal {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    border-top: 1px solid var(--line);
    padding-top: 14px;
  }
  .muted {
    color: var(--text-muted);
    margin: 0;
  }
  .error {
    color: var(--danger);
    margin: 0;
  }
</style>
