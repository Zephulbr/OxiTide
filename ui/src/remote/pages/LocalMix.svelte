<script lang="ts">
  import type { LocalMixEmptyReason, TrackSummary } from "../../lib/api";
  import { formatTotalDuration } from "../../lib/format";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { art, fromSummary } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t, type RemoteKey } from "../i18n.svelte";
  import { mixTitle } from "../mixTitle";
  import { SongList } from "../songList.svelte";

  /// One of Local's mixes: its rows in the mix's order, played through the same path as a
  /// Local album (a row whose drive is away is left out). `id` is the mix's own id.
  let { id, seed = null }: { id: string; seed?: Seed | null } = $props();
  const remote = useRemote();
  const { api } = remote;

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
      if (String(e instanceof Error ? e.message : e).includes(GONE)) return null;
      throw e;
    }
    // A mix with no tracks says why, or else is gone.
    if (mix === null || (mix.track_count === 0 && reason === null)) return null;
    return { mix, reason, rows: rows.map(fromSummary) };
  }

  let found = $state.raw<Awaited<ReturnType<typeof load>>>(null);
  const list = new SongList(remote, () => found?.rows ?? [], { whole: true });
</script>

<div class="page">
  <PageHead
    look="cover"
    {seed}
    title={found ? mixTitle(found.mix) : ""}
    image={art(found?.mix.covers[0], 640)}
    note={found
      ? [
          t("kind.mix"),
          found.reason === null ? t("common.trackCount", { count: found.mix.track_count }) : "",
          formatTotalDuration(found.rows.reduce((total, row) => total + row.duration, 0)),
        ]
          .filter(Boolean)
          .join(" · ")
      : ""}
    list={found && found.reason === null ? list : null}
    find={list}
  />
  <Loader {load} key={id} bind:value={found}>
    {#snippet children(result)}
      {#if result === null}
        <p class="muted why">{t("mix.gone")}</p>
      {:else if result.reason !== null}
        <p class="muted why">{t(EMPTY_MESSAGES[result.reason])}</p>
      {:else}
        <TrackList {list} />
      {/if}
    {/snippet}
  </Loader>
</div>

<style>
  .why {
    text-align: center;
  }
</style>
