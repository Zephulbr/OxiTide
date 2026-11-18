<script lang="ts">
  import type { SourceActivity, SourceState } from "../api";
  import { t, type MessageKey } from "../i18n.svelte";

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

  /// What the source is doing beside its state (`none` shows nothing). Only this chip reads
  /// the activity, so a scan's ticks re-render this pill and nothing that lists sources.
  const doing = $derived.by(() => {
    if (activity === undefined) return null;
    if (activity.kind === "scanning") {
      return t("source.activity.scanning", { done: activity.done, total: activity.total });
    }
    if (activity.kind === "indexing") return t("source.activity.indexing", { count: activity.count });
    if (activity.kind === "analysing") {
      return t("source.activity.analysing", { done: activity.done, total: activity.total });
    }
    return null;
  });

  /// The accessible name: the detail when there is one (with the state), else what the source
  /// is doing, else the state. One message per shape, so no translated fragments are joined.
  const name = $derived(
    message ? t("source.state.withMessage", { state: label, message }) : (doing ?? label),
  );
</script>

<span class="source-chip" data-state={state} title={message} role="img" aria-label={name}>
  <span class="dot" aria-hidden="true"></span>
  <span class="label" aria-hidden="true">{label}</span>
  {#if doing}<span class="doing" aria-hidden="true">{doing}</span>{/if}
</span>

<style>
  /* A source's state as a small pill: a dot in the state's colour, its label, and what the
     source is doing after it. It takes the section heading's place without its uppercase. */
  .source-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    max-width: 100%;
    height: 20px;
    padding: 0 8px;
    border: 1px solid var(--line);
    border-radius: 999px;
    background: var(--surface-2);
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: normal;
    text-transform: none;
    white-space: nowrap;
  }
  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-muted);
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .doing {
    flex: none;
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
  /* The dot is the state's mark and is painted as a fill: in a contrast theme it takes the
     text colour, since the system does not repaint a fill that is not a text colour. */
  @media (forced-colors: active) {
    .dot {
      forced-color-adjust: none;
      background: CanvasText;
    }
  }
</style>
