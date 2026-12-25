<script lang="ts">
  import type { Snippet } from "svelte";
  import { api, type Artist, type ArtistProfile } from "../api";
  import { appearance } from "../appearance.svelte";
  import { isHttpUrl, isTidalLink, linkBrand, linkLabel } from "../artistLinks";
  import { artistArt, coverUrl } from "../artwork";
  import { artRefFromLegacy, type ArtistRef, type ArtRef } from "../refs";
  import { playArtistOpen, takeArtistOpen } from "../artistOpen";
  import { formatCount } from "../format";
  import { heroScrim } from "../heroScrim";
  import BioText from "./BioText.svelte";
  import BrandIcon from "./BrandIcon.svelte";
  import Cover from "./Cover.svelte";
  import DetailAction from "./DetailAction.svelte";
  import FavoriteHeart, { toggledFx, type HeartFx } from "./FavoriteHeart.svelte";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";
  import { t, tSplit } from "../i18n.svelte";

  /// TIDAL's artist page head, and a Local artist's (with no profile: no bio, links or fans).
  let {
    artist,
    opens,
    profile,
    kicker,
    stats,
    disabled = false,
    favorite,
    onPlay,
    onShuffle,
    onOpenLink,
    onOpenArtist,
    actions,
    covers = [],
  }: {
    /// The name and the picture (a TIDAL uuid or any `ArtRef`, a Local picture included).
    artist: Pick<Artist, "name" | "picture" | "cover_fallback">;
    /// The page's artist: opened from the Artists page's panel, the header grows out of
    /// it (`lib/artistOpen.ts`).
    opens?: ArtistRef;
    /// Four album covers for a Local artist with no picture: the portrait is then their
    /// 2×2 collage, as on the artist grid (T6). The backdrop and tint keep the first.
    covers?: readonly ArtRef[];
    profile: ArtistProfile | null;
    /// The line over the name; "Your profile" on the account's own artist.
    kicker?: string;
    /// The line beside the name where TIDAL's fan and listener counts go ("2 albums");
    /// the counts win.
    stats?: string;
    disabled?: boolean;
    favorite?: { active: boolean; onToggle: () => void };
    onPlay: () => void;
    onShuffle: () => void;
    onOpenLink: (url: string) => void;
    onOpenArtist?: (id: number) => void;
    actions?: Snippet;
  } = $props();

  /// The Favorite button's last toggle (FavoriteHeart pops or breaks it).
  let heartFx = $state<HeartFx | null>(null);

  // svelte-ignore state_referenced_locally
  const opening = takeArtistOpen(opens);
  let heroEl = $state<HTMLElement | null>(null);
  $effect(() => {
    if (!opening || !heroEl) return;
    const hero = heroEl;
    // Before the first paint, but after the page has put its scroll at the top.
    const frame = requestAnimationFrame(() => playArtistOpen(opening, hero));
    return () => {
      cancelAnimationFrame(frame);
      opening.ghost.remove();
    };
  });

  /// The panel's colours to start with, so the header does not change colour as it grows.
  let tint = $state<{ primary: string; secondary: string; tertiary: string } | null>(opening?.tint ?? null);
  let bioModal = $state(false);
  let linksModal = $state(false);

  function linkHost(url: string): string {
    try {
      return new URL(url).hostname.replace(/^www\./, "");
    } catch {
      return url;
    }
  }
  let canExpand = $state(false);
  let bioEl = $state<HTMLParagraphElement | null>(null);

  const fans = $derived(profile?.numberOfFollowers ?? null);
  /// TIDAL's listeners, from its web artist page (best-effort, so often
  /// absent). Hidden at 0, as TIDAL's own header does.
  const listeners = $derived(profile?.listeners || null);
  const bioSegments = $derived(profile?.bioSegments ?? []);
  const links = $derived(
    (profile?.externalLinks ?? []).filter((link) => isHttpUrl(link.url) && !isTidalLink(link.url)),
  );
  const art = $derived(artistArt(artist));
  const backdrop = $derived(art.uuid ? coverUrl(art.uuid, art.size) : "");
  const scrim = $derived(
    heroScrim(tint ? [tint.primary, tint.secondary, tint.tertiary] : null, appearance.resolvedTheme),
  );
  const heroStyle = $derived(
    (tint
      ? `--hero-primary:${tint.primary};--hero-secondary:${tint.secondary};--hero-tertiary:${tint.tertiary};`
      : "") + `--scrim:${scrim.toFixed(3)}`,
  );

  // Local palette only: the hero must not repaint the app-wide --dyn-* mood.
  $effect(() => {
    const uuid = art.uuid;
    const artRef = artRefFromLegacy(uuid);
    const theme = appearance.resolvedTheme;
    if (!artRef) {
      tint = null;
      return;
    }
    let current = true;
    void api
      .analyzeCover(artRef, theme)
      .then((palette) => {
        if (current) {
          tint = {
            primary: palette.primary,
            secondary: palette.secondary,
            tertiary: palette.tertiary,
          };
        }
      })
      .catch(() => {
        if (current) tint = null;
      });
    return () => {
      current = false;
    };
  });

  // The clamp hides text without any visual affordance; measure the real
  // overflow instead of guessing from a character count.
  $effect(() => {
    const node = bioEl;
    if (!node) {
      canExpand = false;
      return;
    }
    const measure = () => {
      canExpand = node.scrollHeight > node.clientHeight + 1;
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  });
</script>

<!-- One count line: the translated sentence with its number in the accent
     colour (the same colour as Play, from what is playing). -->
{#snippet count(key: "artist.fans" | "artist.listeners", n: number)}
  {@const [before, after] = tSplit(key, "number", { count: n })}
  <p class="stats tnum">{before}<span class="count">{formatCount(n)}</span>{after}</p>
{/snippet}

<header class="artist-hero pane" style={heroStyle} bind:this={heroEl}>
  <div class="tint" aria-hidden="true"></div>
  {#if backdrop}
    <div class="photo" style="background-image:url({backdrop})" aria-hidden="true"></div>
  {/if}
  <div class="scrim" aria-hidden="true"></div>
  <div class="content">
    {#if covers.length === 4}
      <span class="portrait collage" data-open-part="face" role="img" aria-label={artist.name}>
        {#each covers as cover, n (n)}<Cover uuid={cover} size={320} radius={0} alt="" />{/each}
      </span>
    {:else}
      <span class="portrait" data-open-part="face">
        <Cover uuid={art.uuid} size={art.size} radius={999} alt={artist.name} />
      </span>
    {/if}
    <div class="meta">
      <span class="kicker" data-open-part="kicker">{kicker ?? t("card.artist")}</span>
      <div class="name-row">
        <h2 data-open-part="name">{artist.name}</h2>
        {#if fans !== null || listeners !== null}
          <!-- Fans on top (always loaded with the profile), listeners under
               them, so a failed listeners read only drops the second line. -->
          <div class="counts" data-open-late>
            {#if fans !== null}
              {@render count("artist.fans", fans)}
            {/if}
            {#if listeners !== null}
              {@render count("artist.listeners", listeners)}
            {/if}
          </div>
        {:else if stats}
          <p class="stats tnum" data-open-late>{stats}</p>
        {/if}
      </div>
      {#if bioSegments.some((segment) => segment.text.trim() !== "")}
        <p class="bio" data-open-late bind:this={bioEl}><BioText segments={bioSegments} onArtist={onOpenArtist} /></p>
        <!-- Always laid out; the measurement only toggles visibility. The
             overflow is measured a frame after a width change, so letting it
             add or remove the button would change the hero's height late and
             jump everything below (AR-9: width-driven layout must be CSS). -->
        <button
          class="more"
          class:unneeded={!canExpand}
          data-open-late
          aria-haspopup="dialog"
          onclick={() => (bioModal = true)}
        >
          {t("artist.readMore")}
        </button>
      {/if}
      <!-- One bottom row: transport and Favorite, with the secondary actions
           (Links last) pushed to the far edge. It wraps in CSS only (AR-9). -->
      <div class="controls">
        <div class="transport">
          <button class="btn-play" data-open-part="play" onclick={onPlay} {disabled}>
            <Icon name="play" size={22} /> {t("menu.play")}
          </button>
          <button class="btn-shuffle" data-open-part="shuffle" onclick={onShuffle} {disabled}>
            <Icon name="shuffle" size={22} /> {t("menu.shuffle")}
          </button>
          {#if favorite}
            <button
              class="btn-favorite"
              class:on={favorite.active}
              data-open-late
              aria-pressed={favorite.active}
              aria-label={favorite.active ? t("artist.unfavorite") : t("artist.favorite")}
              title={favorite.active ? t("artist.unfavorite") : t("artist.favorite")}
              onclick={() => {
                heartFx = toggledFx(heartFx, favorite.active);
                favorite.onToggle();
              }}
            >
              <FavoriteHeart size={22} fx={heartFx} />
            </button>
          {/if}
        </div>
        {#if actions || links.length > 0}
          <div class="actions" data-open-late>
            {@render actions?.()}
            {#if links.length > 0}
              <DetailAction
                icon="link"
                label={t("artist.links")}
                title={t("artist.linksHint")}
                onclick={() => (linksModal = true)}
              />
            {/if}
          </div>
        {/if}
      </div>
    </div>
  </div>
  {#if linksModal && links.length > 0}
    <Modal title={t("artist.elsewhere", { name: artist.name })} onclose={() => (linksModal = false)}>
      <ul class="links">
        {#each links as link (link.url)}
          {@const brand = linkBrand(link.site, link.url)}
          <li>
            <button
              class="link"
              title={link.url}
              onclick={() => {
                linksModal = false;
                onOpenLink(link.url);
              }}
            >
              <span class="logo">
                {#if brand}
                  <BrandIcon {brand} size={18} />
                {:else}
                  <Icon name="globe" size={18} />
                {/if}
              </span>
              <span class="link-text">
                <span class="link-label">{linkLabel(link.site, link.url)}</span>
                <span class="link-host">{linkHost(link.url)}</span>
              </span>
              <Icon name="external-link" size={14} />
            </button>
          </li>
        {/each}
      </ul>
    </Modal>
  {/if}
  {#if bioModal && bioSegments.length > 0}
    <Modal title={t("artist.about", { name: artist.name })} onclose={() => (bioModal = false)}>
      <div class="bio-full">
        <BioText
          segments={bioSegments}
          onArtist={(artistId) => {
            bioModal = false;
            onOpenArtist?.(artistId);
          }}
        />
      </div>
    </Modal>
  {/if}
</header>

<style>
  .artist-hero {
    --hero-primary: var(--surface-2);
    --hero-secondary: var(--surface-3);
    --hero-tertiary: var(--surface-1);
    position: relative;
    overflow: hidden;
    margin-bottom: 32px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sheet);
    background: linear-gradient(135deg, var(--surface-2), var(--surface-3) 55%, var(--surface-1));
  }
  /* Palette tint follows the dynamic-color flag: instrument resolves it to 0. */
  .tint {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      135deg,
      var(--hero-primary),
      var(--hero-secondary) 55%,
      var(--hero-tertiary)
    );
    opacity: calc(var(--flag-dynamic-color) * var(--hero-tint-alpha));
  }
  .photo {
    position: absolute;
    inset: -12%;
    background-size: cover;
    background-position: center 30%;
    filter: blur(60px) saturate(calc(var(--backdrop-saturate) + 0.05));
    transform: scale(1.1);
    opacity: calc(var(--hero-photo-alpha) * var(--flag-backdrop-art));
  }
  /* The palette roles are tuned as *text* colours against the room (light in
     the dark theme), so painted as a background they can be as light as the
     hero's own text. The scrim pulls toward the room colour — darker in the
     dark theme, paper-lighter in the light one — light at the top, where the
     big name only needs 3:1, and deepest at the bottom behind the small bio
     and links. `--scrim` (lib/heroScrim.ts) scales it by how pale the palette
     is; with dynamic colour off the tint is not painted, so only the floor
     (for the blurred photo) remains. */
  .scrim {
    --s: max(0.3, calc(var(--scrim, 0.6) * var(--flag-dynamic-color)));
    position: absolute;
    inset: 0;
    background: linear-gradient(
      180deg,
      color-mix(in oklab, var(--bg) calc(var(--s) * 20%), transparent),
      color-mix(in oklab, var(--bg) calc(var(--s) * 50%), transparent) 45%,
      color-mix(in oklab, var(--bg) calc(var(--s) * 66%), transparent)
    );
  }
  .content {
    position: relative;
    display: flex;
    align-items: center;
    gap: 32px;
    padding: 36px 32px;
  }
  .portrait {
    flex: 0 0 auto;
    width: 260px;
  }
  /* Four covers, two by two, in the portrait's circle (the artist grid's collage). */
  .portrait.collage {
    display: grid;
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
    aspect-ratio: 1;
    overflow: hidden;
    border-radius: 50%;
    background: var(--surface-3);
  }
  .portrait.collage :global(.cover),
  .portrait.collage :global(img) {
    width: 100%;
    height: 100%;
    min-width: 0;
    min-height: 0;
    object-fit: cover;
  }
  .meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .kicker {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.16em;
    text-transform: uppercase;
    /* Small type on the lightest band of the scrim: stronger than muted. */
    color: color-mix(in oklab, var(--text) 82%, transparent);
  }
  /* The counts' bottom line sits on the name's baseline, so the two-line
     stack stays within the name's height (first baseline where `last
     baseline` is unsupported). */
  .name-row {
    display: flex;
    align-items: baseline;
    align-items: last baseline;
    gap: 16px;
    flex-wrap: wrap;
  }
  .counts {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .count {
    color: var(--accent);
  }
  h2 {
    margin: 0;
    font-size: clamp(38px, 4.4vw, 58px);
    line-height: 1.05;
  }
  .stats {
    margin: 0;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: color-mix(in oklab, var(--text) 82%, transparent);
  }
  .controls {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px 16px;
    margin-top: 8px;
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  /* Raised keys (DESIGN §2.19; 2026-12-18, owner): Play on the accent; Shuffle
     and the heart on the key's fill over a dark glass (the hero's artwork can be
     bright), all with `--shadow-raised`. Pressed, a key goes 1px down and its
     light goes flat. */
  .transport > button {
    --key-glass: color-mix(in srgb, var(--surface-float) 70%, transparent);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    height: 52px;
    padding: 0 30px;
    border: 1px solid transparent;
    border-radius: var(--radius-control);
    box-shadow: var(--shadow-raised);
    font-size: 16px;
    font-weight: 600;
    transition:
      background var(--dur-micro) var(--ease-enter),
      box-shadow var(--dur-micro) var(--ease-enter),
      color var(--dur-micro) var(--ease-enter),
      transform var(--dur-micro) var(--ease-enter);
  }
  .transport > button:active:not(:disabled) {
    transform: translateY(1px);
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .btn-play {
    background: var(--accent);
    color: var(--on-accent);
  }
  .btn-play:hover:not(:disabled) {
    filter: brightness(1.08);
  }
  .btn-play :global(svg) {
    fill: currentColor;
  }
  .btn-shuffle {
    background: linear-gradient(var(--surface-key), var(--surface-key)), var(--key-glass);
    color: var(--text-muted);
  }
  .btn-shuffle:hover:not(:disabled) {
    color: var(--text);
    background: linear-gradient(var(--surface-2), var(--surface-2)), linear-gradient(var(--surface-key), var(--surface-key)), var(--key-glass);
  }
  .transport > button:disabled {
    opacity: 0.5;
  }
  .transport > .btn-favorite {
    width: 52px;
    padding: 0;
    border-radius: 999px;
    background: linear-gradient(var(--surface-key), var(--surface-key)), var(--key-glass);
    color: var(--text-muted);
  }
  /* The heart's beat, pop and break are FavoriteHeart's; hovering takes the
     accent, as everywhere a heart is. */
  .btn-favorite:hover {
    color: var(--accent);
    background: linear-gradient(var(--surface-2), var(--surface-2)), linear-gradient(var(--surface-key), var(--surface-key)), var(--key-glass);
  }
  .btn-favorite.on {
    color: var(--accent);
  }
  .btn-favorite.on :global(svg) {
    fill: currentColor;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: auto;
  }
  .bio {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    margin: 4px 0 0;
    max-width: 72ch;
    color: var(--text-muted);
    white-space: pre-line;
  }
  /* Modal reading layout: segments carry raw newlines, so pre-line keeps
     paragraph breaks while the roomier type does the rest. */
  .bio-full {
    max-width: 62ch;
    font-size: 16px;
    line-height: 1.7;
    color: var(--text);
    white-space: pre-line;
  }
  .more {
    align-self: flex-start;
    font-size: 13px;
    font-weight: 600;
    color: var(--text-muted);
  }
  .more:hover {
    color: var(--text);
  }
  /* Keeps its space; hidden from pointer, Tab and screen readers. */
  .more.unneeded {
    visibility: hidden;
  }
  .links {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: min(360px, 80vw);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .link {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 8px 10px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    text-align: left;
  }
  .link:hover {
    color: var(--text);
    background: var(--surface-2);
  }
  .logo {
    display: grid;
    place-items: center;
    flex: 0 0 auto;
    width: 34px;
    height: 34px;
    border-radius: 999px;
    background: var(--surface-3);
    color: var(--text);
  }
  .link-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .link-label {
    color: var(--text);
    font-weight: 600;
  }
  .link-host {
    overflow: hidden;
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
