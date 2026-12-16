<script lang="ts">
  import { untrack } from "svelte";
  import { api, type AnalysisStatus, type Config, type LocalRootDto } from "../../api";
  import { analysisStatus as analysis } from "../../analysisStatus.svelte";
  import { clockOptions, TIME_OF_DAY } from "../../clock.svelte";
  import { errorMessage } from "../../errors";
  import { i18n, t } from "../../i18n.svelte";
  import { libraryErrorMessage } from "../../localLibrary";
  import { sidebarLayout } from "../../sidebarLayout.svelte";
  import { sources, type SourceEntry } from "../../sources.svelte";
  import { tagHealth } from "../../tagHealth.svelte";
  import type { Toasts } from "../../toasts.svelte";
  import { invalidateLocalMixes } from "../../viewData";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import Icon from "../Icon.svelte";
  import LocalFolderList from "../LocalFolderList.svelte";
  import ProgressBar from "../ProgressBar.svelte";
  import Button from "./Button.svelte";
  import Notice from "./Notice.svelte";
  import Select from "./Select.svelte";
  import SettingRow from "./SettingRow.svelte";
  import ToggleRow from "./ToggleRow.svelte";

  /// Local's rows on its Sources card (V2-D38): the music folders (connected or missing,
  /// track counts, *Remove*, and the switch to read an external disk that does not say it is
  /// an SSD while music plays from it), *Add folder*, *Rescan*, *Forget missing…* and the folder-art
  /// preference, the analysis toggles and progress (V2-D28), the hour the mixes reshuffle at
  /// (V2-D15), and the Tag health link with the switch for its sidebar count.
  let {
    entry,
    config,
    onConfig,
    onError,
    toasts,
    onOpenTagHealth,
  }: {
    /// Opens the tag health page; without it the row shows the count only.
    onOpenTagHealth?: () => void;
    entry: SourceEntry;
    config: Config;
    onConfig: (next: Config) => void;
    onError: (failure: unknown) => void;
    toasts: Toasts;
  } = $props();

  const sidebar = sidebarLayout();

  let roots = $state<LocalRootDto[]>([]);
  let loadError = $state("");
  let actionError = $state("");
  let busy = $state(false);
  /// The forget dialogs: the first asks (its checkbox also removes favorites), the second is final.
  let forgetStep = $state<"ask" | "final" | null>(null);
  let forgetAlso = $state(false);

  async function load() {
    try {
      roots = await api.localRoots();
      loadError = "";
    } catch (e) {
      loadError = libraryErrorMessage(errorMessage(e));
    }
  }

  // The folders are read again when a scan settles or the source changes state. A scan's
  // progress ticks are not a reason to ask again.
  $effect(() => {
    void sources.settled;
    void entry.state;
    untrack(() => void load());
  });

  function folderName(root: LocalRootDto): string {
    return root.volume_label ?? root.path ?? t("onboarding.folderUnnamed");
  }

  async function addFolder() {
    busy = true;
    actionError = "";
    try {
      const added = await api.localAddFolder();
      if (added !== null) {
        toasts.show(t("sources.local.added", { name: folderName(added) }), { severity: "success" });
      }
      await load();
    } catch (e) {
      onError(e);
    } finally {
      busy = false;
    }
  }

  async function rescan() {
    try {
      await api.localRescan();
      toasts.show(t("sources.local.rescanning"), { severity: "success" });
    } catch (e) {
      onError(e);
    }
  }

  async function removeFolder(root: LocalRootDto) {
    try {
      await api.localRemoveRoot(root.id);
      await load();
    } catch (e) {
      onError(e);
    }
  }

  /// The mark of one drive (T51): every folder on it shows the change at once; a refusal
  /// puts the folders back as they were.
  function setDriveMark(root: LocalRootDto, on: boolean) {
    const volume = root.volume_id;
    const mark = (value: boolean) => {
      roots = roots.map((each) => (each.volume_id === volume ? { ...each, drive_marked: value } : each));
      const others = config.local.read_beside_playback.filter((known) => known !== volume);
      const marks = value ? [...others, volume].sort() : others;
      onConfig({ ...config, local: { ...config.local, read_beside_playback: marks } });
    };
    mark(on);
    api.localReadBesidePlayback(volume, on).catch((e) => {
      mark(!on);
      onError(e);
    });
  }

  function setFolderArt(on: boolean) {
    onConfig({ ...config, local: { ...config.local, prefer_folder_art: on } });
    api.localPreferFolderArt(on).catch(onError);
  }

  function setArtistPictures(on: boolean) {
    onConfig({ ...config, local: { ...config.local, fetch_artist_pictures: on } });
    api.localFetchArtistPictures(on).catch(onError);
  }

  function setMissingCovers(on: boolean) {
    onConfig({ ...config, local: { ...config.local, fetch_missing_covers: on } });
    api.localFetchMissingCovers(on).catch(onError);
  }

  function setAnalysis(on: boolean) {
    onConfig({ ...config, local: { ...config.local, analysis: on } });
    api.localAnalysis(on).catch(onError);
  }

  function setAnalysisPause(on: boolean) {
    onConfig({ ...config, local: { ...config.local, analysis_pause_while_playing: on } });
    api.localAnalysisPauseWhilePlaying(on).catch(onError);
  }

  /// *Tracks analysed at once*: the values the backend offers.
  const atOnce = $derived(
    [1, 2, 4].map((count) => ({ value: String(count), label: t("settings.opt.analysisAtOnce", { count }) })),
  );

  function setAnalysisAtOnce(value: string) {
    const count = Number(value);
    onConfig({ ...config, local: { ...config.local, analysis_tracks_at_once: count } });
    api.localAnalysisTracksAtOnce(count).catch(onError);
  }

  /// The hours as the language writes a time of day, on the system's 12- or 24-hour clock.
  const hours = $derived.by(() => {
    const clock = new Intl.DateTimeFormat(i18n.locale, clockOptions(TIME_OF_DAY));
    return Array.from({ length: 24 }, (_, hour) => ({
      value: String(hour),
      // Any day without a clock change: every hour of it exists.
      label: clock.format(new Date(2001, 0, 1, hour)),
    }));
  });

  function setMixesHour(value: string) {
    const hour = Number(value);
    onConfig({ ...config, local: { ...config.local, mixes_day_start_hour: hour } });
    api.localMixesDayStart(hour).then(invalidateLocalMixes).catch(onError);
  }

  $effect(() => {
    untrack(() => analysis.start());
  });

  /// The library scan under the folder buttons, as the sidebar's chip shows it but with the
  /// file counts: `progress` is `null` while the walk is still finding files and during the
  /// index pass, whose size is not known.
  const scan = $derived.by((): { text: string; progress: number | null } | null => {
    const activity = sources.activity(entry.key);
    if (activity.kind === "scanning") {
      if (activity.total === 0) {
        return {
          text:
            activity.done === 0
              ? t("source.activity.finding")
              : t("sources.local.scanFinding", { count: activity.done }),
          progress: null,
        };
      }
      return {
        text: t("source.activity.scanning", { done: activity.done, total: activity.total }),
        progress: activity.done / activity.total,
      };
    }
    if (activity.kind === "indexing") {
      return { text: t("source.activity.indexing", { count: activity.count }), progress: null };
    }
    return null;
  });

  /// The progress line's numbers: failed tracks and tracks whose file is missing count as
  /// done (owner, 2026-11-28: the line can reach its total; the missing ones have a line of
  /// their own below it).
  const progress = $derived.by(() => {
    const status = analysis.status;
    if (status === null) return null;
    return {
      done: Math.min(status.total, status.analysed + status.failed + status.missing),
      total: status.total,
      failed: status.failed,
    };
  });

  /// The folding groups, closed at first; each heading says what is inside while closed.
  let artworkOpen = $state(false);
  let analysisOpen = $state(false);

  const artworkSummary = $derived.by(() => {
    const lookups = [config.local.prefer_folder_art, config.local.fetch_artist_pictures, config.local.fetch_missing_covers];
    return t("sources.local.group.artworkSummary", { on: lookups.filter(Boolean).length, total: lookups.length });
  });

  const analysisSummary = $derived.by((): string | null => {
    if (!config.local.analysis) return t("sources.local.group.analysisOff");
    if (progress === null || progress.total === 0) return null;
    return progress.failed > 0
      ? t("sources.local.group.analysisSummaryFailed", { done: progress.done, total: progress.total, failed: progress.failed })
      : t("sources.local.group.analysisSummary", { done: progress.done, total: progress.total });
  });

  /// What the job is doing now; `null` once everything is done.
  function stateLine(status: AnalysisStatus): string | null {
    if (status.running) return t("sources.local.analysisState.running");
    switch (status.paused_reason) {
      case "off":
        return t("sources.local.analysisState.off");
      case "perf":
        return t("sources.local.analysisState.perf");
      case "unavailable":
        return t("sources.local.analysisState.unavailable");
      case "scan":
        return t("sources.local.analysisState.scan");
      case "playback":
        return t("sources.local.analysisState.playback");
      case "transition":
        return t("sources.local.analysisState.transition");
      case "battery":
        return t("sources.local.analysisState.battery");
      case "playing":
        return t("sources.local.analysisState.playing");
      case "drive":
        return t("sources.local.analysisState.drive");
      case null:
        return null;
    }
  }

  /// Forgets the folders that are not connected, and the tracks left with none. A refusal (a
  /// drive away while favorites go too) is shown here, as its message.
  async function forget(alsoDangling: boolean) {
    forgetStep = null;
    busy = true;
    actionError = "";
    try {
      const done = await api.localForgetMissing(alsoDangling);
      toasts.show(
        t("sources.local.forgetDone", {
          locations: done.locations,
          tracks: done.tracks,
          favorites: done.favorites,
        }),
        { severity: "success" },
      );
      await load();
    } catch (e) {
      actionError = libraryErrorMessage(errorMessage(e));
    } finally {
      busy = false;
    }
  }
