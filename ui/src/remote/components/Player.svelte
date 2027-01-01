<script lang="ts">
  import { flushSync, untrack } from "svelte";
  import { fade } from "svelte/transition";
  import FavoriteHeart, { toggledFx, type HeartFx } from "../../lib/components/FavoriteHeart.svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import type { Track } from "../../lib/api";
  import { tidalId } from "../../lib/refs";
  import { useFrame, useRemote } from "../context";
  import { art, fromQueueItem, type RowTrack } from "../convert";
  import { bottom, clamp, lerp, playerFrame, smooth, type Spot } from "../dock";
  import { drags, type Drags } from "../drags";
  import { adrift, focusOn, holder, ringed } from "../focus";
  import { endsOpen, meaning, PANEL_TRAVEL, swiped, SWIPES, tabRule, type Move, type Zone } from "../gestures";
  import { t } from "../i18n.svelte";
  import { motion } from "../motion";
  import { nextRepeat, qualityBadges, VOLUME_FINE, VOLUME_STEP } from "../nowPlaying";
  import { Places } from "../places.svelte";
  import { hrefFor, type RemoteRoute } from "../routes";
  import { coverShape } from "../shape.svelte";
  import { GLIDE, Glide, OUT, type Ease } from "../shell";
  import { skip, type Way } from "../skips";
  import { Sleep } from "../sleep.svelte";
  import { Volume } from "../volume.svelte";
  import { canTurn, isTurn, keyPlace, linePath, onCover, Turn } from "../volumeTurn";
  import Art from "./Art.svelte";
  import Backdrop from "./Backdrop.svelte";
  import Lyrics from "./Lyrics.svelte";
  import QueuePanel from "./QueuePanel.svelte";
  import Record from "./Record.svelte";
  import SeekLine from "./SeekLine.svelte";

  /// The player (RM2-D16 to D22): it grows out of the small one over the page, with the finger or by a tap, and goes
  /// back the same way. The queue and the lyrics come up inside it, with the cover small above them.
  let {
    /// Something may open it soon: its insides are drawn, so that the first frame of it is not late.
    near,
    onsettle,
  }: { near: boolean; onsettle: (open: boolean, quick: boolean) => void } = $props();

  const DRAW_AHEAD_MS = 1500;

  const remote = useRemote();
  const { store, api, actions } = remote;
  const { nav, shell } = useFrame();
  const volume = new Volume(remote);
  const places = new Places(remote);
  const timer = new Sleep(remote);

  const open = $derived(nav.has("player"));
  const panel = $derived(nav.has("panel"));
  // Once drawn it stays: opening it again costs nothing. The first time it is drawn while the phone has nothing else
  // to do, so that not even that one has to wait.
  let drawn = $state(false);
  $effect.pre(() => {
    if (near || open) drawn = true;
  });
  $effect(() => {
    if (drawn) return;
    const soon = setTimeout(() => (drawn = true), DRAW_AHEAD_MS);
    return () => clearTimeout(soon);
  });

  const playback = $derived(store.state);
  const current = $derived(playback?.current ?? null);
  const currentId = $derived(current?.trackId);
  const playing = $derived(playback?.playing ?? false);
  const badges = $derived(playback ? qualityBadges(playback) : null);
  const sleeve = $derived(coverShape.of(playback?.coverShape) === "sleeve");
  const favorite = $derived(current ? actions.hearts.tracks.has(current.trackId) : false);
  /// The heart's last toggle (the desktop's FavoriteHeart pops or breaks it).
  let heartFx = $state<HeartFx | null>(null);

  function run(task: Promise<unknown>) {
    void task.catch((e) => actions.fail(e));
  }

  /// Its row in the queue, which mostly knows its album and its artist. A TIDAL song from somewhere that gave only
  /// names is looked up.
  const row = $derived.by(() => {
    const index = playback?.currentIndex ?? null;
    const item = index === null ? undefined : store.queueItem(index);
    return item && item.track_id === currentId ? fromQueueItem(item) : null;
  });
  let details = $state<Track | null>(null);
  const album = $derived.by<RemoteRoute | null>(
    () => row?.albumRoute ?? (details?.album ? { name: "album", id: details.album.id } : null),
  );
  const artist = $derived.by<RemoteRoute | null>(
    () => row?.artistRoute ?? (details?.artists[0] ? { name: "artist", id: details.artists[0].id } : null),
  );
  $effect(() => {
    const id = currentId;
    details = null;
    if (id === undefined) return;
    const tidal = tidalId(id);
    if (tidal === null) return;
    void api
      .getTrack(tidal)
      .then((track) => {
        if (store.state?.current?.trackId === id) details = track;
      })
      .catch(() => {});
  });
  $effect(() => {
    void actions.hearts.ensure();
  });

  function more() {
    if (!current) return;
    const playing: RowTrack = row ?? {
      trackId: current.trackId,
      title: current.title,
      artist: current.artist,
      album: current.album,
      cover: current.cover ?? null,
      duration: current.durationSecs,
      explicit: false,
      artistId: null,
      albumId: null,
    };
    actions.openTrack({ ...playing, explicit: current.explicit ?? false, albumRoute: album, artistRoute: artist }, true);
  }

  $effect(() => timer.follow(near || open));

  /* ---- What comes next, by the engine's own rule ---- */

  const following = $derived(store.comesNext());
  const next = $derived(following === null ? undefined : store.queueItem(following));
  $effect(() => {
    void store.queueVersion;
    const now = playback?.currentIndex ?? null;
    if (now !== null) void store.ensureQueue(now, now + 1);
    if (following !== null) void store.ensureQueue(following, following + 1);
  });

  /* ---- Drawing ---- */

  let pane = $state<HTMLElement | null>(null);
  let ground = $state<HTMLElement | null>(null);
  let top = $state<HTMLElement | null>(null);
  let face = $state<HTMLElement | null>(null);
  let deck = $state<HTMLElement | null>(null);
  let ring = $state<SVGSVGElement | null>(null);
  let line = $state<SVGPathElement | null>(null);
  let bar = $state<HTMLElement | null>(null);
  let spot = $state<HTMLElement | null>(null);
  let sheet = $state<HTMLElement | null>(null);
  let panes = $state<HTMLElement | null>(null);
  let low = $state<HTMLElement | null>(null);
  let seg = $state<HTMLElement | null>(null);
  let plate = $state<HTMLElement | null>(null);
  let tools = $state<HTMLElement | null>(null);
  let close = $state<HTMLButtonElement | null>(null);
  let record = $state<Record | null>(null);
  let queue = $state<QueuePanel | null>(null);

  /// The parts under the cover, each with when it comes in while the player opens, from the bottom up.
  const parts = new Map<HTMLElement, readonly [number, number]>();
  function comes(node: HTMLElement, when: readonly [number, number]) {
    parts.set(node, when);
    paint();
    return { destroy: () => void parts.delete(node) };
  }

  function paint() {
    if (!pane || !ground || !top || !face) return;
    const { width, height, base } = shell.room;
    const p = shell.player.at;
    pane.classList.toggle("moving", shell.between);
    pane.style.visibility = p > 0 && width ? "visible" : "hidden";
    if (p <= 0 || !width) return;
    const from = bottom(width, { away: shell.away.at }).glass;
    const f = playerFrame({ ...from, y: base + from.y }, width, height, p);
    const inset = [f.top, f.right, f.bottom, f.left].map((side) => `${side.toFixed(1)}px`).join(" ");
    pane.style.clipPath = p >= 1 ? "none" : `inset(${inset} round ${f.radius.toFixed(1)}px)`;
    ground.style.opacity = smooth(0.02, 0.26, p).toFixed(3);

    const up = shell.panel.at;
    const risen = p >= 1 ? "" : `translateY(${((1 - p) * 36).toFixed(1)}px)`;
    top.style.opacity = smooth(0.6, 1, p).toFixed(3);
    top.style.transform = risen;
    face.style.transform = risen;
    face.style.visibility = up >= 1 ? "hidden" : "";
    const here = 1 - smooth(0, 0.45, up);
    for (const [node, [a, b]] of parts) {
      node.style.opacity = (here * smooth(a, b, p)).toFixed(3);
      node.style.transform = up ? `translateY(${(-30 * up).toFixed(1)}px)` : "";
    }
    if (deck) deck.style.opacity = (smooth(0.72, 1, p) * (1 - smooth(0, 0.25, up))).toFixed(3);
    if (bar && sheet) {
      bar.style.visibility = sheet.style.visibility = up > 0 ? "visible" : "hidden";
      bar.style.opacity = (smooth(0.6, 1, up) * smooth(0.6, 1, p)).toFixed(3);
      sheet.style.opacity = (smooth(0.12, 0.5, up) * smooth(0.6, 1, p)).toFixed(3);
      sheet.style.transform = up >= 1 ? "" : `translateY(${((1 - up) * (height - 200)).toFixed(1)}px)`;
    }
    if (low) {
      // It does not fade: glass in something that does has nothing behind it to show.
      const seated = smooth(0.3, 1, up) * smooth(0.5, 1, p);
      low.style.visibility = seated > 0 ? "visible" : "hidden";
      low.style.transform = seated >= 1 ? "" : `translateY(${((1 - seated) * 100).toFixed(1)}%)`;
    }
    arrived();
  }
  $effect(() => {
    void [pane, ground, top, face, deck, bar, sheet, low];
    return shell.watch(paint);
  });

  /// Where the big cover is, from the screen's top left corner.
  let place = $state.raw<Spot>({ x: 0, y: 0, size: 60 });
  /// More than the screen holds (large text, a very small phone). Only then a finger scrolls it; else one that goes
  /// down closes the player, wherever it started.
  let scrolls = $state(false);

  function measure() {
    if (!face || !deck || !bar || !spot) return;
    const [w, h] = [deck.offsetWidth, deck.offsetHeight];
    const big = {
      x: face.offsetLeft + deck.offsetLeft + w / 2,
      y: face.offsetTop + deck.offsetTop - face.scrollTop + h / 2,
      // Room for the volume line round it, and for − and + under it.
      size: Math.max(60, Math.min(w - 30, h - 44)),
    };
    place = big;
    scrolls = face.scrollHeight > face.clientHeight + 1;
    shell.place(big, {
      x: bar.offsetLeft + spot.offsetLeft + spot.offsetWidth / 2,
      y: bar.offsetTop + spot.offsetTop + spot.offsetHeight / 2,
      size: spot.offsetWidth || 52,
    });
  }
  $effect(() => {
    if (!face || !deck || !bar) return;
    untrack(measure);
    if (typeof ResizeObserver === "undefined") return;
    const sized = new ResizeObserver(measure);
    for (const node of [face, deck, bar]) sized.observe(node);
    return () => sized.disconnect();
  });

  /* ---- The volume line ---- */

  const middle = $derived(`${place.x}px ${place.y}px`);
  const keys = $derived(keyPlace(place.size, sleeve));
  $effect(() => {
    const level = volume.level;
    void [place, sleeve];
    if (!line || !ring) return;
    const long = line.getTotalLength?.() ?? 0;
    line.style.strokeDasharray = `${(long * level).toFixed(1)} ${(long * 2 + 1).toFixed(1)}`;
    line.style.opacity = level <= 0.001 ? "0" : "1";
    const end = line.getPointAtLength?.(long * level);
    if (end) ring.style.setProperty("--end", `${end.x.toFixed(1)}px ${end.y.toFixed(1)}px`);
  });

  // The first time it shows itself for a moment, so that it can be found again.
  $effect(() => {
    if (!current || !open) return;
    try {
      if (localStorage.getItem("oxi.volumeTurn")) return;
      localStorage.setItem("oxi.volumeTurn", "1");
    } catch {
      return;
    }
    const shows = setTimeout(() => {
      volume.show(3200);
      actions.notify(t("volume.tip"));
    }, motion(500));
    return () => clearTimeout(shows);
  });
  $effect(() => {
    if (!open || panel) untrack(() => volume.hide());
  });

  const KEYS_MS = 3200;
  function press(what: "louder" | "quieter" | "mute") {
    if (what === "mute") volume.mute();
    else volume.set(volume.level + (what === "louder" ? VOLUME_FINE : -VOLUME_FINE));
    volume.show(KEYS_MS, true);
  }
  function volumeKey(event: KeyboardEvent) {
    const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[event.key];
    if (!by) return;
    event.preventDefault();
    volume.set(volume.level + by * VOLUME_STEP);
  }

  /// With the focus from a keyboard on it, the line and the keys stay.
  let byKeyboard = false;
  function focused(event: FocusEvent) {
    byKeyboard = (event.currentTarget as Element).matches(":focus-visible");
    if (byKeyboard) volume.show(0, true);
  }
  function blurred() {
    if (byKeyboard) volume.hide();
    byKeyboard = false;
  }

  /* ---- The queue and the lyrics ---- */

  /// They lie side by side, the queue at the left, and go from one to the other like the tabs' pages.
  const PANES = ["queue", "lyrics"] as const;
  type Pane = (typeof PANES)[number];
  let shows = $state<Pane>("queue");
  /// They are made when they come up, and gone once they are down: the one that shows, and the other (`both`) once it is
  /// wanted. Until then each keeps its place.
  let raised = $state(false);
  let both = $state(false);
  /// Both can be seen, on the way from one to the other.
  let sliding = $state(false);
  const side = new Glide(0, slide);
  let follows = $state(true);
  /// Where the two words are, for the plate under them: the left end and the width of each.
  let words: [number, number][] = [];

  function slide() {
    const at = side.at;
    if (panes) panes.style.transform = at ? `translateX(${(-50 * at).toFixed(3)}%)` : "";
    if (tools) tools.style.opacity = (1 - smooth(0, 0.6, at)).toFixed(3);
    if (!plate || words.length < 2) return;
    const [x, w] = [0, 1].map((i) => lerp(words[0][i], words[1][i], clamp(at)));
    plate.style.width = `${w.toFixed(1)}px`;
    plate.style.transform = `translateX(${x.toFixed(1)}px)`;
  }
  $effect(() => {
    void [panes, tools, plate];
    untrack(slide);
  });
  $effect(() => {
    if (!seg) return;
    const keys = [...seg.querySelectorAll("button")];
    const look = () => {
      words = keys.map((key) => [key.offsetLeft, key.offsetWidth]);
      slide();
    };
    untrack(look);
    if (typeof ResizeObserver === "undefined") return;
    const sized = new ResizeObserver(look);
    for (const key of keys) sized.observe(key);
    return () => sized.disconnect();
  });

  // Long words or large text take a second row for the keys: the lists and the messages leave room for as much as
  // there is.
  $effect(() => {
    if (!low || !sheet || typeof ResizeObserver === "undefined") return;
    const [keys, lists] = [low, sheet];
    const sized = new ResizeObserver(() => {
      const high = keys.offsetHeight;
      lists.style.setProperty("--keys", `${high}px`);
      shell.low = high + 10 - parseFloat(getComputedStyle(keys).paddingBottom);
    });
    sized.observe(keys);
    return () => sized.disconnect();
  });

  /// At once, while nobody sees it.
  function lay(what: Pane) {
    shows = what;
    both = sliding = false;
    side.set(PANES.indexOf(what));
  }
  function slideTo(what: Pane, ms = 300, ease: Ease = GLIDE) {
    const goal = PANES.indexOf(what);
    shows = what;
    if (side.at === goal && !side.moving) return void (sliding = false);
    both = sliding = true;
    side.to(goal, ms, ease, () => (sliding = false));
  }

  function movePanel(up: boolean, quick: boolean) {
    if (up) raised = true;
    const goal = up ? 1 : 0;
    const ms = (up ? 460 : 360) * Math.max(0.35, Math.sqrt(Math.abs(goal - shell.panel.at))) * (quick ? 0.62 : 1);
    shell.panel.to(goal, ms, quick ? OUT : GLIDE, () => {
      if (!up) raised = both = false;
    });
    if (up) nav.show("panel");
    else nav.close("panel");
  }
  function showPanel(what: Pane) {
    if (raised) slideTo(what);
    else lay(what);
    if (!panel) movePanel(true, false);
  }

  let begun = false;
  $effect(() => {
    const up = panel;
    const there = open;
    untrack(() => {
      if (!begun) {
        // A reload with it up, or the old address of the queue.
        shell.panel.set(up ? 1 : 0);
        raised = up;
      } else if (there && shell.panel.goal !== (up ? 1 : 0)) movePanel(up, false);
      begun = true;
    });
  });
  // The player took it along: it is down again once nobody sees it.
  $effect(() => {
    if (near || open) return;
    untrack(() => {
      shell.panel.set(0);
      raised = both = false;
    });
  });

  /* ---- The focus ---- */

  // It comes along into the player, and from there into the queue, and goes back to what opened them.
  let opener: HTMLElement | null = null;
  let raiser: HTMLElement | null = null;
  let was = { open: false, up: false };
  /// Waits until what comes up is there: what is hidden can't have the focus, and no frame on the way has time for it.
  let arrive: (() => void) | null = null;
  function arrived() {
    if (!arrive || shell.player.at < 1 || shell.panel.at !== shell.panel.goal) return;
    const go = arrive;
    arrive = null;
    go();
  }
  $effect(() => {
    const now = { open, up: open && panel };
    untrack(() => {
      const [from, ring] = [holder(), ringed()];
      if (now.open && !was.open) opener = from;
      if (now.up && !was.up) raiser = was.open ? from : null;
      const lowered = was.up && !now.up;
      arrive = null;
      if (now.open) {
        arrive = () => {
          const to = now.up ? seg?.querySelector<HTMLElement>("[aria-pressed=true]") : lowered ? (raiser ?? close) : close;
          if (adrift() || holder() === from) focusOn(to, ring);
        };
        arrived();
      } else if (was.open && adrift()) focusOn(opener, ring);
      was = now;
    });
  });

  /* ---- Fingers ---- */

  /// The one that shows has nothing above it: a new finger down on it takes it down to the cover (RM2-D37).
  let atTop = $state(false);
  function look() {
    const list = panes?.children[PANES.indexOf(shows)]?.querySelector(".scroller");
    atTop = !!list && list.scrollTop < 1;
  }
  $effect(() => {
    void [panes, shows, raised, both];
    untrack(look);
  });

  /// At the end of the queue the PC decides what the key does.
  function goOn() {
    if (!skip(remote, 1)) run(api.next());
  }

  function zoneOf(start: Element): Zone | null {
    // What is typed in or carries a row has the finger to itself.
    if (start.closest("input, .handle")) return null;
    if (panel && start.closest(".panel")) {
      look();
      return atTop ? "listTop" : "list";
    }
    if (panel) return start.closest(".low") ? "listKeys" : "parked";
    if (start.closest(".seek")) return "seek";
    if (start.closest(".next")) return "next";
    return "cover";
  }

  let mode: Move | "volume" | null = null;
  let opened = 0;
  let turn: Turn | null = null;
  let level = 0;
  /// The finger rests on the outer part: the line shows that it can turn.
  let resting: ReturnType<typeof setTimeout> | null = null;
  let downAt = 0;

  const beside = (x: number, y: number) => [x - place.x, y - place.y] as const;
  const onDeck = (start: Element) => !panel && start.closest(".deck, .over") !== null;

  function stopResting() {
    if (resting) clearTimeout(resting);
    resting = null;
  }
  function pressed(event: PointerEvent) {
    if (!event.isPrimary || !(event.target instanceof Element)) return;
    downAt = event.timeStamp;
    if (volume.fixed || !onDeck(event.target)) return;
    if (!canTurn(...beside(event.clientX, event.clientY), place.size, sleeve)) return;
    stopResting();
    resting = setTimeout(() => {
      resting = null;
      volume.show(0, volume.keys);
    }, 150);
  }
  function released() {
    if (resting) return stopResting();
    // It rested and did nothing.
    if (volume.line && !volume.keys && mode === null) volume.show(700);
  }
  /// A tap on the cover brings −, + and mute, and puts them away.
  function tapped(event: MouseEvent) {
    if (!onCover(...beside(event.clientX, event.clientY), place.size, sleeve)) return;
    const long = downAt > 0 && event.timeStamp - downAt > 320;
    downAt = 0;
    if (long) return;
    if (volume.fixed) {
      volume.show(KEYS_MS);
      volume.sayFixed();
    } else if (volume.keys) volume.hide();
    else volume.show(KEYS_MS, true);
  }

  const fingers: Drags = {
    claim(finger, start) {
      stopResting();
      const zone = zoneOf(start);
      if (!zone || !finger.axis) return false;
      const [x, y] = beside(finger.x0, finger.y0);
      if (zone === "cover" && onDeck(start) && canTurn(x, y, place.size, sleeve)) {
        const [dx, dy] = [finger.x - finger.x0, finger.y - finger.y0];
        if (isTurn(x, y, dx, dy, finger.t - finger.t0, volume.line)) {
          if (volume.fixed) {
            volume.show(1000);
            volume.sayFixed();
            return false;
          }
          mode = "volume";
          turn = new Turn(place.size, ...beside(finger.x, finger.y));
          level = volume.level;
          volume.show();
          return true;
        }
      }
      mode = meaning(zone, finger.axis, finger.sign, { lone: false, onTab: false });
      if (scrolls && finger.axis === "y" && start.closest(".face")) mode = null;
      if (mode === null) return false;
      volume.hide();
      if (mode === "player") {
        shell.player.stop();
        opened = shell.player.at;
      } else if (mode === "panel") {
        shell.panel.stop();
        opened = shell.panel.at;
        if (!raised) {
          lay("queue");
          raised = true;
        }
      } else if (mode === "pane") {
        side.stop();
        opened = side.at;
        both = sliding = true;
        // Its first frame already has the other one beside it.
        flushSync();
      } else if (mode === "skip") {
        record?.grab();
        shell.slid.stop();
        opened = shell.slid.at;
      }
      return true;
    },
    drag(finger) {
      const { width, height, base } = shell.room;
      if (mode === "player") {
        shell.player.set(clamp(opened - finger.dy / (base + bottom(width, { away: shell.away.at }).glass.y)));
      } else if (mode === "panel") {
        shell.panel.set(clamp(opened - finger.dy / (height * PANEL_TRAVEL)));
      } else if (mode === "pane") {
        const to = opened - finger.dx / (sheet?.clientWidth || width);
        // Beyond either of them it only gives a little.
        side.set(clamp(to) + (to - clamp(to)) * 0.2);
      } else if (mode === "skip") {
        shell.slid.set(opened + finger.dx);
      } else if (mode === "volume" && turn) {
        const was = Math.floor(level * 10);
        level = clamp(level + turn.to(...beside(finger.x, finger.y)));
        volume.set(level, false);
        // A tick every tenth, where the phone can.
        if (Math.floor(level * 10) !== was) navigator.vibrate?.(6);
      }
    },
    end(finger, time, lifted) {
      const was = mode;
      mode = null;
      const speed = finger.speed("y", time);
      const quick = Math.abs(speed) >= 0.35;
      if (was === "player") onsettle(!lifted || endsOpen(shell.player.at, speed), quick);
      else if (was === "panel") movePanel(lifted ? endsOpen(shell.panel.at, speed) : opened > 0.5, quick);
      else if (was === "pane") {
        const wide = sheet?.clientWidth || shell.room.width;
        const way = lifted ? swiped(tabRule(wide), finger.dx, finger.speed("x", time)) : 0;
        const to = clamp(PANES.indexOf(shows) - way);
        slideTo(PANES[to], Math.max(140, 300 * Math.sqrt(Math.abs(to - side.at))), OUT);
      } else if (was === "volume") {
        turn = null;
        volume.set(level);
        volume.show(1000);
      } else if (was === "skip") {
        const way: Way | 0 = lifted ? swiped(SWIPES.cover, finger.dx, finger.speed("x", time)) : 0;
        const to = way ? skip(remote, way) : false;
        if (way && to) record?.roll(way, typeof to === "object", true);
        else shell.slid.to(0, 260);
      }
    },
  };
  const held: Drags = $derived({ ...fingers, asks: open && panel && atTop });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  class="player"
  class:sleeve
  class:loud={volume.line}
  class:fixed={volume.fixed}
  aria-label={t("np.label")}
  inert={!open || nav.has("sheet")}
  use:drags={held}
  onpointerdown={pressed}
  onpointerup={released}
  onpointercancel={released}
