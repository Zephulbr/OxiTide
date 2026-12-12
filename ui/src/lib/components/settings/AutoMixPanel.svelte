<script lang="ts">
  import {
    api,
    type Automix2Status,
    type CrossfadeSettings,
    type TransitionReplay,
    type TransitionStyle,
  } from "../../api";
  import {
    AUTOMIX2_INTENSITIES,
    TRANSITION_STYLES,
    describeTransition,
    formatReplayTime,
    nearEndTarget,
  } from "../../dsp";
  import { errorMessage } from "../../errors";
  import type { Player } from "../../player.svelte";
  import Button from "./Button.svelte";
  import Notice from "./Notice.svelte";
  import SettingRow from "./SettingRow.svelte";
  import Segmented from "./Segmented.svelte";
  import ToggleRow from "./ToggleRow.svelte";
  import { t } from "../../i18n.svelte";

  /// AutoMix (experimental): transition style, the individually toggled
  /// helpers, the "last transition" readout and the replay lab. The replay
  /// lab's audio state lives here, so leaving the page stops it.
  let {
    crossfade,
    player,
    onchange,
    disabled = false,
  }: {
    crossfade: CrossfadeSettings;
    player: Player;
    onchange: (patch: Partial<CrossfadeSettings>) => void;
    /// Shown but inert while there is no crossfade to build on.
    disabled?: boolean;
  } = $props();

  let replay = $state<{ style: TransitionStyle; result: TransitionReplay } | null>(null);
  let replayPlaying = $state<TransitionStyle | null>(null);
  let replayBusy = $state(false);
  let replayError = $state("");
  let replayAudio: HTMLAudioElement | null = null;
  let replayUrl = "";

  const styleHint = $derived(TRANSITION_STYLES.find((s) => s.id === crossfade.style)?.hint ?? "");
  const intensityHint = $derived(
    AUTOMIX2_INTENSITIES.find((i) => i.id === crossfade.automix2_intensity)?.hint ?? "",
  );

  /// AutoMix2's map store, polled while it is on (every 3 s: mapping a song
  /// takes several seconds, and the readout is only a hint).
  let mapStatus = $state<Automix2Status | null>(null);
  $effect(() => {
    if (!crossfade.automix2 || disabled) {
      mapStatus = null;
      return;
    }
    let live = true;
    const poll = async () => {
      try {
        const status = await api.automix2Status();
        if (live) mapStatus = status;
      } catch {
        if (live) mapStatus = null;
      }
    };
    void poll();
    const timer = setInterval(poll, 3000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  });
  const mapLine = $derived.by(() => {
    if (!mapStatus) return "";
    if (!mapStatus.model_ready) return t("automix2.status.noModel");
    if (mapStatus.busy) return t("automix2.status.busy");
    if (mapStatus.last_error && mapStatus.failed > 0) {
      return t("automix2.status.failed", { error: mapStatus.last_error });
    }
    return t("automix2.status.mapped", { count: mapStatus.mapped });
  });

  function stopReplay() {
    replayAudio?.pause();
    replayAudio = null;
    replayPlaying = null;
    if (replayUrl) URL.revokeObjectURL(replayUrl);
    replayUrl = "";
  }

  async function playReplay(style: TransitionStyle) {
    replayBusy = true;
    replayError = "";
    try {
      const result = await api.automixRender(style);
      stopReplay();
      if (player.state.playing) await player.playPause();
      replay = { style, result };
      replayUrl = URL.createObjectURL(result.wav);
      const audio = new Audio(replayUrl);
      audio.onended = () => {
        if (replayAudio === audio) replayPlaying = null;
      };
      replayAudio = audio;
      replayPlaying = style;
      await audio.play();
    } catch (e) {
      replayError = errorMessage(e);
      stopReplay();
    } finally {
      replayBusy = false;
    }
  }

  $effect(() => stopReplay);
</script>

<SettingRow
  id="automix-style" label={t("settings.automixStyle.label")}
  description={styleHint}
  {disabled}
  stacked
>
  <Segmented
    label={t("settings.automixStyle.label")}
    {disabled}
    value={crossfade.style}
    options={TRANSITION_STYLES.map((s) => ({ value: s.id, label: s.label, hint: s.hint }))}
    onchange={(style) => onchange({ style })}
  />
</SettingRow>
<ToggleRow
  id="automix-trim" label={t("settings.automixTrim.label")}
  description={t("settings.automixTrim.description")}
  {disabled}
  checked={crossfade.trim_silence}
  onchange={(trim_silence) => onchange({ trim_silence })}
/>
<ToggleRow
  id="automix-resample" label={t("settings.automixResample.label")}
  description={t("settings.automixResample.description")}
  {disabled}
  checked={crossfade.resample}
  onchange={(resample) => onchange({ resample })}
/>
<ToggleRow
  id="automix-beat" label={t("settings.automixBeat.label")}
  description={t("settings.automixBeat.description")}
  {disabled}
  checked={crossfade.beat_match}
  onchange={(beat_match) => onchange({ beat_match })}
/>

<ToggleRow
  id="automix2" label={t("automix2.toggle.label")}
  description={t("automix2.toggle.description")}
  {disabled}
  checked={crossfade.automix2}
  onchange={(automix2) => onchange({ automix2 })}
/>
{#if crossfade.automix2}
  <SettingRow
    id="automix2-intensity" label={t("automix2.intensity.label")}
    description={intensityHint}
    {disabled}
    stacked
  >
    <Segmented
      label={t("automix2.intensity.label")}
      {disabled}
      value={crossfade.automix2_intensity}
      options={AUTOMIX2_INTENSITIES.map((i) => ({ value: i.id, label: i.label, hint: i.hint }))}
      onchange={(automix2_intensity) => onchange({ automix2_intensity })}
    />
  </SettingRow>
  {#if mapLine}
    <p class="status muted small" aria-live="polite">{mapLine}</p>
  {/if}
{/if}

<SettingRow
  label={t("settings.tryIt.label")}
  description={t("settings.tryIt.description")}
  {disabled}
>
  {#if player.state.current && player.state.duration_ms > 0}
    <Button
      icon="skip-forward"
      {disabled}
      onclick={() => player.seek(nearEndTarget(player.state.duration_ms))}
    >
      {t("automix.jumpNearEnd")}
    </Button>
  {:else}
    <span class="muted small">{t("automix.playToTry")}</span>
  {/if}
</SettingRow>

{#if player.state.last_transition}
  {@const summary = describeTransition(player.state.last_transition)}
  <SettingRow label={t("settings.lastTransition.label")} stacked>
    <div class="report" aria-live="polite">
      <strong>{summary.title}</strong>
      <ul>
        {#each summary.details as line (line)}<li>{line}</li>{/each}
      </ul>
    </div>
  </SettingRow>
{/if}

<SettingRow
  id="automix-replay" label={t("settings.automixReplay.label")}
  description={t("settings.automixReplay.description")}
  {disabled}
  stacked
>
  <div class="replay" role="group" aria-label={t("automix.replayGroup")}>
    {#each TRANSITION_STYLES as option (option.id)}
      <Button
        icon={replayPlaying === option.id ? "square" : "play"}
        disabled={replayBusy || disabled}
        aria-pressed={replayPlaying === option.id}
        onclick={() => (replayPlaying === option.id ? stopReplay() : playReplay(option.id))}
      >{replayPlaying === option.id ? t("automix.stopReplay", { style: option.label }) : option.label}</Button>
    {/each}
  </div>
</SettingRow>
{#if replayError}
  <div class="status"><Notice kind="warning">{replayError}</Notice></div>
{:else if replay}
  {@const summary = describeTransition(replay.result.report)}
  <p class="status muted small" aria-live="polite">
    {summary.title}: overlap {formatReplayTime(replay.result.overlap_start_ms)}–{formatReplayTime(replay.result.overlap_end_ms)}
    · {summary.details.join(" · ")}
  </p>
{/if}

<style>
  .small {
    font-size: 12.5px;
  }
  .report {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .report ul {
    margin: 0;
    padding-left: 18px;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.55;
  }
  .replay {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .status {
    margin: 0;
    padding: 0 18px 14px;
  }
  .status :global(.notice) {
    margin: 0;
  }
</style>
