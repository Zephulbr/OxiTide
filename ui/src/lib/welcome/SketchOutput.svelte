<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { appearance } from "../appearance.svelte";
  import type { CastView } from "../cast.svelte";
  import { t, type MessageKey } from "../i18n.svelte";
  import { QUALITY_TIERS } from "../quality";
  import CastStrip from "../components/CastStrip.svelte";
  import Icon, { type IconName } from "../components/Icon.svelte";
  import { createCues } from "./cues";
  import type { SketchProps, Target } from "./features";
  import WelcomeArt from "./WelcomeArt.svelte";

  /// The player bar and its output menu, for "TIDAL Connect", at their real place. The page opens with
  /// the menu already open. Only the menu's Connect part is lit: the streaming qualities wait where
  /// they are, dimmed as the sidebar's other rows are while arranging.
  let { cue, onstep, onpoint }: SketchProps = $props();

  const SPEAKERS: readonly MessageKey[] = ["welcome.sample.speaker1", "welcome.sample.speaker2"];
  const TRANSPORT: readonly IconName[] = ["shuffle", "skip-back", "pause", "skip-forward", "repeat"];

  let root = $state<HTMLElement | null>(null);
  let menuOpen = $state(true);
  /// *Show Connect devices* is on.
  let listed = $state(false);
  let playingOn = $state<MessageKey | null>(null);

  const casting = $derived<CastView | null>(
    playingOn === null ? null : { phase: "casting", device: { id: playingOn, name: t(playingOn) } },
  );

  const cues = createCues(() => appearance.reducedMotion);
  onDestroy(cues.clear);

  const part = (name: string, options: Omit<Target, "el"> = {}): Target => ({
    el: () => root?.querySelector(`[data-part=${name}]`),
    ...options,
  });
  /// The badge, past the open menu or straight down to it.
  const plate = () => part("plate", { arrival: menuOpen ? "around" : "above", radius: 20 });

  const ACTS: readonly { set: () => void; target: () => Target }[] = [
    { set: () => { setMenu(true); listed = false; playingOn = null; }, target: plate },
    { set: () => { setMenu(true); listed = false; playingOn = null; }, target: () => part("show") },
    { set: () => { setMenu(true); listed = true; playingOn = null; }, target: () => part("speaker") },
    { set: () => { setMenu(false); listed = true; playingOn = SPEAKERS[0]; }, target: () => part("chip", { arrival: "above", radius: 20 }) },
  ];

  /// The menu settles before the line is measured to it.
  const MENU_MS = 240;
  let menuSince = performance.now();
  function setMenu(open: boolean) {
    if (open && !menuOpen) menuSince = performance.now();
    menuOpen = open;
  }

  $effect(() => {
    const { step, act } = cue;
    untrack(() => {
      cues.clear();
      const now = ACTS[step];
      if (!now) return;
      const shown = menuOpen;
      if (act) now.set();
      if (menuOpen !== shown) onpoint(null);
      const wait = menuOpen ? Math.max(0, menuSince + MENU_MS - performance.now()) : 0;
      cues.after(wait, () => void tick().then(() => onpoint(now.target())));
    });
  });

  // Everything here works: the badge, the switch, the speakers and Stop.
  function toggleMenu() {
    setMenu(!menuOpen);
    if (menuOpen) onstep(listed ? 2 : 1);
    else {
      cues.clear();
      onpoint(null);
    }
  }
  function showSpeakers() {
    listed = true;
    onstep(2);
    void tick().then(() => root?.querySelector<HTMLElement>("[data-part=speaker]")?.focus());
  }
  function castTo(speaker: MessageKey) {
    playingOn = speaker;
    setMenu(false);
    onstep(3);
  }
  function stop() {
    playingOn = null;
    cues.clear();
    onpoint(null);
    root?.querySelector<HTMLElement>("[data-part=plate]")?.focus();
  }
</script>