</script>

<!-- Grouped under small headings: Library, Artwork, Analysis, Mixes. Artwork and Analysis
     fold (closed at first, a one-line summary on their heading); the settings search opens
     a folded group to reach its row (Settings' `jumpTo`). -->
{#snippet foldHead(label: string, summary: string | null, open: boolean)}
  <summary class="group-head fold">
    <Icon name={open ? "chevron-down" : "chevron-right"} size={14} />
    <span class="group-name">{label}</span>
    {#if !open && summary}<span class="group-summary tnum">{summary}</span>{/if}
  </summary>
{/snippet}

<h4 class="group-head lead">{t("sources.local.group.library")}</h4>
<SettingRow
  id="local-folders"
  label={t("settings.localFolders.label")}
  description={t("sources.local.foldersHelp")}
>
  <Button variant="primary" icon="plus" disabled={busy} onclick={addFolder}>{t("onboarding.addFolder")}</Button>
  <Button icon="refresh-cw" disabled={busy} onclick={rescan}>{t("sources.local.rescan")}</Button>
  <Button icon="folder-minus" disabled={busy} onclick={() => (forgetStep = "ask")}>{t("sources.local.forget")}</Button>
  {#snippet below()}
    {#if scan !== null}
      <div class="scan" data-scan-progress>
        <ProgressBar value={scan.progress} label={t("sources.local.scanLabel")} />
        <!-- Not a live region: a scan ticks several times a second. -->
        <p>{scan.text}</p>
      </div>
    {/if}
    {#if loadError}<Notice kind="warning">{loadError}</Notice>{/if}
    {#if actionError}<Notice kind="warning">{actionError}</Notice>{/if}
    {#snippet folderAction(root: LocalRootDto)}
      <Button
        compact
        icon="x"
        aria-label={t("sources.local.removeFolderNamed", { name: folderName(root) })}
        onclick={() => removeFolder(root)}
      >{t("sources.local.removeFolder")}</Button>
    {/snippet}
    <LocalFolderList roots={roots} detailed row={folderAction} onMarkDrive={setDriveMark} />
  {/snippet}
</SettingRow>

<SettingRow
  id="local-tag-health"
  label={t("tagHealth.settings.label")}
  description={tagHealth.view === "ready" ? t("tagHealth.settings.description", { count: tagHealth.count }) : undefined}
>
  {#if onOpenTagHealth}
    <Button icon="shield-check" onclick={onOpenTagHealth}>{t("tagHealth.settings.open")}</Button>
  {/if}
</SettingRow>
<!-- The sidebar's to-do count by Tag health (stored with the sidebar's layout, as its right-click
     item is); this card keeps its own count either way. -->
<ToggleRow
  id="local-tag-health-count"
  label={t("tagHealth.settings.sidebarCount")}
  description={t("tagHealth.settings.sidebarCountDescription")}
  checked={sidebar.prefs.issueCount}
  onchange={(show) => sidebar.setIssueCount(show)}
/>

<details class="group" bind:open={artworkOpen}>
  {@render foldHead(t("sources.local.group.artwork"), artworkSummary, artworkOpen)}
  <ToggleRow
    id="local-folder-art"
    label={t("settings.localFolderArt.label")}
    description={t("settings.localFolderArt.description")}
    checked={config.local.prefer_folder_art}
    onchange={setFolderArt}
  />

  <ToggleRow
    id="local-artist-pictures"
    label={t("settings.localArtistPictures.label")}
    description={t("settings.localArtistPictures.description")}
    checked={config.local.fetch_artist_pictures}
    onchange={setArtistPictures}
  />

  <ToggleRow
    id="local-missing-covers"
    label={t("settings.localMissingCovers.label")}
    description={t("settings.localMissingCovers.description")}
    checked={config.local.fetch_missing_covers}
    onchange={setMissingCovers}
  />
</details>

<details class="group" bind:open={analysisOpen}>
  {@render foldHead(t("sources.local.group.analysis"), analysisSummary, analysisOpen)}
  <ToggleRow
    id="local-analysis"
    label={t("settings.localAnalysis.label")}
    description={t("settings.localAnalysis.description")}
    checked={config.local.analysis}
    onchange={setAnalysis}
  />

  <ToggleRow
    id="local-analysis-pause"
    label={t("settings.localAnalysisPause.label")}
    description={t("settings.localAnalysisPause.description")}
    checked={config.local.analysis_pause_while_playing}
    onchange={setAnalysisPause}
  />

  <SettingRow
    id="local-analysis-at-once"
    label={t("settings.localAnalysisAtOnce.label")}
    description={t("settings.localAnalysisAtOnce.description")}
  >
    <Select
      value={String(config.local.analysis_tracks_at_once ?? 1)}
      options={atOnce}
      label={t("settings.localAnalysisAtOnce.label")}
      width={140}
      onchange={setAnalysisAtOnce}
    />
  </SettingRow>

  {#if analysis.status !== null && progress !== null}
    {@const status = analysis.status}
    {@const state = stateLine(status)}
    <SettingRow label={t("settings.localAnalysisProgress.label")}>
      {#snippet below()}
        <div class="analysis" data-analysis-progress>
          {#if progress.total === 0}
            <p>{t("sources.local.analysisEmpty")}</p>
          {:else}
            <p>{t("sources.local.analysisProgress", { done: progress.done, total: progress.total })}</p>
            {#if progress.failed > 0}
              <p>{t("sources.local.analysisFailed", { count: progress.failed })}</p>
            {/if}
            {#if status.away > 0}
              <p>{t("sources.local.analysisAway", { count: status.away })}</p>
            {/if}
            {#if status.missing > 0}
              <p>{t("sources.local.analysisMissing", { count: status.missing })}</p>
            {/if}
          {/if}
          {#if state !== null}<p class="state">{state}</p>{/if}
        </div>
      {/snippet}
    </SettingRow>
  {/if}
</details>

<h4 class="group-head">{t("sources.local.group.mixes")}</h4>
<SettingRow
  id="local-mixes-hour"
  label={t("settings.localMixesHour.label")}
  description={t("settings.localMixesHour.description")}
>
  <Select
    value={String(config.local.mixes_day_start_hour)}
    options={hours}
    label={t("settings.localMixesHour.label")}
    width={140}
    onchange={setMixesHour}
  />
</SettingRow>

<style>
  /* A group's heading: small, muted capitals over its rows, with a hairline above that
     closes the group before it. The first sits under the card's header (its own rule), or
     under the switch's note. */
  .group-head {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 14px 18px 4px;
    border-top: 1px solid var(--line);
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 650;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .group-head.lead {
    border-top: 0;
  }
  :global(.set-row) + .group-head.lead {
    border-top: 1px solid var(--line);
  }
  /* A folding group's heading is its summary: the whole line toggles it, and a closed one
     says what is inside on the right. */
  .group-head.fold {
    padding-bottom: 14px;
    cursor: pointer;
    list-style: none;
  }
  .group[open] > .group-head.fold {
    padding-bottom: 4px;
  }
  .group-head.fold::-webkit-details-marker {
    display: none;
  }
  .group-head.fold:hover,
  .group-head.fold:focus-visible {
    color: var(--text);
  }
  .group-head.fold :global(svg) {
    flex: none;
    margin-left: -2px;
  }
  .group-summary {
    margin-left: auto;
    overflow: hidden;
    font-size: 12.5px;
    font-weight: 500;
    letter-spacing: 0;
    text-overflow: ellipsis;
    text-transform: none;
    white-space: nowrap;
  }
  .scan {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 10px;
  }
  .scan p {
    margin: 0;
    color: var(--text-muted);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
  }
  .analysis {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--text);
  }
  .analysis p {
    margin: 0;
  }
  .analysis .state {
    color: var(--text-muted);
  }
</style>

{#if forgetStep === "ask"}
  <ConfirmDialog
    title={t("sources.local.forgetTitle")}
    message={t("sources.local.forgetMessage")}
    confirmLabel={t("sources.local.forgetAction")}
    optOutLabel={t("sources.local.forgetAlso")}
    onconfirm={(also) => {
      if (also) {
        forgetAlso = true;
        forgetStep = "final";
      } else {
        void forget(false);
      }
    }}
    oncancel={() => (forgetStep = null)}
  />
{:else if forgetStep === "final"}
  <ConfirmDialog
    title={t("sources.local.forgetFinalTitle")}
    message={t("sources.local.forgetFinal")}
    confirmLabel={t("sources.local.forgetFinalAction")}
    onconfirm={() => void forget(forgetAlso)}
    oncancel={() => (forgetStep = null)}
  />
{/if}
