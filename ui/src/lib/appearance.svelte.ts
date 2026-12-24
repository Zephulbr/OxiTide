import {
  api, type AccentLook, type AccentSource, type AnalyzerStyle, type ColorSource, type DesktopColors, type DeskTone, type CatjamCoat, type GlassMaterial, type GlassSettings, type InstrumentTone,
  type ModeLook, type NoMaterial, type ShownMaterial, type PanelGlass, type PanelStyle, type RackSettings, type SidebarRecordFade,
  type SidebarRecordSize, type TintColor, type UiMode, type WindowMaterial,
} from "./api";
import { applyDeskTone, DESK_STORAGE_KEY, parseDeskMirror } from "./deskTone";
import { DEFAULT_CATJAM_SCALE, DEFAULT_COAT, clampCatjamScale, isCoat } from "./catjamSprite";
import { switching } from "./expand";
import { linux } from "./frameGate";
import { tintAlpha } from "./glassTint";
import { language } from "./language.svelte";
import {
  MATERIAL_STORAGE_KEY, MODE_STORAGE_KEY, readMirror, readThemeMirror, resolveTheme, TINT_STORAGE_KEY,
  TONE_STORAGE_KEY, writeMirror, writeThemeMirror, type ResolvedTheme, type ThemeSetting,
} from "./theme";

export type { UiMode };
const UI_MODES: readonly UiMode[] = ["atmosphere", "glass", "instrument", "rack"];
const GLASS_MATERIALS: readonly GlassMaterial[] = ["acrylic", "mica"];
const TINT_COLORS: readonly TintColor[] = ["cover", "vivid", "room"];

/// The mode the stylesheets know: Glass is Atmosphere over another ground, not a fourth stylesheet.
export type StyleMode = Exclude<UiMode, "glass">;
export const styleMode = (mode: UiMode): StyleMode => (mode === "glass" ? "atmosphere" : mode);

export const DEFAULT_GLASS: GlassSettings = {
  material: "acrylic", tint_color: "cover", acrylic_tint: 25, mica_tint: 55, wallpaper_tint: 40,
};
/// Which of the tints belongs to a material.
export const tintKey = (material: ShownMaterial) => `${material}_tint` as const;

/// Mirrors `GlassConfig` in `config.rs`: an unknown or missing value is the default.
export function cleanGlass(glass: Partial<GlassSettings> | undefined): GlassSettings {
  const tint = (value: number | undefined, fallback: number) =>
    typeof value === "number" && Number.isFinite(value) ? Math.min(100, Math.max(0, Math.round(value))) : fallback;
  const one = <T,>(value: T | undefined, known: readonly T[], fallback: T) =>
    value !== undefined && known.includes(value) ? value : fallback;
  return {
    material: one(glass?.material, GLASS_MATERIALS, DEFAULT_GLASS.material),
    tint_color: one(glass?.tint_color, TINT_COLORS, DEFAULT_GLASS.tint_color),
    acrylic_tint: tint(glass?.acrylic_tint, DEFAULT_GLASS.acrylic_tint),
    mica_tint: tint(glass?.mica_tint, DEFAULT_GLASS.mica_tint),
    wallpaper_tint: tint(glass?.wallpaper_tint, DEFAULT_GLASS.wallpaper_tint),
  };
}
const INSTRUMENT_TONES: readonly InstrumentTone[] = ["warm", "neutral", "black", "desktop"];

export function defaultRackSettings(): RackSettings {
  return { deck_face: "display", meters: "needles", analyzer: "auto", lamp: "amber", eq_unit: true, lamp_brightness: 100 };
}

/// The analyzer unit's effective style: Auto avoids showing a second
/// spectrum when the amp's meters already are one.
export function resolveAnalyzer(rack: RackSettings): Exclude<AnalyzerStyle, "auto"> {
  if (rack.analyzer !== "auto") return rack.analyzer;
  return rack.meters === "spectrum" ? "recorder" : "spectrum";
}

/// Mirrors `clamp_lamp_brightness` in `config.rs`.
export function clampLampBrightness(value: number): number {
  if (!Number.isFinite(value)) return 100;
  return Math.min(100, Math.max(40, Math.round(value)));
}
export type Typeface = "manrope" | "inter" | "system" | "custom";
export type TypefaceSetting = "auto" | Typeface;
export type DynamicColorMode = "full" | "accent" | "off";
export type DynamicColorSetting = DynamicColorMode;
export type Density = "comfortable" | "compact";
export type CoverShape = "disc" | "sleeve";

export const QUEUE_WIDTH_MIN = 260;
export const QUEUE_WIDTH_MAX = 420;

/// An embedder may throw on the `localStorage` property getter itself, before
/// theme.ts's item-level guards can run; the mirror is best-effort either way.
function themeStorage(): Storage | undefined {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
}

