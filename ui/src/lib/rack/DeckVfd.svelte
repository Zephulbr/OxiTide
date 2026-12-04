<script lang="ts">
  import type { Snippet } from "svelte";
  import { cast, type CastView } from "../cast.svelte";
  import { castLine } from "../castLine";
  import { castStart } from "../castStart.svelte";
  import type { Player } from "../player.svelte";
  import { engineError, engineNotice } from "../engineNotices";
  import { clock, currentIndex, repeatAnnunciator } from "./deck";
  import SevenSeg from "./SevenSeg.svelte";
  import VfdSeek from "./VfdSeek.svelte";
  import { t, type MessageKey } from "../i18n.svelte";

  const PHASES: Record<Exclude<CastView["phase"], "casting">, MessageKey> = {
    connecting: "cast.strip.connecting",
    reconnecting: "cast.strip.reconnecting",
    stopping: "cast.strip.stopping",
  };

  /// The deck's VFD (DESIGN §5.4): title and sub line beside the 7-segment
  /// time, the segmented seek bar and the annunciator row. Shared by the deck,
  /// the narrow-window strip and the Rack mini player; `top` is the Display
  /// face's extra block above the title.
  let {
    player,
    tall = false,
    segHeight = 22,
    top,
  }: { player: Player; tall?: boolean; segHeight?: number; top?: Snippet } = $props();

  const state = $derived(player.state);
  const current = $derived(state.current);
  const position = $derived(player.pendingSeek ?? state.position_ms);
  const index = $derived(currentIndex(state));
  const message = $derived(
    state.error ? engineError(state.error) : engineNotice(state.bit_perfect_notice ?? ""),
  );
  /// The faceplate's casting line (spec §5.8): "<device> · <tier>" (or the phase) and the
  /// Stop key, on the deck, the fold strip and the Rack mini player alike.
  const castView = $derived(cast.view(state.cast));
  const castText = $derived.by(() => {
    const view = castView;
    if (!view) return null;
    if (view.phase === "casting") {
      // The device starting or buffering (T68), then "<device> · <tier>".
      return castStart.line(state) ?? castLine(state) ?? t("cast.strip.casting", { device: view.device.name });
    }
    return t(PHASES[view.phase], { device: view.device.name });
  });
</script>

<div class="rk-vfd deckvfd" class:tall>
  {@render top?.()}
  <div class="row">
    <div class="titles">
      <div class="rk-vfd-text title">{current ? current.title : "No disc"}</div>
      <div class="rk-vfd-text sub" class:warn={message !== ""}>
        {message !== "" ? message : current ? `${current.artist}, ${current.album}` : t("rack.chooseSomething")}
      </div>
    </div>
    <SevenSeg value={clock(position)} height={segHeight} />
  </div>
  <VfdSeek {player} />
  {#if castView}
    <div class="row castrow">
      <div class="rk-vfd-text sub" role="status" title={castText}>{castText}</div>
      {#if castView.phase !== "connecting"}
        <button
          type="button"
          class="rk-key sm"
          disabled={castView.phase === "stopping"}
          aria-label={t("cast.stopCasting", { device: castView.device.name })}
          onclick={() => castView && void cast.stop(castView.device.name)}
        >{t("cast.stop")}</button>
      {/if}
    </div>
  {/if}
  <div class="row annos" aria-hidden="true">
    <div class="rk-anno">
      <span class:on={state.playing}>PLAY</span>
      <span class:on={state.buffering}>BUF</span>
      <span class:on={state.repeat !== "off"}>{repeatAnnunciator(state.repeat) ?? "RPT"}</span>
      <span class:on={state.shuffle}>SHUF</span>
      <!-- A cast leaves crossfade out, so its lamp's place says CAST. -->
      {#if state.cast}
        <span class="on">CAST</span>
      {:else}
        <span class="xfade" class:on={state.crossfade_ms > 0}>XFADE</span>
      {/if}
    </div>
    <div class="rk-anno"><span>TRK</span><span class:on={index >= 0}>{String(index + 1).padStart(2, "0")}/{String(state.queue.length).padStart(2, "0")}</span></div>
  </div>
</div>

<style>
  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .titles {
    min-width: 0;
  }
  .warn {
    color: var(--warning);
    text-shadow: none;
  }
  .annos {
    margin-top: 6px;
  }
  .castrow {
    margin-top: 6px;
  }
  .castrow .rk-vfd-text {
    min-width: 0;
  }
  .castrow .rk-key {
    flex: none;
  }
  /* The narrowest display (the Rack mini player at its 260px floor) cannot
     fit every annunciator beside the track counter; the crossfade lamp gives
     way rather than pushing the counter out of the window. */
  .deckvfd {
    container-type: inline-size;
  }
  @container (width < 250px) {
    .xfade {
      display: none;
    }
  }
  .deckvfd.tall {
    padding: 12px 14px 10px;
  }
  .tall .title {
    font-size: 16px;
  }
</style>