<div class="output" bind:this={root} role="group" aria-label={t("welcome.practice")}>
  {#if menuOpen}
    <div class="menu">
      <div class="qualities" aria-hidden="true">
        <div class="section">{t("player.streamingQuality")}</div>
        {#each [...QUALITY_TIERS].reverse() as tier (tier.value)}
          <div class="item" class:selected={tier.value === "max"}>
            <span class="lead">{#if tier.value === "max"}<Icon name="check" size={16} />{/if}</span>
            <span class="text">{tier.label}<span class="detail">{tier.hint}</span></span>
          </div>
        {/each}
      </div>
      <div class="section ruled">{t("cast.section")}</div>
      {#if listed}
        {#each SPEAKERS as speaker, i (speaker)}
          <button class="item" data-part={i === 0 ? "speaker" : undefined} onclick={() => castTo(speaker)}>
            <Icon name="speaker" size={16} /><span class="text">{t(speaker)}</span>
          </button>
        {/each}
      {:else}
        <button class="item" data-part="show" onclick={showSpeakers}>
          <Icon name="cast" size={16} />
          <span class="text">{t("cast.turnOn")}<span class="detail">{t("cast.turnOnHint")}</span></span>
        </button>
      {/if}
      <div class="item last"><Icon name="settings" size={16} /><span class="text">{t("player.outputSettings")}</span></div>
    </div>
  {/if}

  <div class="bar">
    <div class="seek" aria-hidden="true"></div>
    <div class="zone" aria-hidden="true">
      <span class="cover"><WelcomeArt id="connect" /></span>
      <span class="track"><span class="title">Slack Water</span><span class="artist">Harbour Line</span></span>
    </div>
    <div class="zone center" aria-hidden="true">
      {#each TRANSPORT as icon (icon)}
        <span class="control" class:play={icon === "pause"}><Icon name={icon} size={18} /></span>
      {/each}
    </div>
    <div class="zone right">
      <div class="cast-slot">
        {#if casting}<span class="chip" data-part="chip"><CastStrip view={casting} short onstop={stop} /></span>{/if}
      </div>
      <button class="plate" class:open={menuOpen} class:casting={casting !== null} data-part="plate" aria-expanded={menuOpen} aria-label={t("player.streamingQuality")} onclick={toggleMenu}>
        <span class="tier">{#if casting}<Icon name="cast" size={14} />{/if}MAX</span>
        {#if !casting}<span class="seg"><Icon name="check" size={11} />BP</span>{/if}
        <span class="chev"><Icon name="chevron-up" size={12} /></span>
      </button>
      <span class="control" aria-hidden="true"><Icon name="minimize-2" size={18} /></span>
    </div>
  </div>
</div>

<style>
  .output {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .bar,
  .menu {
    pointer-events: auto;
  }
  /* The docked player bar (PlayerBar), its queue and volume left out so the cast's chip has the room. */
  .bar {
    position: absolute;
    inset: auto 0 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    gap: 12px;
    height: 80px;
    padding: 0 16px;
    background: var(--player-veil);
    animation: sketch-in-up 380ms var(--ease-enter) backwards;
  }
  @keyframes sketch-in-up {
    from {
      opacity: 0;
      transform: translateY(26px);
    }
  }
  .seek {
    position: absolute;
    inset: 0 0 auto;
    height: 3px;
    background: linear-gradient(90deg, var(--accent) 38%, color-mix(in srgb, var(--text) 16%, transparent) 0);
  }
  .zone {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  .zone.right {
    justify-content: flex-end;
  }
  .cover {
    flex: none;
    width: 60px;
    height: 60px;
    overflow: hidden;
    border-radius: 6px;
  }
  .track {
    display: flex;
    flex-direction: column;
    min-width: 0;
    line-height: 1.35;
  }
  .title,
  .artist {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title {
    font-size: 15px;
  }
  .artist {
    color: var(--text-muted);
    font-size: 12px;
  }
  .control {
    display: grid;
    flex: none;
    place-items: center;
    width: 30px;
    height: 30px;
    color: color-mix(in srgb, var(--text) 78%, transparent);
  }
  .control.play {
    width: 42px;
    height: 42px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--on-accent);
  }
  .control.play :global(svg) {
    fill: currentColor;
  }
  .cast-slot {
    container: cast / inline-size;
    display: flex;
    flex: 1;
    justify-content: center;
    min-width: 0;
  }
  .chip {
    display: inline-flex;
    min-width: 0;
  }
  .plate {
    display: inline-flex;
    flex: none;
    align-items: stretch;
    height: 30px;
    border: 1px solid var(--line);
    border-radius: 15px;
    background: var(--surface-1);
    color: var(--text);
    font-size: 11px;
    font-weight: 800;
    letter-spacing: 0.08em;
  }
  .plate:hover,
  .plate.open {
    border-color: color-mix(in srgb, var(--text) 18%, transparent);
    background: var(--surface-3);
  }
  .plate.casting {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 16%, var(--surface-1));
  }
  .plate > span {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0 9px;
  }
  .plate .seg {
    border-left: 1px solid var(--line);
  }
  .plate .chev {
    padding: 0 8px 0 0;
    opacity: 0.6;
  }
  .tier {
    color: var(--accent);
  }

  /* The shared context menu's sheet (ContextMenu), its right edge on the badge's. */
  .menu {
    --menu-fill: color-mix(in srgb, var(--accent) 7%, color-mix(in srgb, var(--bg) 94%, var(--text)));
    position: absolute;
    right: 58px;
    bottom: 63px;
    z-index: 1;
    width: 292px;
    padding: 6px;
    border: 1px solid transparent;
    border-radius: var(--radius-card);
    background:
      linear-gradient(var(--menu-fill), var(--menu-fill)) padding-box,
      var(--edge-lit) border-box;
    box-shadow: var(--shadow-glass);
    transform-origin: bottom right;
    animation: menu-in 240ms var(--ease-enter) backwards;
  }
  @keyframes menu-in {
    from {
      opacity: 0;
      transform: translateY(4px) scale(0.97);
    }
  }
  .qualities {
    opacity: 0.38;
  }
  .section {
    padding: 7px 10px 2px;
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
  .section.ruled {
    margin-top: 5px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 11px;
    width: 100%;
    padding: 6px 11px;
    border-radius: var(--radius-control);
    font-size: 14px;
    line-height: 1.3;
    text-align: left;
  }
  button.item:hover {
    background: var(--surface-2);
  }
  .item > :global(svg) {
    flex: none;
    color: var(--text-muted);
  }
  .item .lead {
    flex: none;
    width: 16px;
    height: 16px;
  }
  .item.selected {
    color: var(--accent);
    font-weight: 600;
  }
  .item .text {
    min-width: 0;
  }
  .detail {
    display: block;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 400;
  }
  .item.last {
    position: relative;
    margin-top: 7px;
  }
  .item.last::before {
    content: "";
    position: absolute;
    inset: -4px 6px auto;
    height: 1px;
    background: var(--line);
  }
  /* A short window: the dimmed qualities give their second lines up, so the menu stays under the stack. */
  @container welcome (height < 640px) {
    .qualities .detail {
      display: none;
    }
  }
  /* Shorter than the smallest window (the app is zoomed in): the Connect part alone. */
  @container welcome (height < 480px) {
    .qualities {
      display: none;
    }
    .section.ruled {
      margin-top: 0;
      border-top: 0;
    }
  }
  /* A narrow one: the bar keeps the badge and the chip. */
  @container welcome (width < 820px) {
    .track,
    .zone.right > .control {
      display: none;
    }
    .menu {
      right: 16px;
      width: 272px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .bar,
    .menu {
      animation: none;
    }
  }
</style>