export function clampQueueWidth(px: number): number {
  return Math.min(QUEUE_WIDTH_MAX, Math.max(QUEUE_WIDTH_MIN, Math.round(px)));
}

/// The floating panels' glass (TA-D11): how much room colour lies over the blurred page, in
/// percent, and the blur radius, in px.
export const PANEL_DIM = { min: 10, max: 90, step: 5 } as const;
export const PANEL_BLUR = { min: 10, max: 60, step: 2 } as const;
export const DEFAULT_PANEL_GLASS: PanelGlass = { dim: 40, blur: 28 };

/// Mirrors `clamp_panel_dim` and `clamp_panel_blur` in `config.rs`.
export function clampPanelGlass(glass: Partial<PanelGlass>): PanelGlass {
  const within = (value: number | undefined, { min, max }: { min: number; max: number }, fallback: number) =>
    typeof value === "number" && Number.isFinite(value) ? Math.min(max, Math.max(min, Math.round(value))) : fallback;
  return {
    dim: within(glass.dim, PANEL_DIM, DEFAULT_PANEL_GLASS.dim),
    blur: within(glass.blur, PANEL_BLUR, DEFAULT_PANEL_GLASS.blur),
  };
}

/// Interface zoom (v1.1 spec §12, A-5): 80–150 % in steps of 10.
export const ZOOM_MIN = 80;
export const ZOOM_MAX = 150;
export const ZOOM_STEP = 10;
export const ZOOM_DEFAULT = 100;

/// Mirrors `clamp_zoom` in `config.rs`: nearest step, then the range.
export function clampZoom(percent: number): number {
  if (!Number.isFinite(percent)) return ZOOM_DEFAULT;
  const rounded = Math.floor((percent + ZOOM_STEP / 2) / ZOOM_STEP) * ZOOM_STEP;
  return Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, rounded));
}

/// Mode defaults: Manrope in Atmosphere and Rack, Inter in Instrument (spec §4/§6).
export function resolveTypeface(t: TypefaceSetting, mode: UiMode): Typeface {
  if (t !== "auto") return t;
  return mode === "instrument" ? "inter" : "manrope";
}

/// The setting applies as chosen (Full by default, in every mode). Rack
/// replaces dynamic colour with its lamp colour, so it is always off there
/// (Rack spec RK-D9).
export function resolveDynamicColor(s: DynamicColorSetting, mode: UiMode): DynamicColorMode {
  return mode === "rack" ? "off" : s;
}

/// Mirrors `DEFAULT_ACCENT` in `config.rs`.
export const DEFAULT_ACCENT = "#e8a868";
const ACCENT_SOURCES: readonly AccentSource[] = ["cover", "system", "custom", "oxitide"];

/// Where the accent comes from. A config from before that was a choice has only Dynamic color,
/// whose Off meant the brand's own.
export function resolveAccent(stored: unknown, dynamic: DynamicColorSetting): AccentSource {
  const known = ACCENT_SOURCES.find((source) => source === stored);
  return known ?? (dynamic === "off" ? "oxitide" : "cover");
}

/// The fallback after the chosen face: the language's CJK system fonts when
/// the UI is in Japanese, Korean or Chinese (`--font-cjk`, set per `:lang()`
/// in tokens.css), then system-ui (spec §6; v1.1 i18n spec §9).
const FALLBACK = "var(--font-cjk, system-ui), sans-serif";

