<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { fade } from "svelte/transition";
  import { appearance } from "../appearance.svelte";
  import { dialogs } from "../dialogs.svelte";
  import { focusTrap } from "../focusTrap";
  import { t } from "../i18n.svelte";
  import { menu } from "../menu.svelte";
  import { isDragTarget } from "../titlebar";
  import Icon from "../components/Icon.svelte";
  import { createCues, type Cue } from "./cues";
  import { FEATURES, WAITING, type FeatureId, type SketchProps, type Target } from "./features";
  import { cornerWidth, places, pose, sleeveAt, stackWidth, type Spread } from "./stack";
  import SketchLocal from "./SketchLocal.svelte";
  import SketchMixes from "./SketchMixes.svelte";
  import SketchOutput from "./SketchOutput.svelte";
  import SketchSidebar from "./SketchSidebar.svelte";
  import WelcomeArt from "./WelcomeArt.svelte";
  import { wire, type Box, type Wire } from "./wire";

  /// "Welcome to OxiTide 2.0" (DESIGN §2.21): a panel over the dimmed app, once after the update and
  /// again from Settings. It starts as a stack of sleeves, one per feature; opening one shrinks the
  /// stack into the corner and shows that feature's part of the app where it sits in a window (the
  /// panel stands for one), with its steps beside it like lyrics. The panel is a sample of dark
  /// Atmosphere (`data-sample`, tokens.css), so it looks the same in every mode, Rack included.
  let {
    version,
    landings,
    onshown,
    onnotes,
    onclose,
  }: {
    /// "2.0", as the title says it.
    version: string;
    /// The features whose real place this shell has: the others show no "try it" button, and say where
    /// the part is instead.
    landings: readonly FeatureId[];
    onshown?: () => void;
    onnotes: () => void;
    /// Closed, going to a feature's place in the app or (null) nowhere.
    onclose: (landing: FeatureId | null) => void;
  } = $props();

  const COUNT = FEATURES.length;
  const WIDTH = stackWidth(COUNT, WAITING.length);
  /// The pointer rests this long on a sleeve before the room starts to take its colour, so a sweep
  /// across the stack starts one glide at most.
  const DWELL_MS = 280;
  /// The page's parts have arrived; the first step lights.
  const ARRIVE_MS = 430;
  /// The steps play one after another: the next one comes this long after the last was acted out,
  /// and no sooner than STEP_MS after it was lit.
  const READ_MS = 1500;
  const STEP_MS = 3200;
  /// The longest glide in a sketch, with a little to spare.
  const SETTLE_MS = 600;

  const title = $derived(t("updates.welcomeTitle", { version }));
  const reduced = $derived(appearance.reducedMotion);

  let root = $state<HTMLElement | null>(null);
  let stage = $state<HTMLElement | null>(null);
  let fan = $state<HTMLElement | null>(null);
  let corner = $state<HTMLElement | null>(null);

  // ---- The stack ----

  let openId = $state<FeatureId | null>(null);
  let front = $state(0);
  let spread = $state<Spread>(untrack(() => (reduced ? "rest" : "pile")));
  /// The deal takes its time; later moves are quicker.
  let dealing = $state(untrack(() => !reduced));
  /// The small sleeve pointed at. It lifts where it is; its record stays in, because the record says
  /// "this page is open" (owner, 2026-12-21).
  let lifted = $state(-1);
  let sleeves = $state<(HTMLButtonElement | null)[]>([]);
  let leaving = $state(false);

  const lefts = $derived(places(spread, front, COUNT, WAITING.length));
  const small = $derived(spread === "small");
  const feature = $derived(FEATURES.find((entry) => entry.id === openId) ?? null);
  const next = $derived(feature ? FEATURES[FEATURES.indexOf(feature) + 1] : undefined);
  /// Beside the small stack: the lifted sleeve's feature, else the next one.
  const goingTo = $derived(lifted >= 0 ? FEATURES[lifted] : null);

  const stackCues = createCues(() => false);

  onMount(() => {
    onshown?.();
    if (spread === "pile") {
      stackCues.after(220, () => {
        if (spread === "pile") spread = "rest";
      });
      stackCues.after(920, () => (dealing = false));
    }
  });

  function bringForward(index: number, open = true) {
    if (small) {
      lifted = index === front ? -1 : index;
      return;
    }
    if (index !== front) {
      front = index;
      follow(FEATURES[index].id, DWELL_MS);
    }
    spread = open ? "open" : "rest";
  }

  /// The pointer or the focus left: the last sleeve pointed at stays in front.
  const settle = () => bringForward(front, false);

  /// The feature under the pointer, -1 for none, the front one over a waiting sleeve.
  function under(event: MouseEvent): number {
    if (!fan) return -1;
    const box = fan.getBoundingClientRect();
    const seen = small ? lefts.slice(0, COUNT) : lefts;
    const index = sleeveAt(((event.clientX - box.left) / box.width) * WIDTH, seen, front);
    return index < COUNT ? index : front;
  }

  function onStackMove(event: PointerEvent) {
    const index = under(event);
    if (index < 0) settle();
    else bringForward(index);
  }

  function onSleeveClick(event: MouseEvent, index: number) {
    // A key press (no pointer position) means its own button; a click means what it points at.
    const at = event.detail === 0 ? index : under(event);
    if (at >= 0 && FEATURES[at].id !== openId) openFeature(FEATURES[at].id);
  }

  function onSleeveFocus(index: number) {
    if (sleeves[index]?.matches(":focus-visible")) bringForward(index);
  }

  function onSleeveBlur() {
    if (!fan?.matches(":hover")) settle();
  }

  // ---- The room: the colour follows the sleeve in front ----

  /// The app's backdrop fades one cover out while the next fades in. Here the new one fades in over
  /// the old, which goes once it is covered, so the room never darkens between two sleeves.
  let layers = $state.raw<readonly { id: number; art: FeatureId }[]>([{ id: 0, art: FEATURES[0].id }]);
  let mood = $state<FeatureId>(FEATURES[0].id);
  const tint = $derived(FEATURES.find((entry) => entry.id === mood)!.tint);
  let moodTimer: ReturnType<typeof setTimeout> | undefined;

  function follow(id: FeatureId, delay = 0) {
    clearTimeout(moodTimer);
    const set = () => {
      if (mood === id) return;
      mood = id;
      const layer = { id: layers[layers.length - 1].id + 1, art: id };
      layers = reduced ? [layer] : [...layers, layer];
    };
    if (delay === 0) set();
    else moodTimer = setTimeout(set, delay);
  }

  /// A pale sleeve would make a room too bright for the muted text on it.
  const roomOf = (id: FeatureId) => FEATURES.find((entry) => entry.id === id)!.room;

  function covered(id: number) {
    layers = layers.filter((layer) => layer.id >= id);
  }

  // ---- A feature's page ----

  let cue = $state.raw<Cue>({ step: -1, act: true });
  let lines = $state<(HTMLButtonElement | null)[]>([]);
  const pageCues = createCues(() => reduced);
  /// The steps go on by themselves, until the user clicks or presses a key (owner, 2026-12-22). Never
  /// with reduced motion.
  let playing = false;
  let stepSince = 0;

  function setStep(step: number, act = true) {
    pageCues.clear();
    stepSince = Date.now();
    cue = { step, act };
    void tick().then(() => reveal(lines[step], ".words", 16));
  }

  function onacted() {
    if (!playing || !feature || cue.step >= feature.steps.length - 1) return;
    const to = cue.step + 1;
    pageCues.after(Math.max(READ_MS, stepSince + STEP_MS - Date.now()), () => setStep(to));
  }

  /// The step being acted out plays to its end; the next one waits to be asked for.
  function stopPlaying() {
    if (!playing) return;
    playing = false;
    // Before the first step is lit, that one still comes.
    if (cue.step >= 0) pageCues.clear();
  }

  function openFeature(id: FeatureId) {
    const index = FEATURES.findIndex((entry) => entry.id === id);
    stackCues.clear();
    dealing = false;
    openId = id;
    front = index;
    spread = "small";
    lifted = -1;
    target = null;
    drawn = null;
    follow(id);
    setStep(-1);
    playing = !reduced;
    pageCues.after(ARRIVE_MS, () => setStep(0));
    void tick().then(() => {
      park();
      lines[0]?.focus({ preventScroll: true });
    });
  }

  function goHome() {
    playing = false;
    pageCues.clear();
    openId = null;
    spread = "rest";
    lifted = -1;
    target = null;
    drawn = null;
    void tick().then(() => {
      park();
      sleeves[front]?.focus({ preventScroll: true });
    });
  }

  function step(by: number) {
    if (!feature) return;
    const from = Math.max(0, cue.step);
    const to = Math.max(0, Math.min(feature.steps.length - 1, from + by));
    setStep(to);
    lines[to]?.focus({ preventScroll: true });
  }

  /// Small stack: how the fan gets from its own place to the corner. Measured, not laid out, so the
  /// way there is one transform.
  let parked = $state("none");
  function park() {
    if (openId === null || !stage || !fan || !corner || !root || fan.offsetHeight === 0) {
      parked = "none";
      return;
    }
    const from = stage.getBoundingClientRect();
    const to = corner.getBoundingClientRect();
    const scale = to.height / fan.offsetHeight;
    parked = `translate(${to.left - from.left - fan.offsetLeft}px, ${to.top - from.top - fan.offsetTop}px) scale(${scale})`;
  }

  // ---- The line from the lit step to its part ----

  let target: Target | null = null;
  /// `fresh` draws itself in; the same line (`id`) then only follows its two ends.
  let drawn = $state.raw<{ id: number; wire: Wire; ring: Box; radius: number; fresh: boolean } | null>(null);
  let drawnId = 0;
  let sketch = $state<HTMLElement | null>(null);

  /// In sight inside the list it scrolls in: the sidebar, or the steps in a short window.
  function inSight(el: Element, scroller: string): boolean {
    const list = el.closest(scroller);
    if (!list) return true;
    const box = el.getBoundingClientRect();
    const frame = list.getBoundingClientRect();
    const middle = (box.top + box.bottom) / 2;
    return middle > frame.top && middle < frame.bottom;
  }

  /// Scrolls that list, and nothing else, until `el` shows, clear of its bottom by `below`.
  function reveal(el: Element | null | undefined, scroller: string, below: number) {
    const list = el?.closest(scroller);
    if (!el || !list) return;
    const box = el.getBoundingClientRect();
    const frame = list.getBoundingClientRect();
    if (box.top < frame.top) list.scrollTop -= frame.top - box.top + 8;
    else if (box.bottom > frame.bottom - below) list.scrollTop += box.bottom - frame.bottom + below;
  }

  /// Where `rect` is in the panel, inside its border.
  function boxOf(rect: DOMRect): Box {
    const frame = root!.getBoundingClientRect();
    return { x: rect.left - frame.left - root!.clientLeft, y: rect.top - frame.top - root!.clientTop, w: rect.width, h: rect.height };
  }

  /// The line as things stand now; null while either end is missing or scrolled out of sight.
  function trace() {
    const part = target?.el();
    const text = lines[cue.step]?.querySelector("span");
    if (!root || !target || !part || !text) return null;
    if (!inSight(part, ".scroll") || !inSight(text, ".words")) return null;
    const rects = [...text.getClientRects()].map(boxOf);
    if (rects.length === 0) return null;
    const inner = boxOf(part.getBoundingClientRect());
    const pad = inner.h > 30 && inner.w > 60 ? 2 : 3;
    const ring = { x: inner.x - pad, y: inner.y - pad, w: inner.w + 2 * pad, h: inner.h + 2 * pad };
    const texts = lines.filter((line) => line !== null).map((line) => boxOf(line.querySelector("span")!.getBoundingClientRect()));
    return {
      ring,
      radius: target.radius ?? 10,
      wire: wire({
        target: ring,
        first: rects[0],
        last: rects[rects.length - 1],
        clear: Math.max(...texts.map((box) => box.x + box.w)) + 14,
        menuLeft: root.querySelector<HTMLElement>(".menu")?.offsetLeft,
        arrival: target.arrival,
      }),
    };
  }

  function draw(fresh: boolean) {
    if (fresh) drawnId += 1;
    const now = trace();
    if (now === null) {
      drawn = null;
      return;
    }
    // A line that is drawing itself goes on doing so while it follows; one that was out of sight is
    // simply there again.
    const next = { ...now, id: drawnId, fresh: fresh || (drawn?.fresh ?? false) };
    if (!fresh && JSON.stringify(next) === JSON.stringify(drawn)) return;
    drawn = next;
  }

  /// Both ends can move under the line: a row glides or is dragged, a list scrolls, a part comes in.
  /// It is measured every frame from the last such change until things have settled, then not at all.
  let watchUntil = 0;
  let frame = 0;
  function watch(ms = SETTLE_MS) {
    watchUntil = Math.max(watchUntil, performance.now() + ms);
    if (frame === 0) frame = requestAnimationFrame(look);
  }
  function look() {
    frame = 0;
    if (target !== null) draw(false);
    if (performance.now() < watchUntil) frame = requestAnimationFrame(look);
  }

  const sketchProps: Omit<SketchProps, "cue"> = {
    onstep: (to) => setStep(to, false),
    onpoint: (to) => {
      const part = to?.el();
      const same = drawn !== null && target?.el() === part;
      target = to;
      // The sidebar's last rows fade out over 60px.
      reveal(part, ".scroll", 64);
      draw(!same);
      watch();
    },
    onacted,
  };

  $effect(() => {
    if (!root) return;
    const observer = new ResizeObserver(() => {
      park();
      watch();
    });
    observer.observe(root);
    return () => observer.disconnect();
  });
  $effect(() => {
    if (!sketch) return;
    const observer = new MutationObserver(() => watch());
    observer.observe(sketch, { subtree: true, childList: true, characterData: true, attributeFilter: ["class", "style"] });
    return () => observer.disconnect();
  });

  // ---- Closing, and the window around it ----

  // Not while it fades out: the app behind is live again, and a landing may open its menu.
  $effect(() => {
    if (!leaving) return dialogs.register();
  });

  /// It opens by itself, so no button starts out ringed; the first Tab reaches Show me around. Focus
  /// goes back to where it was, unless the app takes it to the feature's place.
  const trap = { restore: true, initial: "self" as const };

  function onPointerDown() {
    stopPlaying();
    // Focus moved by script keeps showing its ring if the last one did, and the dialog's own does (it
    // opened by itself). Someone who points gets it back without one.
    if (document.activeElement === root) root?.blur();
  }

  /// A press beside the panel closes it, as with the app's other dialogs. One on the title bar's band
  /// moves the window.
  function onVeilDown(event: MouseEvent) {
    if (event.target !== event.currentTarget || event.button !== 0 || isDragTarget(event.target, event.clientY)) return;
    close(null);
  }

  /// The mouse's Back means this screen's, not the app's behind it.
  function onSideButton(event: MouseEvent) {
    if (leaving || dialogs.count > 1 || (event.button !== 3 && event.button !== 4)) return;
    event.preventDefault();
    event.stopPropagation();
    // One press can come as mousedown and auxclick: the second finds the start and does nothing.
    if (event.button === 3 && feature) goHome();
  }

  function close(landing: FeatureId | null) {
    if (leaving) return;
    leaving = true;
    trap.restore = landing === null;
    pageCues.clear();
    onclose(landing);
  }

  function onKeydown(event: KeyboardEvent) {
    // A dialog over this one (the release notes) or a control in a sketch has it first.
    if (leaving || dialogs.count > 1) return;
    if (!["Shift", "Control", "Alt", "Meta"].includes(event.key)) stopPlaying();
    if (event.defaultPrevented || menu.open !== null) return;
    if (event.altKey && !event.ctrlKey && !event.metaKey && (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
      // The app's Back and Forward.
      event.preventDefault();
      if (event.key === "ArrowLeft" && feature) goHome();
      return;
    }
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === "Escape") {
      event.preventDefault();
      if (feature) goHome();
      else close(null);
      return;
    }
    const across = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    const down = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (across === 0 && down === 0) return;
    if (!feature) {
      if (across === 0) return;
      event.preventDefault();
      const at = sleeves.indexOf(document.activeElement as HTMLButtonElement);
      const to = at < 0 ? front : Math.max(0, Math.min(COUNT - 1, at + across));
      sleeves[to]?.focus({ preventScroll: true });
      bringForward(to);
      return;
    }
    event.preventDefault();
    if (down !== 0) step(down);
    else {
      const to = FEATURES[FEATURES.indexOf(feature) + across];
      if (to) openFeature(to.id);
      else if (across < 0) goHome();
    }
  }

  onDestroy(() => {
    stackCues.clear();
    pageCues.clear();
    clearTimeout(moodTimer);
    cancelAnimationFrame(frame);
  });
