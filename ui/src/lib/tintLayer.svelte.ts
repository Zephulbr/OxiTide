import { untrack } from "svelte";
import type { CoverPalette, TintColor } from "./api";
import { appearance } from "./appearance.svelte";
import { coverPalette } from "./coverPalettes";
import { tintFor } from "./glassTint";
import type { Player } from "./player.svelte";

/// Glass's tint: one fixed layer under everything (`#tint` in index.html, so it is there from the
/// first frame and in every view, sign-in included). Its colour glides with the cover; its amount
/// is its opacity, which `appearance` writes. A layer of its own keeps the glide from repainting
/// the page. `--glass-tint` gives the same colour to what the floating panels' dim is mixed from
/// (glass.css); it changes at once, and only the small dimmed part of a panel shows that.
let palette = $state.raw<CoverPalette | null>(null);
/// Settings' pictures on the page that draw the tint: they need the cover's colour in any mode.
let pictures = $state(0);

export const tintLayer = {
  /// The tint as a CSS colour, for Settings' pictures.
  color(kind: TintColor, alpha: number): string {
    return tintFor(kind, palette, appearance.resolvedTheme, alpha) ?? "var(--bg)";
  },
  /// Keeps the cover's colour known while a picture shows it; returns the way to stop.
  watch(): () => void {
    const step = (by: number) => untrack(() => (pictures += by));
    step(1);
    return () => void step(-1);
  },
};

export function createTintLayer(player: Player) {
  const cover = $derived(player.state.current?.cover ?? null);
  const theme = $derived(appearance.resolvedTheme);
  const glass = $derived(appearance.material !== null);
  const needed = $derived((glass || pictures > 0) && appearance.glass.tint_color !== "room");

  // Without a track or a picture the last colour stays, as the accent does (owner, 2026-10-02).
  $effect(() => {
    if (!needed || !cover) return;
    let current = true;
    coverPalette(cover, theme, glass).then(
      (next) => {
        if (current) palette = next;
      },
      () => {},
    );
    return () => (current = false);
  });

  let drawn: "dark" | "light" | null = null;
  $effect(() => {
    if (!glass) return;
    const layer = document.getElementById("tint");
    if (!layer) return;
    const color = tintFor(appearance.glass.tint_color, palette, theme, appearance.tintAlpha);
    // A theme change takes the whole page at once; only a cover's colour glides.
    layer.style.transitionDuration = drawn !== null && drawn !== theme ? "0s" : "";
    drawn = theme;
    layer.style.backgroundColor = color ?? "";
    const root = document.documentElement.style;
    if (color) root.setProperty("--glass-tint", color);
    else root.removeProperty("--glass-tint");
  });
}