export function fontStack(typeface: Typeface, custom: string): string {
  switch (typeface) {
    case "manrope":
      return `"Manrope", ${FALLBACK}`;
    case "inter":
      return `"Inter", ${FALLBACK}`;
    case "system":
      return FALLBACK;
    case "custom": {
      const name = custom.trim().replace(/["\\]/g, "");
      return name ? `"${name}", ${FALLBACK}` : FALLBACK;
    }
  }
}

export interface Appearance {
  readonly mode: UiMode;
  /// The mode as Settings shows it: a stored Glass is Atmosphere on a system that cannot draw it.
  readonly shownMode: UiMode;
  readonly glassSupported: boolean;
  /// The window material behind the page now, or null: another mode, or Glass while Windows draws
  /// none (it shows the album art then).
  readonly material: ShownMaterial | null;
  /// The one Glass uses or would use: the setting on Windows, the wallpaper on Linux.
  readonly glassMaterial: ShownMaterial;
  /// Why Glass shows no material now; null when it does, and in another mode.
  readonly noMaterial: NoMaterial | null;
  readonly glass: GlassSettings;
  /// The chosen material's tint: the slider (0 to 100) and the layer's alpha in percent.
  readonly tint: number;
  readonly tintAlpha: number;
  readonly theme: ThemeSetting;
  readonly resolvedTheme: ResolvedTheme;
  /// Studio's surfaces; modes.css reads it as `data-tone` (Studio + dark only).
  readonly instrumentTone: InstrumentTone;
  /// The desktop's colours (Linux): null where there are none, undefined until asked.
  readonly desktopColors: DesktopColors | null | undefined;
  /// Studio in the desktop's colours, while it is; it brings its own light or dark.
  readonly deskTone: DeskTone | null;
  readonly typeface: TypefaceSetting;
  readonly customTypeface: string;
  readonly density: Density;
  readonly coverShape: CoverShape;
  readonly queueWidth: number;
  readonly reducedMotion: boolean;
  readonly oneko: boolean;
  /// The jamming cat on the player bar cover, and its coat.
  readonly catjam: boolean;
  readonly catjamCoat: CatjamCoat;
  /// Percent of the 32 px sprite, 100–200.
  readonly catjamScale: number;
  /// The collapsed sidebar and the closed queue expand as overlays on hover.
  readonly hoverPanels: boolean;
  /// Hairlines between track list rows; the root's `data-row-lines`.
  readonly rowSeparators: boolean;
  /// The sidebar's playing record (TreeRow): its size and how much of it fades
  /// toward the row's edge. One setting for every mode, not part of a look.
  readonly sidebarRecordSize: SidebarRecordSize;
  readonly sidebarRecordFade: SidebarRecordFade;
  /// Default shell only (Atmosphere, Instrument): the player bar and the
  /// queue dock to the window edges or float as inset cards.
  readonly playerBarStyle: PanelStyle;
  readonly queueStyle: PanelStyle;
  readonly dynamicColor: DynamicColorMode;
  /// The stored choice, before Rack turns it off.
  readonly dynamicColorSetting: DynamicColorSetting;
  /// Where the accent comes from, as chosen, and the custom colour's code.
  readonly accentSetting: AccentSource;
  readonly accentCustom: string;
  /// The desktop's accent; null when it reports none, undefined until it has been asked.
  readonly systemAccent: string | null | undefined;
  /// The colour the accent is made from now, or null: the cover's, or the brand's.
  readonly accentSeed: string | null;
  readonly accentLook: AccentLook;
  readonly backdropArt: boolean;
  /// The floating panels share one glass that Settings can tune (glass.css); not on Linux.
  readonly glassPanels: boolean;
  readonly panelGlass: PanelGlass;
  /// Film grain is on screen: the look has it and the setting is on.
  readonly grain: boolean;
  /// The look has film grain (Atmosphere, Glass), so its setting is on the page.
  readonly hasGrain: boolean;
  /// The stored choice, whatever the look.
  readonly grainSetting: boolean;
  readonly discSpin: boolean;
  readonly waveSeek: boolean;
  readonly ambientMotion: boolean;
  /// The sidebar's source names glide to a new order and an opened source's pages rise in
  /// (Atmosphere); Studio keeps the sidebar still, and reduced motion turns both off.
  readonly navMotion: boolean;
  /// Profiles draws artists as vinyl records (Hi-Fi Rack only).
  readonly vinylRecords: boolean;
  /// A source's state chip shows its work as a progress ring in place of the dot (Hi-Fi
  /// Rack); off, the chip fills like water behind its text (Atmosphere, Studio).
  readonly scanRing: boolean;
  /// Hi-Fi Rack: App mounts `RackShell` instead of the default shell (RK-D1).
  readonly rackShell: boolean;
  readonly rack: RackSettings;
  /// Interface zoom in percent (the webview's zoom; the mini player stays at 100).
  readonly zoom: number;
  init(): Promise<void>;
  /// Stores and applies the zoom; the stored (clamped) value wins.
  setZoom(percent: number): Promise<void>;
  setRack(patch: Partial<RackSettings>): Promise<void>;
  setMode(mode: UiMode): Promise<void>;
  setTheme(theme: ThemeSetting): Promise<void>;
  setInstrumentTone(tone: InstrumentTone): Promise<void>;
  setTypeface(typeface: TypefaceSetting): Promise<void>;
  setCustomTypeface(name: string): Promise<void>;
  setDensity(density: Density): Promise<void>;
  setCoverShape(shape: CoverShape): Promise<void>;
  setDynamicColor(setting: DynamicColorSetting): Promise<void>;
  setAccent(source: AccentSource): Promise<void>;
  setAccentCustom(code: string): Promise<void>;
  /// Reads the desktop's accent, which the backend then follows (`systemAccentChanged`).
  askSystemAccent(): void;
  systemAccentChanged(accent: string | null): void;
  /// Reads the desktop's colours, which the backend then follows (`desktopColorsChanged`).
  askDesktopColors(): void;
  desktopColorsChanged(colors: DesktopColors | null): void;
  setColorSource(source: ColorSource): Promise<void>;
  setQueueWidth(px: number): Promise<void>;
  setOneko(enabled: boolean): Promise<void>;
  setCatjam(enabled: boolean): Promise<void>;
  setCatjamCoat(coat: CatjamCoat): Promise<void>;
  setCatjamScale(percent: number): Promise<void>;
  setHoverPanels(enabled: boolean): Promise<void>;
  setRowSeparators(enabled: boolean): Promise<void>;
  setSidebarRecordSize(size: SidebarRecordSize): Promise<void>;
  setSidebarRecordFade(fade: SidebarRecordFade): Promise<void>;
  setGrain(enabled: boolean): Promise<void>;
  /// Shows a value while its slider moves; `setPanelGlass` stores it.
  previewPanelGlass(patch: Partial<PanelGlass>): void;
  setPanelGlass(patch: Partial<PanelGlass>): Promise<void>;
  /// Shows a tint while its slider moves; `setGlass` stores it.
  previewGlass(patch: Partial<GlassSettings>): void;
  setGlass(patch: Partial<GlassSettings>): Promise<void>;
  /// The `window_material` event, and the answer at the start.
  windowMaterialChanged(state: WindowMaterial): void;
  setPlayerBarStyle(style: PanelStyle): Promise<void>;
  setQueueStyle(style: PanelStyle): Promise<void>;
}

function isPanelStyle(value: unknown): value is PanelStyle {
  return value === "docked" || value === "floating";
}

function isRecordSize(value: unknown): value is SidebarRecordSize {
  return value === "medium" || value === "large";
}

function isRecordFade(value: unknown): value is SidebarRecordFade {
  return value === "long" || value === "medium";
}

function isInstrumentTone(value: unknown): value is InstrumentTone {
  return (INSTRUMENT_TONES as readonly unknown[]).includes(value);
}

export function createAppearance(): Appearance {
  // Mode and tone start from the pre-paint mirror (index.html applies the same
  // values), so the first render already mounts the right shell and colours.
  let mode = $state<UiMode>(readMirror(themeStorage(), MODE_STORAGE_KEY, UI_MODES, "atmosphere"));
  let theme = $state<ThemeSetting>("dark");
  let prefersDark = $state(false);
  let instrumentTone = $state<InstrumentTone>(
    readMirror(themeStorage(), TONE_STORAGE_KEY, INSTRUMENT_TONES, "warm"),
  );
  let typefaceSetting = $state<TypefaceSetting>("auto");
  let customTypeface = $state("");
  let density = $state<Density>("comfortable");
  let coverShape = $state<CoverShape>("disc");
  let dynamicColorSetting = $state<DynamicColorSetting>("full");
  let accentSetting = $state<AccentSource>("cover");
  let accentCustom = $state(DEFAULT_ACCENT);
  let systemAccent = $state<string | null | undefined>(undefined);
  let desktopColors = $state.raw<DesktopColors | null | undefined>(undefined);
  /// What the last start showed, until this one has asked.
  const lastTone = readDesk();
  let queueWidth = $state(320);
  let reducedMotion = $state(false);
  let oneko = $state(false);
  let catjam = $state(false);
  let catjamCoat = $state<CatjamCoat>(DEFAULT_COAT);
  let catjamScale = $state(DEFAULT_CATJAM_SCALE);
  let hoverPanels = $state(false);
  let rowSeparators = $state(true);
  let sidebarRecordSize = $state<SidebarRecordSize>("large");
  let sidebarRecordFade = $state<SidebarRecordFade>("long");
  let grain = $state(true);
  let panelGlass = $state<PanelGlass>(DEFAULT_PANEL_GLASS);
  /// The last stored glass, for a slider whose value could not be saved.
  let storedGlass = DEFAULT_PANEL_GLASS;
  let glass = $state<GlassSettings>(DEFAULT_GLASS);
  let storedGlassSettings = DEFAULT_GLASS;
  /// Until the backend answers, Glass shows what it showed last, as the first frame does.
  const lastMaterial = readMirror<ShownMaterial | "none">(
    themeStorage(), MATERIAL_STORAGE_KEY, linux ? ["wallpaper", "none"] : [...GLASS_MATERIALS, "none"], "none",
  );
  if (lastMaterial !== "none" && lastMaterial !== "wallpaper") glass = { ...DEFAULT_GLASS, material: lastMaterial };
  let windowMaterial = $state<WindowMaterial>({ supported: true, available: lastMaterial !== "none", reason: null });
  let playerBarStyle = $state<PanelStyle>("docked");
  let queueStyle = $state<PanelStyle>("docked");
  let rack = $state<RackSettings>(defaultRackSettings());
  let zoom = $state(ZOOM_DEFAULT);
  /// Atmosphere's look: over the album art, or over a material.
  const atmospheric = $derived(styleMode(mode) === "atmosphere");
  const glassMaterial = $derived<ShownMaterial>(linux ? "wallpaper" : glass.material);
  const material = $derived(mode === "glass" && windowMaterial.available ? glassMaterial : null);
  const tint = $derived(glass[tintKey(glassMaterial)]);
  /// What the accent comes from now: Rack has its lamp, and a desktop without an accent leaves
  /// the cover's. Until the desktop has answered it is the brand's, not the cover's for a moment.
  const accentSource = $derived.by<AccentSource>(() => {
    if (mode === "rack") return "oxitide";
    if (accentSetting === "system" && systemAccent === null) return "cover";
    return accentSetting;
  });
  const accentSeed = $derived.by(() => {
    if (accentSource === "custom") return accentCustom;
    return accentSource === "system" ? (systemAccent ?? null) : null;
  });
  const deskTone = $derived.by(() => {
    if (mode !== "instrument" || instrumentTone !== "desktop") return null;
    return desktopColors === undefined ? lastTone : (desktopColors?.tone ?? null);
  });
  /// The Desktop tone is as light or dark as the desktop, whatever the theme setting says.
  const resolvedTheme = $derived<ResolvedTheme>(
    deskTone ? (deskTone.dark ? "dark" : "light") : resolveTheme(theme, prefersDark),
  );
  const accentLook = $derived<AccentLook>({
    theme: resolvedTheme, mode, tone: instrumentTone, ...(deskTone && { ground: deskTone.surface_3 }),
  });

  function applyAccent(look: { accent?: unknown; accent_custom?: string }) {
    accentSetting = resolveAccent(look.accent, dynamicColorSetting);
    accentCustom = look.accent_custom || DEFAULT_ACCENT;
    if (accentSetting === "system") askSystemAccent();
  }

  function readDesk(): DeskTone | null {
    try {
      return parseDeskMirror(themeStorage()?.getItem(DESK_STORAGE_KEY));
    } catch {
      return null;
    }
  }

  function askDesktopColors() {
    if (desktopColors !== undefined) return;
    void Promise.resolve()
      .then(() => api.getDesktopColors())
      .then((colors) => desktopColorsChanged(colors ?? null))
      .catch(() => desktopColorsChanged(null));
  }

  function desktopColorsChanged(colors: DesktopColors | null) {
    desktopColors = colors;
    if (colors?.tone) writeMirror(themeStorage(), DESK_STORAGE_KEY, JSON.stringify(colors.tone));
    apply();
  }

  async function setColorSource(source: ColorSource): Promise<void> {
    const previous = desktopColors;
    // The colours follow as an event.
    if (previous) desktopColors = { ...previous, chosen: source };
    try {
      await api.setColorSource(source);
    } catch (error) {
      desktopColors = previous;
      throw error;
    }
  }

  function askSystemAccent() {
    if (systemAccent !== undefined) return;
    void Promise.resolve()
      .then(() => api.getSystemAccent())
      .then((accent) => (systemAccent = accent ?? null))
      .catch(() => (systemAccent = null));
  }

  function apply() {
    const root = document.documentElement;
    const resolved = resolvedTheme;
    if (mode === "instrument" && instrumentTone === "desktop") askDesktopColors();
    applyDeskTone(root, deskTone);
    root.dataset.mode = styleMode(mode);
    if (material) root.dataset.material = material;
    else delete root.dataset.material;
    root.style.setProperty("--tint-alpha", `${tintAlpha(tint)}%`);
    root.dataset.theme = resolved;
    root.dataset.tone = instrumentTone;
    // Rack is always dark; it has no light variant (RK-D12).
    root.style.colorScheme = mode === "rack" ? "dark" : resolved;
    root.dataset.density = density;
    root.dataset.rowLines = rowSeparators ? "on" : "off";
    root.dataset.grain = grain ? "on" : "off";
    root.style.setProperty("--panel-dim", `${panelGlass.dim}%`);
    root.style.setProperty("--panel-blur", `${panelGlass.blur}px`);
    root.style.setProperty("--font-ui", fontStack(resolveTypeface(typefaceSetting, mode), customTypeface));
    root.style.setProperty("--queue-width", `${queueWidth}px`);
  }

  /// For the next start's first frame (index.html): what Glass shows now, or would.
  function mirrorGlass() {
    writeMirror(themeStorage(), MATERIAL_STORAGE_KEY, windowMaterial.available ? glassMaterial : "none");
    writeMirror(themeStorage(), TINT_STORAGE_KEY, String(tintAlpha(tint)));
  }

  function windowMaterialChanged(next: WindowMaterial) {
    windowMaterial = next;
    apply();
    mirrorGlass();
  }

  async function init() {
    theme = readThemeMirror(themeStorage());
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    reducedMotion = media.matches;
    media.addEventListener("change", (e) => (reducedMotion = e.matches));
    const themeMedia = window.matchMedia("(prefers-color-scheme: dark)");
    prefersDark = themeMedia.matches;
    themeMedia.addEventListener("change", (e) => {
      prefersDark = e.matches;
      apply();
    });
    // The mirrored look (and its default typeface) holds until the config lands.
    apply();
    // Beside the config: nothing waits for it. Without an answer Glass stays as the mirror had it.
    void Promise.resolve()
      .then(() => api.getWindowMaterial())
      .then((state) => state && windowMaterialChanged(state))
      .catch(() => {});
    let savedLanguage: string | undefined;
    try {
      const config = await api.getConfig();
      savedLanguage = config.ui.language;
      if (UI_MODES.includes(config.ui.mode)) mode = config.ui.mode;
      theme = config.ui.theme;
      if (isInstrumentTone(config.ui.instrument_tone)) instrumentTone = config.ui.instrument_tone;
      typefaceSetting = config.ui.typeface;
      customTypeface = config.ui.custom_typeface;
      density = config.ui.density;
      coverShape = config.ui.cover_shape;
      dynamicColorSetting = config.ui.dynamic_color;
      applyAccent(config.ui);
      queueWidth = config.ui.queue_width;
      oneko = config.ui.oneko;
      catjam = config.ui.catjam ?? false;
      catjamCoat = isCoat(config.ui.catjam_coat) ? config.ui.catjam_coat : DEFAULT_COAT;
      catjamScale = clampCatjamScale(config.ui.catjam_scale ?? DEFAULT_CATJAM_SCALE);
      hoverPanels = config.ui.hover_panels ?? false;
      rowSeparators = config.ui.row_separators ?? true;
      if (isRecordSize(config.ui.sidebar_record_size)) sidebarRecordSize = config.ui.sidebar_record_size;
      if (isRecordFade(config.ui.sidebar_record_fade)) sidebarRecordFade = config.ui.sidebar_record_fade;
      grain = config.ui.grain ?? true;
      storedGlass = panelGlass = clampPanelGlass({ dim: config.ui.panel_dim, blur: config.ui.panel_blur });
      if (isPanelStyle(config.ui.player_bar_style)) playerBarStyle = config.ui.player_bar_style;
      if (isPanelStyle(config.ui.queue_style)) queueStyle = config.ui.queue_style;
      if (config.rack) rack = { ...defaultRackSettings(), ...config.rack };
      storedGlassSettings = glass = cleanGlass(config.glass);
      zoom = clampZoom(config.ui.zoom ?? ZOOM_DEFAULT);
    } catch {
      // Defaults are fine; a config failure must not block boot.
    }
    writeThemeMirror(themeStorage(), theme);
    writeMirror(themeStorage(), MODE_STORAGE_KEY, mode);
    writeMirror(themeStorage(), TONE_STORAGE_KEY, instrumentTone);
    apply();
    mirrorGlass();
    // The config is the source of truth for the language too: this corrects
    // the boot mirror and tells the shell (tray, taskbar).
    void language.apply(savedLanguage);
  }

  /// Each mode keeps its own text, layout and Dynamic color; the
  /// backend swaps them on a mode switch and returns the new mode's.
  function applyLook(look: ModeLook) {
    typefaceSetting = look.typeface;
    customTypeface = look.custom_typeface;
    density = look.density;
    rowSeparators = look.row_separators;
    coverShape = look.cover_shape;
    if (isPanelStyle(look.player_bar_style)) playerBarStyle = look.player_bar_style;
    if (isPanelStyle(look.queue_style)) queueStyle = look.queue_style;
    hoverPanels = look.hover_panels;
    dynamicColorSetting = look.dynamic_color;
    applyAccent(look);
    apply();
  }

  /// Local-first apply, then persist; callers surface persistence errors.
  async function persist(run: () => Promise<void>) {
    apply();
    await run();
  }

  /// Local-first like the other setters, but a failed persist reverts the
  /// flag so the UI never disagrees with the stored config.
  async function setOneko(enabled: boolean): Promise<void> {
    const previous = oneko;
    oneko = enabled;
    try {
      await api.setOneko(enabled);
    } catch (error) {
      oneko = previous;
      throw error;
    }
  }

  async function setCatjam(enabled: boolean): Promise<void> {
    const previous = catjam;
    catjam = enabled;
    try {
      await api.setCatjam(enabled);
    } catch (error) {
      catjam = previous;
      throw error;
    }
  }

  async function setCatjamCoat(coat: CatjamCoat): Promise<void> {
    const previous = catjamCoat;
    catjamCoat = coat;
    try {
      await api.setCatjamCoat(coat);
    } catch (error) {
      catjamCoat = previous;
      throw error;
    }
  }

  /// The stored (clamped) size wins on success.
  async function setCatjamScale(percent: number): Promise<void> {
    const previous = catjamScale;
    catjamScale = clampCatjamScale(percent);
    try {
      const stored = await api.setCatjamScale(catjamScale);
      if (typeof stored === "number") catjamScale = clampCatjamScale(stored);
    } catch (error) {
      catjamScale = previous;
      throw error;
    }
  }

  async function setHoverPanels(enabled: boolean): Promise<void> {
    const previous = hoverPanels;
    hoverPanels = enabled;
    try {
      await api.setHoverPanels(enabled);
    } catch (error) {
      hoverPanels = previous;
      throw error;
    }
  }

  async function setRowSeparators(enabled: boolean): Promise<void> {
    const previous = rowSeparators;
    rowSeparators = enabled;
    apply();
    try {
      await api.setRowSeparators(enabled);
    } catch (error) {
      rowSeparators = previous;
      apply();
      throw error;
    }
  }

  async function setSidebarRecordSize(size: SidebarRecordSize): Promise<void> {
    const previous = sidebarRecordSize;
    sidebarRecordSize = size;
    try {
      await api.setSidebarRecordSize(size);
    } catch (error) {
      sidebarRecordSize = previous;
      throw error;
    }
  }

  async function setSidebarRecordFade(fade: SidebarRecordFade): Promise<void> {
    const previous = sidebarRecordFade;
    sidebarRecordFade = fade;
    try {
      await api.setSidebarRecordFade(fade);
    } catch (error) {
      sidebarRecordFade = previous;
      throw error;
    }
  }

  async function setGrain(enabled: boolean): Promise<void> {
    const previous = grain;
    grain = enabled;
    apply();
    try {
      await api.setGrain(enabled);
    } catch (error) {
      grain = previous;
      apply();
      throw error;
    }
  }

  function previewPanelGlass(patch: Partial<PanelGlass>) {
    panelGlass = clampPanelGlass({ ...panelGlass, ...patch });
    apply();
  }

  /// The stored (clamped) values win; a failed save goes back to the last stored ones.
  async function setPanelGlass(patch: Partial<PanelGlass>): Promise<void> {
    previewPanelGlass(patch);
    try {
      storedGlass = clampPanelGlass((await api.setPanelGlass(panelGlass)) ?? panelGlass);
    } catch (error) {
      panelGlass = storedGlass;
      apply();
      throw error;
    }
    panelGlass = storedGlass;
    apply();
  }

  function previewGlass(patch: Partial<GlassSettings>) {
    glass = cleanGlass({ ...glass, ...patch });
    apply();
  }

  /// As `setPanelGlass`: the stored values win, a failed save goes back to the last stored ones.
  async function setGlass(patch: Partial<GlassSettings>): Promise<void> {
    previewGlass(patch);
    try {
      storedGlassSettings = cleanGlass((await api.setGlassSettings(glass)) ?? glass);
    } catch (error) {
      glass = storedGlassSettings;
      apply();
      throw error;
    }
    glass = storedGlassSettings;
    apply();
    mirrorGlass();
  }

  async function setPlayerBarStyle(style: PanelStyle): Promise<void> {
    const previous = playerBarStyle;
    playerBarStyle = style;
    try {
      await api.setPlayerBarStyle(style);
    } catch (error) {
      playerBarStyle = previous;
      throw error;
    }
  }

  async function setQueueStyle(style: PanelStyle): Promise<void> {
    const previous = queueStyle;
    queueStyle = style;
    try {
      await api.setQueueStyle(style);
    } catch (error) {
      queueStyle = previous;
      throw error;
    }
  }

  async function setAccent(source: AccentSource): Promise<void> {
    const previous = { accentSetting, dynamicColorSetting };
    accentSetting = source;
    // The cover needs a setting that uses it, as in `UiConfig::set_accent`.
    if (source === "cover" && dynamicColorSetting === "off") dynamicColorSetting = "full";
    if (source === "system") askSystemAccent();
    try {
      await api.setAccent(source);
    } catch (error) {
      ({ accentSetting, dynamicColorSetting } = previous);
      throw error;
    }
  }

  async function setAccentCustom(code: string): Promise<void> {
    const previous = accentCustom;
    accentCustom = code;
    try {
      accentCustom = (await api.setAccentCustom(code)) || code;
    } catch (error) {
      accentCustom = previous;
      throw error;
    }
  }

  /// Rust applies the zoom to the webview (it knows whether the mini player
  /// shows); the stored value wins, a failure reverts.
  async function setZoom(percent: number): Promise<void> {
    const previous = zoom;
    zoom = clampZoom(percent);
    if (zoom === previous) return;
    try {
      const stored = await api.setZoom(zoom);
      if (typeof stored === "number") zoom = clampZoom(stored);
    } catch (error) {
      zoom = previous;
      throw error;
    }
  }

  /// Local-first; a failed persist reverts so the UI never disagrees with the
  /// stored config. The stored (clamped) value wins on success.
  async function setRack(patch: Partial<RackSettings>): Promise<void> {
    const previous = rack;
    const next = { ...rack, ...patch };
    next.lamp_brightness = clampLampBrightness(next.lamp_brightness);
    rack = next;
    try {
      const stored = await api.setRackSettings(next);
      if (stored) rack = { ...defaultRackSettings(), ...stored };
    } catch (error) {
      rack = previous;
      throw error;
    }
  }

  return {
    get mode() { return mode; },
    get shownMode() { return mode === "glass" && !windowMaterial.supported ? "atmosphere" : mode; },
    get glassSupported() { return windowMaterial.supported; },
    get material() { return material; },
    get noMaterial() { return mode === "glass" && !windowMaterial.available ? windowMaterial.reason : null; },
    get glassMaterial() { return glassMaterial; },
    get glass() { return glass; },
    get tint() { return tint; },
    get tintAlpha() { return tintAlpha(tint); },
    get theme() { return theme; },
    get resolvedTheme() { return resolvedTheme; },
    get desktopColors() { return desktopColors; },
    get deskTone() { return deskTone; },
    get instrumentTone() { return instrumentTone; },
    get typeface() { return typefaceSetting; },
    get customTypeface() { return customTypeface; },
    get density() { return density; },
    get coverShape() { return coverShape; },
    get queueWidth() { return queueWidth; },
    get reducedMotion() { return reducedMotion; },
    get oneko() { return oneko; },
    get catjam() { return catjam; },
    get catjamCoat() { return catjamCoat; },
    get catjamScale() { return catjamScale; },
    get hoverPanels() { return hoverPanels; },
    get rowSeparators() { return rowSeparators; },
    get sidebarRecordSize() { return sidebarRecordSize; },
    get sidebarRecordFade() { return sidebarRecordFade; },
    get playerBarStyle() { return playerBarStyle; },
    get queueStyle() { return queueStyle; },
    get dynamicColor() { return accentSource === "cover" ? resolveDynamicColor(dynamicColorSetting, mode) : "off"; },
    get dynamicColorSetting() { return dynamicColorSetting; },
    get accentSetting() { return accentSetting; },
    get accentCustom() { return accentCustom; },
    get systemAccent() { return systemAccent; },
    get accentSeed() { return accentSeed; },
    get accentLook() { return accentLook; },
    get backdropArt() { return atmospheric && material === null; },
    get glassPanels() { return atmospheric && !linux; },
    get panelGlass() { return panelGlass; },
    get grain() { return atmospheric && grain; },
    get hasGrain() { return atmospheric; },
    get grainSetting() { return grain; },
    get discSpin() { return atmospheric && !reducedMotion; },
    // A static SVG (no frame loop): Studio gets it too; Rack has its own seek.
    get waveSeek() { return mode !== "rack"; },
    get ambientMotion() { return atmospheric && !reducedMotion; },
    // The sidebar's sources glide and their pages rise in (Atmosphere); Studio keeps still.
    get navMotion() { return atmospheric && !reducedMotion; },
    get vinylRecords() { return mode === "rack"; },
    // A source's work as a ring in its state dot (Rack), else the chip fills like water.
    get scanRing() { return mode === "rack"; },
    get rackShell() { return mode === "rack"; },
    get rack() { return rack; },
    get zoom() { return zoom; },
    init,
    setRack,
    setZoom,
    setMode: (m) => {
      if (m !== mode) switching();
      mode = m;
      writeMirror(themeStorage(), MODE_STORAGE_KEY, m);
      return persist(async () => {
        const look = await api.setUiMode(m);
        // A newer switch owns the look; this answer is for a mode already left.
        if (look && mode === m) applyLook(look);
      });
    },
    setTheme: (t) => { theme = t; writeThemeMirror(themeStorage(), t); return persist(() => api.setTheme(t)); },
    setInstrumentTone: (t) => {
      instrumentTone = t;
      writeMirror(themeStorage(), TONE_STORAGE_KEY, t);
      return persist(() => api.setInstrumentTone(t));
    },
    setTypeface: (t) => { typefaceSetting = t; return persist(() => api.setTypeface(t)); },
    setCustomTypeface: (n) => { customTypeface = n; return persist(() => api.setCustomTypeface(n)); },
    setDensity: (d) => { density = d; return persist(() => api.setDensity(d)); },
    setCoverShape: (s) => { coverShape = s; return persist(() => api.setCoverShape(s)); },
    setDynamicColor: (s) => { dynamicColorSetting = s; return persist(() => api.setDynamicColor(s)); },
    setAccent,
    setAccentCustom,
    askSystemAccent,
    systemAccentChanged: (accent) => { systemAccent = accent; },
    askDesktopColors,
    desktopColorsChanged,
    setColorSource,
    setQueueWidth: (px) => { queueWidth = clampQueueWidth(px); return persist(() => api.setQueueWidth(queueWidth)); },
    setOneko,
    setCatjam,
    setCatjamCoat,
    setCatjamScale,
    setHoverPanels,
    setRowSeparators,
    setSidebarRecordSize,
    setSidebarRecordFade,
    setGrain,
    previewPanelGlass,
    setPanelGlass,
    previewGlass,
    setGlass,
    windowMaterialChanged,
    setPlayerBarStyle,
    setQueueStyle,
  };
}

export const appearance = createAppearance();
