<script lang="ts">
  import type { SourceActivity, SourceState } from "../api";
  import { appearance } from "../appearance.svelte";
  import { i18n, t, type MessageKey } from "../i18n.svelte";

  let {
    state,
    message,
    activity,
  }: { state: SourceState; message?: string; activity?: SourceActivity } = $props();

  /// One literal key per state, so the typed `t()` checks every one of them.
  const STATE_LABEL: Record<SourceState, MessageKey> = {
    ready: "source.state.ready",
    needs_setup: "source.state.needs_setup",
    signed_out: "source.state.signed_out",
    offline: "source.state.offline",
    unavailable: "nav.source.unavailable",
    error: "nav.source.error",
    disabled: "source.state.disabled",
  };

  const label = $derived(t(STATE_LABEL[state]));

  /// What the source is doing (`none` shows nothing), with its progress as a fraction, or
  /// `null` while the size of the work is not known yet (a scan still finding files, the
  /// index pass). Only this chip reads the activity, so a scan's ticks re-render this pill
  /// and nothing that lists sources.
  const doing = $derived.by((): { text: string; progress: number | null } | null => {
    if (activity === undefined) return null;
    if (activity.kind === "scanning") {
      if (activity.total === 0) return { text: t("source.activity.finding"), progress: null };
      const progress = Math.min(1, activity.done / activity.total);
      return { text: t("source.activity.scanningPercent", { progress }), progress };
    }
    if (activity.kind === "indexing") {
      return { text: t("source.activity.indexing", { count: activity.count }), progress: null };
    }
    if (activity.kind === "analysing") {
      if (activity.total === 0) return null;
      const progress = Math.min(1, activity.done / activity.total);
      return { text: t("source.activity.analysingPercent", { progress }), progress };
    }
    return null;
  });

  /// Two looks for the work (the owner, 2026-12-05): Rack turns the state dot into a progress
  /// ring with the bare percentage beside it; the other modes fill the pill like water
  /// behind the sentence ("Scanning 42%").
  const ring = $derived(appearance.scanRing);

  /// A ready source at work shows only the work: its colour already says it is ready. Any
  /// other state keeps its label, and the work follows it.
  const showLabel = $derived(doing === null || state !== "ready");

  /// The state dot gives way to the ring, and to the water while a ready source works.
  const showDot = $derived(doing === null || (!ring && state !== "ready"));

  /// The visible text of the work: the ring's percentage is a number on its own (the
  /// sentence stays the accessible name); unknown work keeps its sentence.
  const percent = $derived(new Intl.NumberFormat(i18n.locale, { style: "percent" }));
  const doingText = $derived(
    doing === null ? null : ring && doing.progress !== null ? percent.format(doing.progress) : doing.text,
  );

  /// The ring's arc: r = 4.75 in a 12px box.
  const CIRCUMFERENCE = 2 * Math.PI * 4.75;

  /// The accessible name: the detail when there is one (with the state), else what the source
  /// is doing, else the state. One message per shape, so no translated fragments are joined.
  const name = $derived(
    message ? t("source.state.withMessage", { state: label, message }) : (doing?.text ?? label),
  );
</script>

<span
  class="source-chip"
  class:working={doing !== null}
  class:tide={doing !== null && !ring}
  data-state={state}
  title={message}
  role="img"
  aria-label={name}
