<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../api";
  import { appearance } from "../appearance.svelte";
  import type { IndexArtist } from "../artistIndex";
  import {
    loadSpotlight,
    peekSpotlight,
    playSpotlight,
    SPOT_TRACKS,
    type SpotAlbum,
    type Spotlight,
  } from "../artistSpotlight";
  import { coverUrl } from "../artwork";
  import { formatDuration } from "../format";
  import { heroScrim } from "../heroScrim";
  import { t } from "../i18n.svelte";
  import type { Route } from "../nav.svelte";
  import { artRefFromLegacy } from "../refs";
  import type { Toasts } from "../toasts.svelte";
  import ArtistPortrait from "./ArtistPortrait.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  /// The Artists page's panel (name order): the artist under the pointer or the
  /// keyboard, in its own colour (the artist page hero's tint, blurred photo and
  /// scrim), with Play, Shuffle and Open, its albums uncropped and its tracks: your
  /// most played for Local, TIDAL's top tracks for TIDAL. The header shows at once
  /// from the list's own data; albums and tracks follow from `lib/artistSpotlight.ts`.
  let {
    artist,
    toasts,
    onOpen,
    onOpenRoute,
  }: {
    artist: IndexArtist;
    toasts: Toasts;
    /// Opens the artist's page; absent when it has none (an own profile without one).
    onOpen?: () => void;
    onOpenRoute: (route: Route) => void;
  } = $props();

  let data = $state<Spotlight | null>(null);
  let failed = $state(false);
  let tint = $state<{ primary: string; secondary: string; tertiary: string } | null>(null);

  // The artist's albums and tracks, again whenever another artist comes up; an answer
  // for one that has gone by is dropped.
  $effect(() => {
    const ref = artist.ref;
    return untrack(() => {
      failed = false;
      if (ref === null) {
        data = null;
        return;
      }
      data = peekSpotlight(ref) ?? null;
      let current = true;
      loadSpotlight(ref)
        .then((value) => {
          if (current) data = value;
        })
        .catch(() => {
          if (current) failed = true;
        });
      return () => {
        current = false;
      };
    });
  });

  /// The image the tint and the backdrop come from: the picture, or a collage's first cover.
  const art = $derived(artist.covers.length === 4 ? artist.covers[0] : (artist.picture ?? null));
  const backdrop = $derived(art ? coverUrl(art, 320) : "");

  // Its own palette only: the panel must not repaint the app-wide --dyn-* mood.
  $effect(() => {
    const artRef = artRefFromLegacy(art);
    const theme = appearance.resolvedTheme;
    if (!artRef) {
      tint = null;
      return;
    }
    let current = true;
    void api
      .analyzeCover(artRef, theme)
      .then((palette) => {
        if (!current) return;
        tint =
          typeof palette?.primary === "string"
            ? { primary: palette.primary, secondary: palette.secondary, tertiary: palette.tertiary }
            : null;
      })
      .catch(() => {
        if (current) tint = null;
      });
    return () => {
      current = false;
    };
  });

  const scrim = $derived(
    heroScrim(tint ? [tint.primary, tint.secondary, tint.tertiary] : null, appearance.resolvedTheme),
  );
  const style = $derived(
    (tint ? `--hero-primary:${tint.primary};--hero-secondary:${tint.secondary};--hero-tertiary:${tint.tertiary};` : "") +
      `--scrim:${scrim.toFixed(3)}`,
  );

  const shownTracks = $derived(data ? data.tracks.slice(0, SPOT_TRACKS) : []);
  /// Play needs something to play: TIDAL's top tracks, or a Local artist's tracks.
  const playable = $derived(
    data !== null && (data.tracksKind === "top" ? data.tracks.length > 0 : (data.counts?.tracks ?? 0) > 0),
  );

  function play(shuffle: boolean, track?: number) {
    const ref = artist.ref;
    if (ref === null || data === null) return;
    void playSpotlight({ ref, name: artist.name }, data, toasts, { shuffle, track });
  }

  function albumLine(album: SpotAlbum): string {
    if (album.tracks === null) return album.year === null ? "" : String(album.year);
    return album.year === null
      ? t("common.trackCount", { count: album.tracks })
      : t("artists.albumLine", { year: String(album.year), count: album.tracks });
  }
