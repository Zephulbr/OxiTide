/// Svelte transition durations that honour `prefers-reduced-motion` (the CSS
/// side does this through the shared `--dur-*` tokens).
export function motion(ms: number): number {
  if (typeof window === "undefined" || !window.matchMedia) return ms;
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : ms;
}
