<script lang="ts">
  /// A thin progress bar. `value` is a fraction from 0 to 1; `null` is a task whose size is
  /// not known yet, drawn as a sliding segment (still, under reduced motion). `label` names
  /// it for assistive tech; leave it out where the text beside the bar already says it all
  /// (the bar is then hidden from them).
  let {
    value,
    label,
    height = 4,
  }: { value: number | null; label?: string; height?: number } = $props();

  const fraction = $derived(value === null ? null : Math.min(1, Math.max(0, value)));
</script>

<div
  class="bar"
  class:indeterminate={fraction === null}
  style:height="{height}px"
  role={label ? "progressbar" : undefined}
  aria-label={label}
  aria-hidden={label ? undefined : "true"}
  aria-valuemin={label ? 0 : undefined}
  aria-valuemax={label ? 100 : undefined}
  aria-valuenow={label && fraction !== null ? Math.round(fraction * 100) : undefined}
>
  <span class="fill" style:width={fraction === null ? undefined : `${fraction * 100}%`}></span>
</div>

<style>
  .bar {
    position: relative;
    width: 100%;
    overflow: hidden;
    border-radius: 999px;
    background: var(--line);
  }
  .fill {
    position: absolute;
    inset: 0 auto 0 0;
    border-radius: inherit;
    background: var(--accent);
    transition: width 0.3s var(--ease-enter);
  }
  .indeterminate .fill {
    width: 35%;
    animation: slide 1.4s ease-in-out infinite;
  }
  @keyframes slide {
    from {
      transform: translateX(-100%);
    }
    to {
      transform: translateX(290%);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .fill {
      transition: none;
    }
    .indeterminate .fill {
      animation: none;
      width: 100%;
      opacity: 0.45;
    }
  }
  /* The fill is the bar's state: a contrast theme draws it in the highlight colour. */
  @media (forced-colors: active) {
    .bar {
      forced-color-adjust: none;
      background: GrayText;
    }
    .fill {
      background: Highlight;
    }
  }
</style>