</script>

<section class="spot pane" {style} aria-label={artist.name}>
  <div class="tint" aria-hidden="true"></div>
  {#if backdrop}
    <div class="photo" style:background-image="url({backdrop})" aria-hidden="true"></div>
  {/if}
  <div class="scrim" aria-hidden="true"></div>
  <div class="body">
    <div class="top">
      <span class="face"><ArtistPortrait picture={artist.picture} covers={artist.covers} name={artist.name} /></span>
      <div class="who">
        <span class="kicker">{artist.sub ?? t("card.artist")}</span>
        <h3>{artist.name}</h3>
        {#if data?.counts}
          <p class="facts tnum">{t("artists.facts", { albums: data.counts.albums, tracks: data.counts.tracks })}</p>
        {/if}
        {#if artist.ref !== null}
          <div class="acts">
            <button class="btn-play" onclick={() => play(false)} disabled={!playable}>
              <Icon name="play" size={18} />
              {t("menu.play")}
            </button>
            <button class="btn-shuffle" onclick={() => play(true)} disabled={!playable}>
              <Icon name="shuffle" size={18} />
              {t("menu.shuffle")}
            </button>
            {#if onOpen}
              <button class="btn-open" onclick={onOpen} aria-label={t("artists.openArtist", { name: artist.name })}>
                {t("menu.open")}
                <Icon name="chevron-right" size={16} />
              </button>
            {/if}
          </div>
        {/if}
      </div>
    </div>
    {#if artist.ref !== null && data === null && !failed}
      <div class="waiting" aria-hidden="true">
        <span></span><span></span><span></span><span></span>
      </div>
    {/if}
    {#if data && data.albums.length > 0}
      <h4>{t("route.albums")}</h4>
      <ul class="albums" role="list">
        {#each data.albums as album (album.key)}
          <li>
            <button class="album" onclick={() => onOpenRoute(album.route)} title={album.title}>
              <span class="art"><Cover uuid={album.art} size={160} radius={6} alt="" /></span>
              <span class="al-text">
                <b>{album.title}</b>
                <span class="tnum">{albumLine(album)}</span>
              </span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    {#if data && shownTracks.length > 0}
      <h4>{data.tracksKind === "top" ? t("artist.topTracks") : t("artists.mostPlayed")}</h4>
      <ol class="tracks">
        {#each shownTracks as row, i (row.track)}
          <li>
            <button class="track" onclick={() => play(false, i)} title={row.title}>
              <span class="no tnum">{i + 1}</span>
              <b>{row.title}</b>
              <span class="album-name">{row.album ?? ""}</span>
              <span class="end tnum">
                {data.tracksKind === "played" ? t("stats.plays", { count: data.plays[i] ?? 0 }) : formatDuration(row.duration_secs)}
              </span>
            </button>
          </li>
        {/each}
      </ol>
    {/if}
  </div>
</section>

<style>
  /* The artist page hero's colouring, at panel size: the palette tint (Dynamic
     colour), the blurred photo (backdrop art) and the scrim that keeps text legible. */
  .spot {
    --hero-primary: var(--surface-2);
    --hero-secondary: var(--surface-3);
    --hero-tertiary: var(--surface-1);
    container-type: inline-size;
    position: relative;
    isolation: isolate;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-sheet);
    background: linear-gradient(135deg, var(--surface-2), var(--surface-3) 55%, var(--surface-1));
  }
  .tint {
    position: absolute;
    inset: 0;
    z-index: -3;
    background: linear-gradient(135deg, var(--hero-primary), var(--hero-secondary) 55%, var(--hero-tertiary));
    opacity: var(--flag-dynamic-color);
    transition: opacity var(--dur-view) var(--ease-enter);
  }
  .photo {
    position: absolute;
    inset: -12%;
    z-index: -2;
    background-size: cover;
    background-position: center 30%;
    filter: blur(48px) saturate(1.2);
    transform: scale(1.1);
    opacity: calc(0.45 * var(--flag-backdrop-art));
  }
  .scrim {
    --s: max(0.3, calc(var(--scrim, 0.6) * var(--flag-dynamic-color)));
    position: absolute;
    inset: 0;
    z-index: -1;
    background: linear-gradient(
      180deg,
      color-mix(in oklab, var(--bg) calc(var(--s) * 20%), transparent),
      color-mix(in oklab, var(--bg) calc(var(--s) * 55%), transparent) 45%,
      color-mix(in oklab, var(--bg) calc(var(--s) * 72%), transparent)
    );
  }
  .body {
    padding: 24px 24px 20px;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 22px;
  }
  .face {
    flex: none;
    width: 140px;
    border-radius: 50%;
    box-shadow: 0 0 0 1px var(--line), var(--shadow-cover);
  }
  .who {
    min-width: 0;
  }
  .kicker {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  h3 {
    margin: 4px 0;
    font-family: var(--font-display);
    font-size: 34px;
    font-weight: var(--display-weight);
    line-height: 1.08;
    letter-spacing: -0.02em;
    overflow-wrap: anywhere;
  }
  .facts {
    margin: 0;
    font-size: 13px;
    color: var(--text-muted);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 14px;
  }
  .acts button {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 34px;
    padding: 0 14px;
    border-radius: 999px;
    font-size: 13px;
    font-weight: 650;
  }
  .btn-play {
    color: var(--on-accent);
    background: var(--accent);
  }
  .btn-play :global(svg) {
    fill: currentColor;
  }
  .btn-shuffle {
    background: color-mix(in srgb, var(--text) 10%, transparent);
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .btn-open {
    color: var(--text-muted);
  }
  .btn-open:hover {
    color: var(--text);
  }
  .acts button:disabled {
    opacity: 0.45;
  }
  .acts button:focus-visible,
  .album:focus-visible,
  .track:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  h4 {
    margin: 22px 0 10px;
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  /* Two albums across, uncropped: the covers a collage cut into quarters. */
  .albums {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px 16px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  @container (max-width: 420px) {
    .albums {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .album {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-width: 0;
    padding: 4px;
    border-radius: 10px;
    text-align: left;
    color: inherit;
  }
  .album:hover,
  .track:hover {
    background: color-mix(in srgb, var(--text) 7%, transparent);
  }
  .art {
    flex: none;
    width: 60px;
    border-radius: 6px;
    box-shadow: 0 0 0 1px var(--line), var(--shadow-cover);
  }
  .al-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .al-text b {
    overflow: hidden;
    font-size: 13.5px;
    font-weight: 650;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .al-text span {
    font-size: 12px;
    color: var(--text-muted);
  }
  .tracks {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .tracks li + li {
    border-top: 1px solid var(--line);
  }
  .track {
    display: grid;
    grid-template-columns: 18px minmax(0, 1.2fr) minmax(0, 1fr) auto;
    align-items: baseline;
    gap: 12px;
    width: 100%;
    padding: 7px 6px;
    border-radius: 8px;
    text-align: left;
    font-size: 13.5px;
    color: inherit;
  }
  .track b,
  .album-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .track b {
    font-weight: 600;
  }
  .no,
  .album-name,
  .end {
    color: var(--text-muted);
  }
  @container (max-width: 420px) {
    .track {
      grid-template-columns: 18px minmax(0, 1fr) auto;
    }
    .album-name {
      display: none;
    }
  }
  /* While the albums load: quiet placeholders where they will be. */
  .waiting {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px 16px;
    margin-top: 44px;
  }
  .waiting span {
    height: 68px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--text) 6%, transparent);
  }
  @media (forced-colors: active) {
    .btn-play {
      forced-color-adjust: none;
      outline: 1px solid ButtonText;
    }
  }
</style>
