import type { DeskTone } from "./api";

/// Studio's Desktop tone on the page: the desktop's fitted colours (`desktop_tone.rs`) as our
/// tokens. They go on the root's own style, over the Neutral tone's rules, which give the rest
/// (shadows, wells). The `--dyn-*` tokens are the accent's and stay out.
export function deskTokens(tone: DeskTone): Record<string, string> {
  const over = (percent: number) => `color-mix(in srgb, ${tone.text} ${percent}%, transparent)`;
  const veil = (percent: number) => `color-mix(in srgb, ${tone.background} ${percent}%, transparent)`;
  const tokens: Record<string, string> = {
    "--bg": tone.background,
    "--text": tone.text,
    "--text-muted": tone.text_muted,
    "--accent-brand": tone.text,
    "--on-accent-brand": tone.background,
    "--surface-1": tone.surface_1,
    "--surface-2": tone.surface_2,
    "--surface-3": tone.surface_3,
    "--surface-float": tone.float,
    "--glass-fill": tone.float,
    "--line": tone.line,
    "--room-top": tone.background,
    "--scrim-top": veil(55),
    "--scrim-bottom": veil(78),
  };
  // Light keys and plates are paper there, in any theme.
  if (tone.dark) {
    tokens["--surface-raised"] = over(11);
    tokens["--surface-key"] = over(5);
  }
  if (tone.error) tokens["--danger"] = tone.error;
  if (tone.success) tokens["--success"] = tone.success;
  if (tone.warning) tokens["--warning"] = tone.warning;
  return tokens;
}

/// Every token [`deskTokens`] can set, to take them off again.
const ALL = [
  "--bg", "--text", "--text-muted", "--accent-brand", "--on-accent-brand", "--surface-1", "--surface-2",
  "--surface-3", "--surface-float", "--glass-fill", "--line", "--room-top", "--scrim-top", "--scrim-bottom",
  "--surface-raised", "--surface-key", "--danger", "--success", "--warning",
];

/// Puts the tone on `root`, or takes it off (null). `data-desk` says that it is on; index.html sets
/// it too.
export function applyDeskTone(root: HTMLElement, tone: DeskTone | null) {
  if (!tone && root.dataset.desk === undefined) return;
  if (tone) root.dataset.desk = "";
  else delete root.dataset.desk;
  const tokens = tone ? deskTokens(tone) : {};
  for (const name of ALL) {
    if (tokens[name]) root.style.setProperty(name, tokens[name]);
    else root.style.removeProperty(name);
  }
}

/// The same for a picture's `style` attribute.
export function deskStyle(tone: DeskTone): string {
  return Object.entries(deskTokens(tone))
    .map(([name, value]) => `${name}: ${value}`)
    .join("; ");
}

/// The last tone, kept for the next start: index.html draws the first frame from it, and the page
/// keeps it until the backend has read the desktop's colours.
export const DESK_STORAGE_KEY = "oxitide.desk";

export function parseDeskMirror(text: string | null | undefined): DeskTone | null {
  try {
    const tone = JSON.parse(text ?? "") as DeskTone;
    const needed = [
      tone.background, tone.surface_1, tone.surface_2, tone.surface_3, tone.float, tone.text, tone.text_muted, tone.line,
    ];
    const code = /^#[0-9a-f]{6}$/;
    if (typeof tone.dark !== "boolean" || !needed.every((color) => code.test(color))) return null;
    const signals = [tone.error, tone.success, tone.warning];
    return signals.every((color) => color == null || code.test(color)) ? tone : null;
  } catch {
    return null;
  }
}