>
  <div class="pane" bind:this={pane}>
    <div class="ground" bind:this={ground}><Backdrop cover={current?.cover ?? null} hidden={!open && !near} /></div>

    <header bind:this={top}>
      <button
        class="icon-btn"
        bind:this={close}
        aria-label={panel ? t("player.back") : t("player.close")}
        onclick={() => nav.close(panel ? "panel" : "player")}
      >
        <Icon name="chevron-down" size={24} />
      </button>
      {#if drawn && playback}
        <button
          class="where"
          aria-label={t("where.now", { place: places.now })}
          aria-describedby="player-quality"
          onclick={() => places.open()}
        >
          <b>
            <Icon name={places.player === null ? "speaker" : "cast"} size={15} />
            <span class="ellipsis">{places.now}</span>
            <Icon name="chevron-down" size={15} />
          </b>
          <span class="what" id="player-quality">
            {#if badges?.label}<span class="tier">{badges.label}</span>{/if}
            {#if badges?.detail}<span>{badges.detail}</span>{/if}
            {#if playback.bitPerfect}<span class="tier">{t("np.bitPerfect")}</span>{/if}
            {#each playback.dspStages as stage (stage)}<span>{stage}</span>{/each}
          </span>
        </button>
      {/if}
      {#if drawn && current}
        <button class="icon-btn" aria-label={t("np.more")} onclick={more}><Icon name="ellipsis" size={22} /></button>
      {/if}
    </header>

    {#if drawn && !current}
      <div class="empty">
        <Icon name="disc-3" size={40} />
        <p>{t("np.nothing")}</p>
        <a class="pill primary" href="#/home">{t("np.browse")}</a>
        <a class="pill" href="#/explore">{t("feed.explore")}</a>
      </div>
    {:else if drawn && current}
      <div class="face" class:scrolls bind:this={face} inert={panel} onscroll={measure}>
        <div class="deck" bind:this={deck}>
          <svg class="ring" bind:this={ring} aria-hidden="true">
            <path class="whole" d={linePath(place.size, sleeve)} />
            <path class="level" bind:this={line} d={linePath(place.size, sleeve)} />
            <circle r="6" />
          </svg>
          <div
            class="turner"
            style:width={`${place.size + 28}px`}
            role="slider"
            tabindex="0"
            aria-label={volume.fixed ? t("np.volumeFixedShort") : t("volume.label")}
            aria-disabled={volume.fixed || undefined}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={volume.percent}
            aria-valuetext={`${volume.percent}%`}
            onclick={tapped}
            onkeydown={volumeKey}
            onfocus={focused}
            onblur={blurred}
          ></div>
        </div>

        <div class="meta" use:comes={[0.62, 0.96]}>
          {#key current.trackId}
            <div class="titles" in:fade={{ duration: motion(240) }}>
              <h1><span class="ellipsis">{current.title}</span>{#if current.explicit}<span class="badge">{t("np.explicitBadge")}</span>{/if}</h1>
              <p class="ellipsis">
                {#if artist}
                  <a href={hrefFor(artist)}>{current.artist}</a>
                {:else}
                  <span>{current.artist}</span>
                {/if}
                {#if current.album}
                  <span class="muted"> · </span>
                  {#if album}
                    <a class="muted" href={hrefFor(album)}>{current.album}</a>
                  {:else}
                    <span class="muted">{current.album}</span>
                  {/if}
                {/if}
              </p>
            </div>
          {/key}
          <button
            class="icon-btn fill"
            class:on={favorite}
            aria-pressed={favorite}
            aria-label={favorite ? t("np.unfavorite") : t("np.favorite")}
            onclick={() => {
              heartFx = toggledFx(heartFx, favorite);
              void actions.heart({ kind: "track", ref: current.trackId });
            }}
          >
            <FavoriteHeart size={24} fx={heartFx} />
          </button>
        </div>

        {#if places.player !== null}
          <div class="casting" use:comes={[0.52, 0.9]}>
            <Icon name="cast" size={18} />
            <span class="ellipsis" role="status">{t("cast.playingOn", { device: places.player })}</span>
            <button
              class="pill"
              aria-label={t("cast.stopNamed", { device: places.player })}
              onclick={() => void places.stopCast()}
            >{t("cast.stop")}</button>
          </div>
        {/if}

        <div use:comes={[0.44, 0.82]}><SeekLine seen={near || open} /></div>

        <div class="transport" use:comes={[0.2, 0.6]}>
          <button
            class="icon-btn"
            class:on={playback?.shuffle}
            aria-pressed={playback?.shuffle ?? false}
            aria-label={t("np.shuffle")}
            onclick={() => run(api.setShuffle(!playback?.shuffle))}
          >
            <Icon name="shuffle" size={22} />
          </button>
          <button class="key round big" aria-label={t("np.previous")} onclick={() => run(api.prev())}>
            <Icon name="skip-back-solid" size={25} />
          </button>
          <button
            class="key primary round play"
            aria-label={playing ? t("np.pause") : t("np.play")}
            onclick={() => run(api.playPause())}
          >
            <Icon name={playing ? "pause" : "play"} size={32} />
          </button>
          <button class="key round big" aria-label={t("np.next")} onclick={goOn}>
            <Icon name="skip-forward-solid" size={25} />
          </button>
          <button
            class="icon-btn"
            class:on={playback?.repeat !== "off"}
            aria-label={t("np.repeat", { mode: playback?.repeat ?? "off" })}
            onclick={() => run(api.setRepeat(nextRepeat(playback?.repeat ?? "off")))}
          >
            <Icon name={playback?.repeat === "one" ? "repeat-1" : "repeat"} size={22} />
          </button>
        </div>

        {#if store.playbackError}
          <div class="error" role="alert" use:comes={[0.16, 0.55]}>
            <Icon name="alert-triangle" size={18} />
            <span>{store.playbackError}</span>
            {#if store.retryable}
              <button class="pill" onclick={() => run(api.retry())}>{t("common.retry")}</button>
            {/if}
          </div>
        {/if}

        <div class="foot" use:comes={[0.12, 0.5]}>
          <button
            class="key next"
            aria-label={next ? t("next.open", { title: next.title }) : t("next.openEnd")}
            onclick={() => showPanel("queue")}
          >
            {#if following !== null}<Art src={art(next?.cover, 80)} size={38} />{/if}
            <span class="text">
              <small class="muted ellipsis">{t("next.label")}</small>
              <b class="ellipsis">{following === null ? t("next.end") : (next?.title ?? t("common.loading"))}</b>
            </span>
          </button>
          <button class="key words" onclick={() => showPanel("lyrics")}>{t("np.lyrics")}</button>
          <button
            class="key round moon"
            class:on={timer.on}
            aria-label={t("sleep.title")}
            aria-describedby="player-sleep"
            onclick={() => timer.open()}
          >
            <Icon name="moon" size={timer.left ? 14 : 20} />
            {#if timer.left}<small aria-hidden="true">{timer.left}</small>{/if}
          </button>
          <span id="player-sleep" hidden>{timer.says}</span>
        </div>
      </div>

      <div class="parked" bind:this={bar} inert={!panel}>
        <i class="spot" bind:this={spot}></i>
        <span class="text">
          <b class="ellipsis">{current.title}</b>
          <small class="muted ellipsis">{current.artist}</small>
        </span>
        <button
          class="key primary round play"
          aria-label={playing ? t("np.pause") : t("np.play")}
          onclick={() => run(api.playPause())}
        >
          <Icon name={playing ? "pause" : "play"} size={20} />
        </button>
        <button class="key round" aria-label={t("np.next")} onclick={goOn}>
          <Icon name="skip-forward-solid" size={20} />
        </button>
      </div>

      <!-- What chooses between the two comes first for a keyboard, and lies at the bottom, where the thumb is. -->
      <div class="low" bind:this={low} inert={!panel}>
        <div class="seg glass" bind:this={seg} role="group" aria-label={t("player.panel")}>
          <i class="plate" bind:this={plate}></i>
          <button aria-pressed={shows === "queue"} onclick={() => slideTo("queue")}>{t("tab.queue")}</button>
          <button aria-pressed={shows === "lyrics"} onclick={() => slideTo("lyrics")}>{t("np.lyrics")}</button>
        </div>
        {#if shows === "queue" || sliding}
          <div class="tools glass" bind:this={tools} inert={shows !== "queue"}>
            <button
              class="icon-btn"
              aria-label={t("queue.more")}
              disabled={!playback?.queueLen}
              onclick={() => actions.openQueue((playback?.currentIndex ?? -1) + 1 < (playback?.queueLen ?? 0))}
            >
              <Icon name="ellipsis" size={22} />
            </button>
            <button class="icon-btn" aria-label={t("queue.showCurrent")} onclick={() => queue?.showCurrent()}>
              <Icon name="circle-dot" size={21} />
            </button>
          </div>
        {:else if !follows}
          <button class="key follow" onclick={() => (follows = true)}>
            <Icon name="audio-lines" size={18} />
            {t("lyrics.follow")}
          </button>
        {/if}
      </div>

      <div class="panel" bind:this={sheet} inert={!panel} onscrollcapture={look}>
        <div class="panes" bind:this={panes}>
          <div class="one" class:off={shows !== "queue" && !sliding} inert={shows !== "queue"}>
            {#if raised && (shows === "queue" || both)}<QueuePanel bind:this={queue} />{/if}
          </div>
          <div class="one" class:off={shows !== "lyrics" && !sliding} inert={shows !== "lyrics"}>
            {#if raised && (shows === "lyrics" || both)}
              <Lyrics track={current} seen={shows === "lyrics" || sliding} bind:follows />
            {/if}
          </div>
        </div>
      </div>
    {/if}
  </div>

  {#if current}<Record bind:this={record} track={current} big={near || open} {volume} />{/if}

  <!-- Over the cover, which lies over the rest of the player. -->
  {#if volume.keys && !volume.fixed}
    <div class="over" style:translate={middle} transition:fade={{ duration: motion(200) }}>
      <button class="key round" style:translate={`${-keys.x}px ${keys.y}px`} aria-label={t("volume.quieter")} onclick={() => press("quieter")}>
        <Icon name="minus" size={20} />
      </button>
      <!-- What it says is on the cover's label under it. -->
      <button class="mute" aria-label={volume.percent === 0 ? t("np.unmute") : t("np.mute", { percent: volume.percent })} onclick={() => press("mute")}></button>
      <button class="key round" style:translate={`${keys.x}px ${keys.y}px`} aria-label={t("volume.louder")} onclick={() => press("louder")}>
        <Icon name="plus" size={20} />
      </button>
    </div>
  {/if}
</section>

<style>
  /* No layer of its own: the cover lies between the pane and what lies over the cover. */
  .pane {
    position: fixed;
    inset: 0;
    z-index: 30;
    overflow: hidden;
    visibility: hidden;
    touch-action: none;
    will-change: clip-path;
  }
  /* What fades or rises while it opens is a layer of its own meanwhile: no frame has to be painted. */
  .pane:global(.moving) > *,
  .pane:global(.moving) .face > * {
    will-change: opacity, transform;
  }
  .pane:global(.moving) > .low {
    will-change: transform;
  }
  .ground {
    position: absolute;
    inset: 0;
  }
  header,
  .face,
  .parked,
  .panel,
  .low {
    --over: env(safe-area-inset-top);
    position: absolute;
    left: 0;
    right: 0;
    max-width: 560px;
    margin: 0 auto;
  }
  header {
    top: var(--over);
    z-index: 1;
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) 44px;
    align-items: center;
    justify-items: center;
    height: calc(56px + 50px * var(--large, 0));
    padding: 4px 8px 0;
  }
  header .icon-btn {
    color: var(--text);
  }
  .where {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    min-height: 44px;
    max-width: 100%;
    padding: 2px 10px;
    border-radius: 12px;
  }
  .where b {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    font-size: 14px;
    font-weight: 650;
    line-height: 1.35;
  }
  .where b :global(svg) {
    flex: none;
  }
  .where b :global(svg:last-child) {
    color: var(--text-muted);
  }
  /* What it plays, in as many of two lines as it needs. */
  .what {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    max-height: calc(32px + 32px * var(--large, 0));
    overflow: hidden;
    font-size: 12px;
    line-height: calc(4 / 3);
    color: var(--text-muted);
  }
  .what > span {
    white-space: nowrap;
  }
  /* After each, so that a second line does not begin with one. */
  .what > span:not(:last-child)::after {
    content: "·";
    margin: 0 5px;
    color: var(--text-muted);
    font-weight: 400;
  }
  .tier {
    font-weight: 700;
    letter-spacing: 0.03em;
    color: var(--quality-tier);
  }
  /* The cover takes what the controls leave, so none of them ends up off the screen on a short phone. */
  .face {
    top: calc(56px + 50px * var(--large, 0) + var(--over));
    bottom: 0;
    display: flex;
    flex-direction: column;
    padding: 0 var(--remote-gutter) calc(14px + env(safe-area-inset-bottom));
    overflow: hidden;
  }
  .face.scrolls {
    overflow-y: auto;
    touch-action: pan-y;
  }
  .face > * {
    flex: none;
  }
  .face > .deck {
    position: relative;
    flex: 1 1 0;
    min-height: 120px;
    margin: 0 -1px;
  }
  .ring {
    position: absolute;
    left: 50%;
    top: 50%;
    width: 1px;
    height: 1px;
    overflow: visible;
    opacity: 0;
    transition: opacity 0.3s linear 0.22s;
  }
  .ring path {
    fill: none;
    stroke-width: 0;
    stroke-linecap: round;
    transition: stroke-width 0.5s var(--ease-in-out);
  }
  .ring .whole {
    stroke: color-mix(in srgb, var(--text) 24%, transparent);
  }
  .ring .level {
    stroke: var(--accent);
  }
  .ring circle {
    fill: var(--accent);
    translate: var(--end, 0 0);
    scale: 0;
    transition: scale 0.4s var(--ease-in-out);
    filter: drop-shadow(0 1px 2px rgb(var(--drop-ink) / calc(0.5 * var(--drop-depth))));
  }
  .loud .ring {
    opacity: 1;
    transition: opacity 0.1s linear;
  }
  .loud .ring * {
    transition-duration: 0.18s;
  }
  .loud .ring .whole {
    stroke-width: 1.5;
  }
  .loud .ring .level {
    stroke-width: 3;
  }
  .loud .ring circle {
    scale: 1;
  }
  .fixed .ring .level {
    stroke: color-mix(in srgb, var(--text) 45%, transparent);
  }
  .fixed .ring circle {
    visibility: hidden;
  }
  .turner {
    position: absolute;
    left: 50%;
    top: 50%;
    aspect-ratio: 1;
    border-radius: 50%;
    translate: -50% -50%;
    touch-action: none;
  }
  .sleeve .turner {
    border-radius: 18px;
  }
  .turner:focus-visible {
    border-radius: 50%;
  }
  .sleeve .turner:focus-visible {
    border-radius: 18px;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    padding-top: 6px;
  }
  .titles {
    flex: 1;
    min-width: 0;
  }
  h1 {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 25px;
    line-height: 1.2;
  }
  h1 .badge {
    flex: none;
    letter-spacing: 0;
  }
  .titles p {
    margin: 2px 0 0;
  }
  .meta .icon-btn {
    margin-right: -8px;
    color: var(--text);
  }
  .meta .icon-btn.on {
    color: var(--accent);
  }
  .casting,
  .error {
    display: flex;
    align-items: center;
    gap: 8px;
    border-radius: var(--radius-control);
  }
  .casting {
    margin-top: 8px;
    padding: 4px 4px 4px 12px;
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    font-weight: 600;
  }
  .casting :global(svg) {
    flex: none;
    color: var(--accent);
  }
  .casting span {
    flex: 1;
    min-width: 0;
  }
  .error {
    margin-bottom: 10px;
    padding: 6px 6px 6px 12px;
    border: 1px solid color-mix(in srgb, var(--danger) 45%, transparent);
    color: var(--danger);
  }
  .error span {
    flex: 1;
  }
  .transport {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 6px -6px 10px;
  }
  /* On: the accent and the dot that the desktop's bar has. */
  .transport .icon-btn {
    position: relative;
  }
  .transport .icon-btn::after {
    content: "";
    position: absolute;
    left: 50%;
    bottom: 4px;
    width: 4px;
    height: 4px;
    margin-left: -2px;
    border-radius: 50%;
    background: var(--accent);
    transform: scale(0);
    transition: transform var(--dur-micro) var(--ease-enter);
  }
  .transport .icon-btn.on::after {
    transform: none;
  }
  .transport .big {
    width: 54px;
    height: 54px;
  }
  .transport .play {
    width: 72px;
    height: 72px;
    box-shadow:
      var(--remote-key-lift),
      0 10px 24px color-mix(in srgb, var(--accent) 30%, transparent);
  }
  .play :global(svg *) {
    fill: currentColor;
  }
  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .next {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    height: calc(54px + 16px * var(--large, 0));
    padding: 0 12px 0 8px;
    border-radius: 14px;
    text-align: left;
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .text b {
    font-size: 14px;
    font-weight: 600;
    line-height: 1.3;
  }
  .text small {
    font-size: 12px;
    line-height: 1.25;
  }
  .words {
    flex: none;
    height: var(--remote-touch);
    padding: 0 16px;
    border-radius: 999px;
    font-size: 14px;
    font-weight: 650;
  }
  .moon {
    color: var(--text-muted);
  }
  /* What is left stands under the moon. */
  .moon.on {
    align-content: center;
    gap: 1px;
    color: var(--accent);
  }
  .moon small {
    font-size: 11px;
    font-weight: 700;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  .empty {
    position: absolute;
    inset: 56px 0 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    padding: 80px 24px;
    color: var(--text-muted);
    text-align: center;
  }
  .parked {
    top: calc(60px + 50px * var(--large, 0) + var(--over));
    display: flex;
    align-items: center;
    gap: 8px;
    height: calc(60px + 18px * var(--large, 0));
    padding: 0 12px 0 16px;
    visibility: hidden;
  }
  /* The cover comes here. */
  .spot {
    flex: none;
    width: 52px;
    height: 52px;
    margin-right: 8px;
  }
  .parked .text b {
    font-size: 16px;
    font-weight: 700;
  }
  .parked .text small {
    font-size: 13px;
  }
  .panel {
    top: calc(124px + 68px * var(--large, 0) + var(--over));
    bottom: 0;
    /* What the keys over the lists' lower end take (measured). */
    --keys: calc(64px + env(safe-area-inset-bottom));
    visibility: hidden;
    overflow: clip;
  }
  .panes {
    display: flex;
    width: 200%;
    height: 100%;
  }
  .one {
    flex: none;
    width: 50%;
    height: 100%;
  }
  .one.off {
    visibility: hidden;
  }
  /* From the right, where the thumb is; what has no room goes up into a second row. */
  .low {
    bottom: 0;
    z-index: 1;
    display: flex;
    flex-flow: row-reverse wrap-reverse;
    align-items: center;
    gap: 8px;
    padding: 0 10px calc(10px + env(safe-area-inset-bottom));
    visibility: hidden;
    pointer-events: none;
  }
  .low > * {
    pointer-events: auto;
  }
  /* The lists go out under the keys, so that no halves of rows stand between them. A shade that lies still, and no mask:
     Firefox draws all of a masked list again for every frame of its scrolling, and made half as many of them. */
  .low::before {
    content: "";
    position: absolute;
    left: 50%;
    top: -46px;
    bottom: 0;
    z-index: -1;
    width: 100vw;
    translate: -50% 0;
    background: linear-gradient(
      0deg,
      color-mix(in srgb, var(--remote-shade) 94%, transparent) 12px,
      color-mix(in srgb, var(--remote-shade) 80%, transparent) calc(100% - 66px),
      color-mix(in srgb, var(--remote-shade) 44%, transparent) calc(100% - 36px),
      transparent
    );
  }
  .tools,
  .seg {
    --fill: var(--remote-glass-words);
    position: relative;
    display: flex;
    flex: none;
    height: 54px;
    max-width: 100%;
    /* With the glass's own edge of 1: 4 on every side of the plate. */
    padding: 3px;
    border-radius: 999px;
  }
  .seg .plate {
    position: absolute;
    left: 0;
    top: 3px;
    bottom: 3px;
    border-radius: 999px;
  }
  .seg button {
    position: relative;
    min-width: 0;
    height: 100%;
    padding: 0 calc(18px - 9px * var(--large, 0));
    font-size: 14px;
    font-weight: 650;
    color: var(--text-soft);
    transition: color var(--dur-state) var(--ease-enter);
  }
  .seg button[aria-pressed="true"] {
    color: var(--text);
  }
  .seg button:focus-visible,
  .tools .icon-btn:focus-visible {
    border-radius: 999px;
    outline-offset: -4px;
  }
  .tools {
    align-items: center;
  }
  .tools .icon-btn {
    width: 46px;
    height: 46px;
    color: var(--text);
  }
  .follow {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 54px;
    padding: 0 18px;
    border-radius: 999px;
    white-space: nowrap;
    font-size: 14px;
    font-weight: 650;
    background: linear-gradient(var(--surface-key), var(--surface-key)), var(--remote-glass-solid);
  }
  .follow :global(svg) {
    color: var(--accent);
  }
  /* A point at the cover's middle, that the keys are placed from. */
  .over {
    position: fixed;
    left: 0;
    top: 0;
    z-index: 32;
    width: 0;
    height: 0;
  }
  .over button {
    position: absolute;
    left: -22px;
    top: -22px;
    touch-action: none;
  }
  .over .key {
    background: linear-gradient(var(--surface-key), var(--surface-key)), var(--remote-glass-solid);
  }
  .over .mute {
    left: -38px;
    top: -38px;
    width: 76px;
    height: 76px;
    border-radius: 50%;
  }
  .over .mute:focus-visible {
    border-radius: 50%;
  }
  @media (max-width: 339px) {
    .words {
      padding: 0 12px;
    }
    /* Two long words, and still the keys beside them. */
    .seg button {
      padding: 0 calc(11px - 4px * var(--large, 0));
    }
  }
  /* A phone on its side: the cover beside the controls. */
  @media (orientation: landscape) and (max-height: 520px) {
    header,
    .face,
    .parked,
    .panel,
    .low {
      max-width: 860px;
    }
    .face {
      display: grid;
      grid-template-columns: minmax(0, 0.8fr) minmax(0, 1fr);
      column-gap: 20px;
      align-content: center;
    }
    .face > * {
      grid-column: 2;
    }
    .face > .deck {
      grid-column: 1;
      grid-row: 1 / span 6;
      min-height: 0;
      height: calc(100dvh - 56px - 14px);
    }
  }
</style>