</script>

<!-- Before the app's own listener, which would seek on the arrows. Keys inside reach the dialog first, so a
     control in a sketch keeps the ones it uses. -->
<svelte:window
  onkeydowncapture={(event) => {
    if (!(event.target instanceof Node) || !root?.contains(event.target)) onKeydown(event);
  }}
  onmousedowncapture={onSideButton}
  onauxclickcapture={onSideButton}
/>

<div class="veil" class:leaving role="presentation" inert={leaving || dialogs.count > 1} onmousedown={onVeilDown} transition:fade={{ duration: reduced ? 0 : 240 }}>
  <div
    class="welcome"
    data-sample
    data-mode="atmosphere"
    data-theme="dark"
    role="dialog"
    aria-modal="true"
    aria-label={title}
    tabindex="-1"
    style:--dyn-primary={tint}
    style:--dyn-on-primary="#17120e"
    style:--stack-width={WIDTH}
    style:--corner-width={cornerWidth(COUNT)}
    bind:this={root}
    onkeydown={onKeydown}
    onpointerdowncapture={onPointerDown}
    onscrollcapture={() => watch(100)}
    use:focusTrap={trap}
  >
    <div class="room" aria-hidden="true">
      {#each layers as layer (layer.id)}
        <div class="layer" class:first={layer.id === 0} style:--light={roomOf(layer.art)} onanimationend={() => covered(layer.id)}><WelcomeArt id={layer.art} /></div>
      {/each}
    </div>

    <!-- The start. It stays in the document behind a feature's page, out of reach, so the stack keeps
         its place to come back to. -->
    <div class="start" class:away={feature !== null}>
      <header inert={feature !== null}>
        <div>
          <h1>{title}</h1>
          <p class="lead">{t("welcome.lead")}</p>
        </div>
        <div class="keys">
          <button class="key primary play" onclick={() => openFeature(FEATURES[0].id)}><Icon name="play" size={16} />{t("welcome.tour")}</button>
          <button class="key" onclick={() => close(null)}>{t("common.close")}</button>
        </div>
      </header>

      <div class="stage" bind:this={stage}>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="fan"
          class:small
          class:open={spread === "open"}
          class:dealing
          role="group"
          aria-label={t("welcome.features")}
          style:transform={parked}
          bind:this={fan}
          onpointermove={onStackMove}
          onpointerleave={settle}
        >
          {#each lefts as left, i (i)}
            {@const at = pose(i, front)}
            {@const item = FEATURES[i]}
            {@const up = small && i === lifted}
            {@const style = `--x: ${left}; --shift: ${at.shift}; --scale: ${at.scale}; --light: ${up ? 1 : at.brightness}; z-index: ${20 - at.depth}`}
            {#if item}
              <button
                class="sleeve"
                class:front={i === front}
                class:here={item.id === openId}
                class:up
                {style}
                style:--tint={item.tint}
                aria-label={t("welcome.sleeveLabel", { feature: t(item.name), text: t(item.text) })}
                aria-current={item.id === openId ? "page" : undefined}
                bind:this={sleeves[i]}
                onclick={(event) => onSleeveClick(event, i)}
                onfocus={() => onSleeveFocus(i)}
                onblur={onSleeveBlur}
              >
                <span class="body">
                  <span class="record"></span>
                  <span class="cover"><WelcomeArt id={item.id} /></span>
                </span>
              </button>
            {:else}
              <span class="sleeve waiting" {style} aria-hidden="true"><span class="body"><span class="cover"><WelcomeArt id="blank" /></span></span></span>
            {/if}
          {/each}
        </div>
      </div>

      <!-- What the sleeve in front is. All of them lie in one place, so longer words move nothing. The
           sleeves say them already. -->
      <div class="captions" aria-hidden="true">
        {#each FEATURES as item, i (item.id)}
          <div class="caption" class:current={i === front}>
            <p class="name">{t(item.name)}</p>
            <p class="about">{t(item.text)}</p>
          </div>
        {/each}
      </div>

      <footer inert={feature !== null}>
        <button class="quiet" onclick={onnotes}><Icon name="scroll-text" size={16} />{t("updates.releaseNotes")}</button>
      </footer>
    </div>

    {#if feature}
      {#key feature.id}
        <div class="feature" data-feature={feature.id}>
          <div class="sketch" bind:this={sketch}>
            {#if feature.id === "music"}<SketchLocal {cue} {...sketchProps} />
            {:else if feature.id === "connect"}<SketchOutput {cue} {...sketchProps} />
              {:else if feature.id === "mixes"}<SketchMixes {cue} {...sketchProps} />
            {:else}<SketchSidebar feature={feature.id} {cue} {...sketchProps} />{/if}
          </div>

          <div class="words">
            <h2>{t(feature.name)}</h2>
            <ol>
              {#each feature.steps as text, i (text)}
                <li>
                  <button class="line" class:current={i === cue.step} aria-current={i === cue.step ? "step" : undefined} bind:this={lines[i]} onclick={() => setStep(i)}><span>{t(text)}</span></button>
                </li>
              {/each}
            </ol>
            {#if landings.includes(feature.id)}
              <!-- One accent key a page: on the last one that is Get started. -->
              <button class="key" class:primary={next !== undefined} onclick={() => close(feature.id)}><Icon name={feature.icon} size={17} />{t(feature.tryIt)}</button>
            {:else if feature.elsewhere}
              <p class="elsewhere"><Icon name="info" size={16} /><span>{t(feature.elsewhere)}</span></p>
            {/if}
          </div>

          <div class="tour">
            <button class="quiet back" title={t("welcome.allFeatures")} onclick={goHome}><Icon name="chevron-left" size={15} /><span>{t("welcome.allFeatures")}</span></button>
            {#if next}
              <button class="quiet" onclick={() => close(null)}>{t("common.close")}</button>
              <button class="key next" aria-label={t("welcome.upNextLabel", { feature: t(next.name) })} onclick={() => openFeature(next.id)}>
                {@render direction(goingTo ?? next)}
                <Icon name="chevron-right" size={16} />
              </button>
            {:else}
              <span class="last" class:going={goingTo !== null}>
                <button class="key primary" onclick={() => close(null)}>{t("welcome.getStarted")}</button>
                {#if goingTo}<span class="next" aria-hidden="true">{@render direction(goingTo)}</span>{/if}
              </span>
            {/if}
            <span class="corner" bind:this={corner}></span>
          </div>
        </div>
      {/key}

      {#if drawn}
        {#key drawn.id}
          <span
            class="ring"
            class:drawing={drawn.fresh}
            aria-hidden="true"
            style:left="{drawn.ring.x}px"
            style:top="{drawn.ring.y}px"
            style:width="{drawn.ring.w}px"
            style:height="{drawn.ring.h}px"
            style:border-radius="{drawn.radius}px"
          ></span>
          <svg class="wire" class:drawing={drawn.fresh} aria-hidden="true">
            <path class="run" pathLength="1" d={drawn.wire.path} /><path class="arrow" d={drawn.wire.arrow} />
          </svg>
        {/key}
      {/if}
    {/if}
  </div>
</div>

{#snippet direction(to: (typeof FEATURES)[number])}
  <span class="direction">
    <span class="eyebrow">{t(goingTo ? "welcome.goTo" : "welcome.upNext")}</span>
    <span class="where">{t(to.name)}</span>
  </span>
{/snippet}

<style>
  /* Dims the app as a dialog does (Modal), one layer lower: the release notes open over it. */
  .veil {
    position: fixed;
    inset: 0;
    z-index: 9;
    display: grid;
    place-items: center;
    background: rgb(0 0 0 / 0.5);
  }
  .veil.leaving {
    pointer-events: none;
  }
  /* The whole window at its smallest (720 x 520): the pages need that much. */
  .welcome {
    --width: min(100vw, clamp(720px, 60vw, 940px));
    --height: min(100vh, clamp(520px, 60vh, 620px));
    --edge: 40px;
    --clear: 8px;
    --top: calc(var(--clear) + 14px);
    position: relative;
    width: var(--width);
    height: var(--height);
    container: welcome / size;
    overflow: clip; /* not even by a focused part that lies outside */
    border: 1px solid transparent;
    border-radius: var(--radius-sheet);
    outline: none;
    background:
      linear-gradient(var(--bg), var(--bg)) padding-box,
      var(--edge-lit) border-box;
    box-shadow: var(--shadow-glass);
    color: var(--text);
    /* The mark in the sketch follows the colour, as the app's does. */
    --logo-accent: var(--dyn-primary);
    font: 500 14px/1.45 var(--font-ui);
    user-select: none;
  }
  /* The window's caption buttons (32px) lie over it where it reaches up to them. */
  :global(:root[data-chrome="custom"]) .welcome {
    --clear: max(8px, 32px - (100vh - var(--height)) / 2);
  }
  @media (width <= 720px) and (height <= 520px) {
    .welcome {
      border: 0;
      border-radius: 0;
    }
  }

  /* The room: the app's Backdrop (its blur, scale, scrim and 1.2 s), one layer per colour. */
  .room {
    position: absolute;
    inset: 0;
    overflow: hidden;
    background: linear-gradient(160deg, var(--room-top), var(--bg));
  }
  .layer {
    position: absolute;
    inset: 0;
    filter: blur(80px) saturate(1.15) brightness(var(--light));
    transform: scale(1.25);
    animation: room-in var(--dur-mood) linear;
  }
  .layer.first {
    animation: none;
  }
  @keyframes room-in {
    from {
      opacity: 0;
    }
  }
  .room::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(180deg, var(--scrim-top), var(--scrim-bottom));
  }

  /* ---- The start ---- */
  .start {
    position: absolute;
    inset: 0;
    display: grid;
    /* The stack is as wide as the panel, and gives way when that is short. */
    grid-template-rows: auto minmax(0, calc((100cqw - 2 * var(--edge)) / var(--stack-width))) auto 1fr auto;
    padding: calc(var(--clear) + max(12px, 3.4cqh)) var(--edge) 22px;
  }
  .start > :is(header, .captions, footer) {
    transition: opacity var(--dur-view) var(--ease-enter) 60ms;
  }
  .start.away > :is(header, .captions, footer) {
    visibility: hidden;
    opacity: 0;
    transition:
      opacity var(--dur-state) var(--ease-exit),
      visibility 0s var(--dur-state);
  }
  .start.away {
    pointer-events: none;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    justify-content: space-between;
    gap: 14px 24px;
    margin-bottom: max(18px, 5cqh);
  }
  h1 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 44px;
    font-weight: var(--display-weight);
    letter-spacing: var(--display-tracking);
    line-height: 1.1;
  }
  .lead {
    margin: 6px 0 0;
    font-size: 15px;
  }
  .keys {
    display: flex;
    gap: 10px;
    padding-top: 4px;
  }
  .key {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 9px;
    height: 42px;
    padding: 0 18px;
    border-radius: var(--radius-control);
    background: var(--surface-key);
    box-shadow: var(--shadow-raised);
    color: var(--text);
    font-weight: 600;
    white-space: nowrap;
  }
  .key:hover {
    background: linear-gradient(var(--surface-2), var(--surface-2)), var(--surface-key);
  }
  .key:active {
    transform: translateY(1px);
  }
  /* The accent glides by itself; a colour transition of its own would trail it. */
  .key.primary {
    background: var(--accent);
    color: var(--on-accent);
    transition:
      filter var(--dur-micro),
      transform var(--dur-micro);
  }
  .key.primary:hover {
    filter: brightness(1.08);
  }
  .key.play :global(svg) {
    fill: currentColor;
  }
  .quiet {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 7px;
    padding: 4px 6px;
    border-radius: 6px;
    color: var(--text-muted);
    font-size: 13px;
    font-weight: 600;
  }
  .quiet:hover {
    color: var(--text);
  }

  /* ---- The stack ---- */
  .stage {
    position: relative;
    z-index: 2;
    min-height: 0;
    container-type: size;
    pointer-events: none;
  }
  .fan {
    --side: min(100cqw / var(--stack-width), 100cqh);
    position: absolute;
    top: 0;
    left: 0;
    width: calc(var(--side) * var(--stack-width));
    height: var(--side);
    transform-origin: 0 0;
    transition: transform 560ms var(--ease-enter);
  }
  .sleeve {
    position: absolute;
    top: 0;
    left: 0;
    width: var(--side);
    height: var(--side);
    padding: 0;
    transform: translateX(calc(var(--x) * var(--side)));
    transition:
      transform 380ms var(--ease-enter),
      opacity var(--dur-view);
    pointer-events: auto;
  }
  button.sleeve,
  button.sleeve:active {
    transform: translateX(calc(var(--x) * var(--side)));
  }
  .dealing .sleeve,
  .dealing .body {
    transition-duration: 680ms;
  }
  .sleeve:focus-visible {
    outline: none;
  }
  .sleeve:focus-visible .cover {
    outline: 2px solid var(--accent);
    outline-offset: 3px;
  }
  .body {
    position: absolute;
    inset: 0;
    filter: brightness(var(--light));
    transform: translateX(calc(var(--shift) * var(--side))) scale(var(--scale));
    transform-origin: 0 50%;
    transition:
      transform 380ms var(--ease-enter),
      filter var(--dur-view) var(--ease-enter);
  }
  .cover {
    position: absolute;
    inset: 0;
    box-shadow:
      var(--shadow-cover),
      0 0 0 1px var(--line);
    transition: transform 380ms var(--ease-enter);
  }
  .cover::after {
    content: "";
    position: absolute;
    inset: 0;
    box-shadow:
      inset 0 1px 0 rgb(255 240 225 / 0.2),
      inset 0 0 0 1px rgb(255 240 225 / 0.08);
  }
  .fan.open .front .cover {
    transform: translateY(-5px);
  }
  /* A record out of its sleeve says "this page is open", as the sidebar's says "now playing": none on
     the start, and in the small stack only the open page's. */
  .record {
    position: absolute;
    top: 4%;
    left: 5%;
    width: 90%;
    height: 90%;
    border-radius: 50%;
    background:
      radial-gradient(circle, var(--bg) 0 5.5%, transparent 6%),
      radial-gradient(circle, color-mix(in srgb, var(--tint) 62%, var(--bg)) 0 17%, transparent 17.6%),
      conic-gradient(
        from 200deg,
        transparent 0deg,
        rgb(255 255 255 / 0.28) 34deg,
        transparent 80deg,
        transparent 180deg,
        rgb(255 255 255 / 0.16) 214deg,
        transparent 260deg
      ),
      repeating-radial-gradient(circle, rgb(23 18 14 / 0.3) 0 1px, transparent 1px 5px),
      var(--tint);
    transition: transform 300ms var(--ease-in-out);
  }
  .fan.small .here .record {
    transform: translateY(-22%) rotate(40deg);
    transition: transform 520ms var(--ease-enter) 260ms;
  }
  /* Small, in the corner: where you are, and the way to the others. */
  .fan.small .waiting {
    opacity: 0;
    pointer-events: none;
  }
  .fan.small .cover {
    box-shadow: 0 0 0 calc(var(--side) * 0.017) rgb(23 18 14 / 0.6);
  }
  .fan.small .sleeve:focus-visible .cover {
    outline-width: calc(var(--side) * 0.035);
    outline-offset: calc(var(--side) * 0.025);
  }
  .fan.small .up .body {
    transform: translate(calc(var(--shift) * var(--side)), -14%) scale(var(--scale));
  }
  .fan.small .here {
    cursor: default;
  }

  .captions {
    display: grid;
    padding-top: 16px;
  }
  /* The last words are gone before the next ones come. */
  .caption {
    grid-area: 1 / 1;
    visibility: hidden;
    opacity: 0;
    transition:
      opacity 80ms,
      visibility 0s 80ms;
  }
  .caption.current {
    visibility: inherit;
    opacity: 1;
    transition: opacity var(--dur-view) var(--ease-enter) 80ms;
  }
  .name,
  .about {
    margin: 0;
    text-wrap: pretty;
  }
  .name {
    font-family: var(--font-display);
    font-size: 26px;
    font-weight: var(--display-weight);
    letter-spacing: var(--display-tracking);
    line-height: 1.2;
  }
  .about {
    margin-top: 4px;
    font-size: 17px;
    line-height: 1.4;
  }
  footer {
    grid-row: -2;
    display: flex;
    justify-content: flex-end;
    margin-right: -6px;
  }

  /* ---- A feature's page ---- */
  .feature {
    /* Beside the sidebar, for the pages that show it. */
    --words-start: calc(var(--sidebar-expanded-width) + 82px);
    position: absolute;
    inset: 0;
    z-index: 1;
  }
  .words {
    --words-left: var(--edge);
    --words-right: var(--edge);
    position: absolute;
    top: calc(var(--top) + max(74px, 13cqh));
    right: var(--words-right);
    bottom: 0;
    left: var(--words-left);
    overflow: hidden auto;
    scrollbar-width: none;
    padding-bottom: 16px;
    animation: words-in 260ms var(--ease-enter) 120ms backwards;
  }
  @keyframes words-in {
    from {
      opacity: 0;
    }
  }
  /* Each page keeps its words clear of the part of the app it lights. */
  [data-feature="sidebar"] .words,
  [data-feature="playlists"] .words,
  [data-feature="mixes"] .words {
    --words-left: var(--words-start);
  }
  /* The page's cards stand below. */
  [data-feature="mixes"] {
    --shelf: 172px;
    --shelf-bottom: 24px;
  }
  [data-feature="mixes"] .words {
    bottom: calc(var(--shelf) + var(--shelf-bottom));
    padding-bottom: 0;
  }
  [data-feature="mixes"] ol {
    margin-block: 14px;
  }
  [data-feature="connect"] .words {
    --words-right: 386px;
    bottom: 80px;
  }
  [data-feature="music"] .words {
    --words-right: calc(50cqw + 4px);
  }
  .sketch {
    display: contents;
  }
  [data-feature="music"] .sketch {
    position: absolute;
    top: calc(var(--top) + max(78px, 13cqh));
    right: var(--edge);
    left: calc(50cqw + 26px);
    display: block;
  }
  h2 {
    margin: 0;
    font-size: 38px;
    line-height: 1.1;
  }
  ol {
    margin: max(10px, 3.4cqh) 0 max(12px, 3.4cqh);
    padding: 0;
    list-style: none;
  }
  .elsewhere {
    display: flex;
    gap: 9px;
    max-width: 72ch;
    margin: 0;
    color: var(--text-muted);
    text-wrap: pretty;
  }
  .elsewhere > :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  /* Like lyrics: one line lit, the rest waiting. */
  .line {
    display: block;
    padding: max(5px, 1.4cqh) 0;
    font-size: 21px;
    font-weight: 700;
    line-height: 1.32;
    text-align: left;
    text-wrap: balance;
    opacity: 0.6;
    transition: opacity var(--dur-view) var(--ease-in-out);
  }
  .line:active {
    transform: none;
  }
  /* Breaks between phrases, not inside a word. */
  :global(:root:lang(ja)) .line {
    word-break: auto-phrase;
  }
  .line:hover {
    opacity: 0.85;
  }
  .line.current {
    opacity: 1;
  }

  .tour {
    position: absolute;
    z-index: 1; /* over a sketch that reaches up to it in a zoomed, small window */
    top: var(--top);
    right: var(--edge);
    left: var(--edge);
    display: flex;
    align-items: center;
    gap: 14px;
    height: 72px;
    animation: words-in 260ms var(--ease-enter) 120ms backwards;
  }
  [data-feature="sidebar"] .tour,
  [data-feature="playlists"] .tour,
  [data-feature="mixes"] .tour {
    left: var(--words-start);
  }
  /* In a narrow window with long words this is what gives way. */
  .back {
    flex: 0 1 auto;
    min-width: 28px;
    margin: 0 auto 0 -10px;
  }
  .back > :global(svg) {
    flex: none;
  }
  .back > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .key {
    flex: none;
  }
  /* The small stack's place: a 54px sleeve and what shows of the others. */
  .corner {
    flex: none;
    width: calc(54px * var(--corner-width));
    height: 54px;
  }
  .next {
    display: inline-flex;
    align-items: center;
    justify-content: flex-start;
    gap: 10px;
    height: 48px;
    padding: 0 12px;
  }
  .key.next {
    min-width: 196px;
  }
  .key.next > :global(svg) {
    margin-left: auto;
    color: var(--text-muted);
    transition: transform var(--dur-state) var(--ease-enter);
  }
  .key.next:hover > :global(svg) {
    color: var(--text);
    transform: translateX(2px);
  }
  .direction {
    display: grid;
    text-align: left;
  }
  .eyebrow {
    color: var(--accent);
    font-size: 11.5px;
    font-weight: 700;
    line-height: 1.3;
  }
  .where {
    font-size: 13.5px;
    font-weight: 600;
    line-height: 1.35;
    white-space: nowrap;
  }
  /* The last page has no Up next: while a small sleeve is pointed at, "Go to" takes Get started's
     place beside the stack. */
  .last {
    position: relative;
  }
  .last .key {
    transition: opacity 160ms;
  }
  .last.going .key {
    opacity: 0;
  }
  .last .next {
    position: absolute;
    top: 50%;
    right: 0;
    transform: translateY(-50%);
    animation: words-in 160ms;
  }

  /* ---- The line ---- */
  .ring {
    position: absolute;
    z-index: 2;
    background: color-mix(in srgb, var(--accent) 9%, transparent);
    box-shadow: inset 0 0 0 1.5px color-mix(in srgb, var(--accent) 85%, transparent);
    pointer-events: none;
  }
  .ring.drawing {
    animation: words-in var(--dur-state) 280ms backwards;
  }
  .wire {
    position: absolute;
    inset: 0;
    z-index: 2;
    width: 100%;
    height: 100%;
    overflow: visible;
    fill: none;
    stroke: var(--accent);
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-width: 1.5;
    pointer-events: none;
  }
  .arrow {
    stroke-width: 2;
  }
  .drawing .run {
    stroke-dasharray: 1;
    animation: run 340ms var(--ease-in-out) backwards;
  }
  @keyframes run {
    from {
      stroke-dashoffset: 1;
    }
  }
  .drawing .arrow {
    animation: words-in 80ms 280ms backwards;
  }

  /* ---- Smaller windows, down to 720 x 520 ---- */
  @container welcome (width < 860px) or (height < 560px) {
    h1 {
      font-size: 31px;
    }
    .captions {
      padding-top: 12px;
    }
    .name {
      font-size: 21px;
    }
    .about {
      margin-top: 2px;
      font-size: 15px;
    }
    .keys {
      padding-top: 0;
    }
    header .key {
      height: 38px;
      padding: 0 14px;
    }
  }
  /* No room for the words beside the open menu at their full size. */
  @container welcome (width < 860px) or (height < 600px) {
    .feature {
      --edge: 28px;
    }
    .line {
      padding: 4px 0;
      font-size: 17px;
    }
    h2 {
      font-size: 29px;
    }
    .key.next {
      min-width: 0;
    }
  }
  @container welcome (width < 860px) {
    [data-feature="connect"] .words {
      --words-right: 316px;
    }
    .feature {
      --words-start: calc(var(--sidebar-expanded-width) + 56px);
    }
    [data-feature="mixes"] {
      --shelf: 110px;
      --shelf-bottom: 18px;
    }
    [data-feature="sidebar"] .tour,
    [data-feature="playlists"] .tour,
    [data-feature="mixes"] .tour {
      left: calc(var(--sidebar-expanded-width) + 24px);
      gap: 8px;
    }
    [data-feature="sidebar"] .back,
    [data-feature="playlists"] .back,
    [data-feature="mixes"] .back {
      margin-left: 0;
    }
  }
  /* Narrower than the smallest window (the app is zoomed in): the way on and out keeps its room, the
     small stack gives its up. */
  @container welcome (width < 600px) {
    .feature {
      --edge: 16px;
    }
    .words {
      hyphens: auto;
      overflow-wrap: anywhere;
    }
    h2 {
      font-size: 24px;
    }
    [data-feature="connect"] .words {
      --words-right: 304px;
    }
    .feature {
      --words-start: calc(var(--sidebar-expanded-width) + 44px);
    }
    [data-feature="sidebar"] .tour,
    [data-feature="playlists"] .tour,
    [data-feature="mixes"] .tour {
      left: calc(var(--sidebar-expanded-width) + 8px);
      gap: 4px;
    }
    .corner {
      display: none;
    }
    .fan.small {
      visibility: hidden;
    }
    .key.next {
      flex: 0 1 auto;
      min-width: 0;
    }
    .direction {
      min-width: 0;
    }
    .where,
    .eyebrow {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    .back {
      flex: none;
    }
    .back > span {
      display: none;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .fan,
    .sleeve,
    .body,
    .cover,
    .record,
    .fan.small .here .record {
      transition: none;
    }
    .caption,
    .caption.current {
      transition: none;
    }
    .words,
    .tour,
    .ring.drawing,
    .last .next,
    .drawing .run,
    .drawing .arrow {
      animation: none;
    }
  }
  @media (forced-colors: active) {
    .room {
      display: none;
    }
    .record {
      forced-color-adjust: none;
    }
    .cover {
      outline: 1px solid CanvasText;
    }
    .ring {
      outline: 2px solid Highlight;
    }
    .wire {
      stroke: Highlight;
    }
    .key {
      border: 1px solid ButtonText;
    }
  }
</style>