>
  {#if doing !== null && !ring}
    <span
      class="water"
      class:unknown={doing.progress === null}
      style:width={doing.progress === null ? undefined : `${doing.progress * 100}%`}
      aria-hidden="true"
    >
      <svg class="edge" viewBox="0 0 6 20" preserveAspectRatio="none">
        <path d="M0 0 C5 3 1 7 5 10 C1 13 5 17 0 20 Z" />
      </svg>
    </span>
  {/if}
  {#if doing !== null && ring}
    <svg class="ring" class:unknown={doing.progress === null} viewBox="0 0 12 12" aria-hidden="true">
      <circle class="groove" cx="6" cy="6" r="4.75" />
      <circle
        class="arc"
        cx="6"
        cy="6"
        r="4.75"
        stroke-dasharray={`${CIRCUMFERENCE * (doing.progress ?? 0.3)} ${CIRCUMFERENCE}`}
      />
    </svg>
  {/if}
  {#if showDot}<span class="dot" aria-hidden="true"></span>{/if}
  {#if showLabel}<span class="label" aria-hidden="true">{label}</span>{/if}
  {#if doingText !== null}<span class="doing" aria-hidden="true">{doingText}</span>{/if}
</span>

<style>
  /* A source's state as a small pill: a dot in the state's colour, its label, and what the
     source is doing after it. It takes the section heading's place without its uppercase. */
  .source-chip {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    max-width: 100%;
    height: 20px;
    padding: 0 8px;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: 999px;
    background: var(--surface-2);
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: normal;
    text-transform: none;
    white-space: nowrap;
    transition: border-color 0.4s var(--ease-enter), color 0.4s var(--ease-enter);
  }
  /* The dot, label and text are positioned so they paint over the water. */
  .dot {
    position: relative;
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-muted);
  }
  .label,
  .doing {
    position: relative;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .doing {
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
  .source-chip[data-state="ready"] .dot {
    background: var(--success);
  }
  .source-chip[data-state="error"] .dot {
    background: var(--danger);
  }
  .source-chip[data-state="unavailable"] .dot,
  .source-chip[data-state="offline"] .dot,
  .source-chip[data-state="signed_out"] .dot,
  .source-chip[data-state="needs_setup"] .dot {
    background: var(--warning);
  }

  /* Tide (Atmosphere, Studio): the pill fills like water in the accent, its leading edge
     lapping. The rim takes the accent and the text comes up to full strength over it. */
  .tide {
    border-color: color-mix(in srgb, var(--accent) 35%, var(--line));
    color: var(--text);
  }
  .water {
    --water: color-mix(in srgb, var(--accent) 24%, transparent);
    position: absolute;
    inset: 0 auto 0 0;
    background: var(--water);
    transition: width 0.45s var(--ease-enter);
  }
  .edge {
    position: absolute;
    top: 0;
    right: -5px;
    width: 6px;
    height: 100%;
    fill: var(--water);
    /* Stepped, so the lap changes a dozen times a second, not every frame (WebView2 paints
       the whole page for any change). */
    animation: lap 2.4s steps(24) infinite;
  }
  @keyframes lap {
    50% {
      transform: translateY(-3px);
    }
  }
  /* Size not known yet: a band of water sweeps across instead of filling. */
  .water.unknown {
    width: 100%;
    background: linear-gradient(90deg, transparent, var(--water), transparent) -100% 0 / 50% 100% no-repeat;
    animation: sweep 1.8s steps(36) infinite;
  }
  .water.unknown .edge {
    display: none;
  }
  @keyframes sweep {
    to {
      background-position: 200% 0;
    }
  }

  /* Ring (Rack): the state dot grows into a progress ring in the accent (the lamp colour). */
  .ring {
    flex: none;
    width: 12px;
    height: 12px;
    transform: rotate(-90deg);
  }
  .ring circle {
    fill: none;
    stroke-width: 2;
  }
  .groove {
    stroke: var(--line);
  }
  .arc {
    stroke: var(--accent);
    stroke-linecap: round;
    transition: stroke-dasharray 0.45s var(--ease-enter);
  }
  .ring.unknown {
    animation: turn 1s steps(30) infinite;
  }
  @keyframes turn {
    from {
      transform: rotate(-90deg);
    }
    to {
      transform: rotate(270deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .water,
    .arc {
      transition: none;
    }
    .edge,
    .ring.unknown {
      animation: none;
    }
    .water.unknown {
      animation: none;
      background: var(--water);
      opacity: 0.6;
    }
  }

  /* The dot and the ring are the state's mark and are painted as a fill: in a contrast theme
     they take the text colour, since the system does not repaint a fill that is not a text
     colour. The water would sit under the text, so there it is a line along the bottom. */
  @media (forced-colors: active) {
    .dot {
      forced-color-adjust: none;
      background: CanvasText;
    }
    .ring {
      forced-color-adjust: none;
    }
    .groove {
      stroke: GrayText;
    }
    .arc {
      stroke: Highlight;
    }
    .water {
      forced-color-adjust: none;
      top: auto;
      height: 2px;
      background: Highlight;
    }
    .water.unknown {
      background: Highlight;
    }
    .edge {
      display: none;
    }
  }
</style>
