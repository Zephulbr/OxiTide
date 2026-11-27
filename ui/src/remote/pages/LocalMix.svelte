<script lang="ts">
  import { formatTotalDuration } from "../../lib/format";
  import type { LocalMixEmptyReason, TrackSummary } from "../../lib/api";
  import DetailHead from "../components/DetailHead.svelte";
  import Loader from "../components/Loader.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { art, fromSummary } from "../convert";
  import { t, type RemoteKey } from "../i18n.svelte";
  import { mixTitle } from "../mixTitle";

  /// One of Local's mixes: its rows in the mix's order, played through the same path as a
  /// Local album (a row whose drive is away is left out). `id` is the mix's own id.
  let { id }: { id: string } = $props();
  const { api } = useRemote();

  /// What the PC says for an id that is not a mix (any more), as the desktop matches it.
  const GONE = "not in the library any more";
  const PAGE = 200;

  const EMPTY_MESSAGES: Record<LocalMixEmptyReason, RemoteKey> = {
    seed_not_analysed: "mix.empty.seedNotAnalysed",
    analysis_off: "mix.empty.analysisOff",
    too_few: "mix.empty.tooFew",
  };

  async function load() {
    const rows: TrackSummary[] = [];
    let mix = null;
    let reason: LocalMixEmptyReason | null = null;
    try {
      for (;;) {
        const page = await api.localMix(id, { offset: rows.length, limit: PAGE });
        mix = page.mix;
        reason = page.reason;
        rows.push(...page.items.items);
        if (page.items.items.length === 0 || rows.length >= page.items.total) break;
      }
    } catch (e) {
      if (String(e instanceof Error ? e.message : e).includes(GONE)) return { gone: true as const };
      throw e;
    }
    // A mix with no tracks says why, or else is gone.
    if (mix === null || (mix.track_count === 0 && reason === null)) return { gone: true as const };
    return { gone: false as const, mix, reason, rows: rows.map(fromSummary) };
  }
</script>

<div class="page">
  <Loader {load} key={id}>
    {#snippet children(result)}
      {#if result.gone}
        <p class="muted">{t("mix.gone")}</p>
      {:else if result.reason !== null}
        <DetailHead image={art(result.mix.covers[0], 640)} title={mixTitle(result.mix)} kind={t("kind.mix")} />
        <p class="muted why">{t(EMPTY_MESSAGES[result.reason])}</p>
      {:else}
        <DetailHead
          image={art(result.mix.covers[0], 640)}
          title={mixTitle(result.mix)}
          kind={t("kind.mix")}
          subtitle={[
            t("common.trackCount", { count: result.mix.track_count }),
            formatTotalDuration(result.rows.reduce((total, row) => total + row.duration, 0)),
          ]
            .filter(Boolean)
            .join(" · ")}
        />
        <TrackList tracks={result.rows} />
      {/if}
    {/snippet}
  </Loader>
</div>

<style>
  .why {
    text-align: center;
  }
</style>
