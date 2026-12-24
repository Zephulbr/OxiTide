import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DesktopColors, DeskTone } from "./api";
import { api } from "./api";
import {
  appearance,
  clampLampBrightness,
  clampPanelGlass,
  clampQueueWidth,
  clampZoom,
  cleanGlass,
  createAppearance,
  defaultRackSettings,
  fontStack,
  resolveAnalyzer,
  resolveAccent,
  resolveDynamicColor,
  resolveTypeface,
} from "./appearance.svelte";

vi.mock("./api", () => ({
  api: {
    getConfig: vi.fn(),
    setOneko: vi.fn(),
    setCatjam: vi.fn(),
    setCatjamCoat: vi.fn(),
    setCatjamScale: vi.fn(),
    setZoom: vi.fn(),
    setTheme: vi.fn(),
    setUiMode: vi.fn(),
    setInstrumentTone: vi.fn(),
    setRackSettings: vi.fn(),
    setPlayerBarStyle: vi.fn(),
    setQueueStyle: vi.fn(),
    setSidebarRecordSize: vi.fn(),
    setSidebarRecordFade: vi.fn(),
    setGrain: vi.fn(),
    setPanelGlass: vi.fn(),
    setGlassSettings: vi.fn(),
    getWindowMaterial: vi.fn(),
    getDesktopColors: vi.fn(),
    setColorSource: vi.fn(),
  },
}));

describe("Glass", () => {
  let dataset: Record<string, string>;
  let vars: Record<string, string>;
  let stored: Record<string, string>;
  const can = { supported: true, available: true, reason: null };
  const off = { supported: true, available: false, reason: "transparency" as const };
  const saved = (patch: object = {}) => ({
    ui: { mode: "glass", theme: "dark" },
    glass: { material: "mica", tint_color: "vivid", acrylic_tint: 10, mica_tint: 60 },
    ...patch,
  });
  const settle = () => new Promise((resolve) => setTimeout(resolve));

  beforeEach(() => {
    dataset = {};
    vars = {};
    stored = {};
    vi.stubGlobal("window", { matchMedia: () => ({ matches: false, addEventListener: () => {} }) });
    vi.stubGlobal("document", {
      documentElement: { dataset, style: { setProperty: (k: string, v: string) => (vars[k] = v) } },
    });
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => stored[key] ?? null,
      setItem: (key: string, value: string) => (stored[key] = value),
    });
    vi.mocked(api.setUiMode).mockResolvedValue(undefined as never);
    vi.mocked(api.getConfig).mockResolvedValue(saved() as never);
    vi.mocked(api.getWindowMaterial).mockResolvedValue(can);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("is Atmosphere's stylesheet over a material, without the album art", async () => {
    const a = createAppearance();
    await a.init();
    await settle();
    expect(a.mode).toBe("glass");
    expect(dataset).toMatchObject({ mode: "atmosphere", material: "mica" });
    expect(vars["--tint-alpha"]).toBe("48%");
    expect(a.material).toBe("mica");
    expect(a.backdropArt).toBe(false);
    // Everything else is Atmosphere's.
    expect([a.glassPanels, a.grain, a.hasGrain, a.discSpin, a.ambientMotion, a.navMotion, a.waveSeek]).toEqual(Array(7).fill(true));
    expect(stored).toMatchObject({ "oxitide.mode": "glass", "oxitide.material": "mica", "oxitide.tint": "48" });
  });

  it("shows the album art while Windows draws no material, says why, and comes back", async () => {
    vi.mocked(api.getWindowMaterial).mockResolvedValue(off);
    const a = createAppearance();
    await a.init();
    await settle();
    expect(dataset.mode).toBe("atmosphere");
    expect(dataset.material).toBeUndefined();
    expect([a.material, a.backdropArt, a.noMaterial, a.shownMode]).toEqual([null, true, "transparency", "glass"]);
    expect(stored["oxitide.material"]).toBe("none");

    a.windowMaterialChanged(can);
    expect(dataset.material).toBe("mica");
    expect([a.material, a.backdropArt, a.noMaterial]).toEqual(["mica", false, null]);
    expect(stored["oxitide.material"]).toBe("mica");
  });

  it("starts as it was last seen, before the backend answers", () => {
    stored = { "oxitide.mode": "glass", "oxitide.material": "mica" };
    const a = createAppearance();
    expect([a.mode, a.material, a.backdropArt]).toEqual(["glass", "mica", false]);
    stored = { "oxitide.mode": "glass", "oxitide.material": "none" };
    expect(createAppearance().material).toBeNull();
  });

  it("is Atmosphere where the system has no materials, and the setting is kept", async () => {
    vi.mocked(api.getWindowMaterial).mockResolvedValue({ supported: false, available: false, reason: null });
    const a = createAppearance();
    await a.init();
    await settle();
    expect([a.mode, a.shownMode, a.glassSupported, a.noMaterial]).toEqual(["glass", "atmosphere", false, null]);
    expect(a.backdropArt).toBe(true);
    expect(api.setUiMode).not.toHaveBeenCalled();
  });

  it("leaves the material with the mode", async () => {
    const a = createAppearance();
    await a.init();
    await settle();
    await a.setMode("instrument");
    expect(dataset.mode).toBe("instrument");
    expect(dataset.material).toBeUndefined();
    expect([a.material, a.backdropArt, a.noMaterial]).toEqual([null, false, null]);
    await a.setMode("glass");
    expect(api.setUiMode).toHaveBeenLastCalledWith("glass");
    expect(dataset.material).toBe("mica");
  });

  it("keeps a tint for each material, and the stored values win", async () => {
    vi.mocked(api.setGlassSettings).mockImplementation(async (settings) => settings);
    const a = createAppearance();
    await a.init();
    await settle();
    expect([a.tint, a.tintAlpha]).toEqual([60, 48]);
    await a.setGlass({ material: "acrylic" });
    expect([a.tint, dataset.material, vars["--tint-alpha"]]).toEqual([10, "acrylic", "8%"]);
    a.previewGlass({ acrylic_tint: 400 });
    expect(a.tint).toBe(100);
    expect(api.setGlassSettings).toHaveBeenCalledTimes(1);

    vi.mocked(api.setGlassSettings).mockRejectedValueOnce(new Error("disk"));
    await expect(a.setGlass({ acrylic_tint: 70 })).rejects.toThrow("disk");
    expect([a.tint, vars["--tint-alpha"]]).toEqual([10, "8%"]);
    expect(a.glass.mica_tint).toBe(60);
  });

  it("reads a [glass] section with values it does not know as the defaults", () => {
    expect(cleanGlass(undefined)).toEqual({ material: "acrylic", tint_color: "cover", acrylic_tint: 25, mica_tint: 55, wallpaper_tint: 40 });
    expect(cleanGlass({ material: "smoke", tint_color: "neon", acrylic_tint: -5, mica_tint: NaN } as never)).toEqual({
      material: "acrylic", tint_color: "cover", acrylic_tint: 0, mica_tint: 55, wallpaper_tint: 40,
    });
  });
});

describe("rack mode", () => {
  beforeEach(() => {
    vi.stubGlobal("window", {
      matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    });
    vi.stubGlobal("document", {
      documentElement: { dataset: {}, style: { setProperty: () => {} } },
    });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: vi.fn() });
    vi.mocked(api.getConfig).mockResolvedValue({
      ui: { mode: "rack", theme: "dark", dynamic_color: "full", typeface: "auto" },
      rack: { deck_face: "cd", meters: "led", lamp: "blue", eq_unit: false, lamp_brightness: 70 },
    } as never);
    vi.mocked(api.setUiMode).mockResolvedValue(undefined as never);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("init reads [rack], sets data-mode and the rack flags", async () => {
    const a = createAppearance();
    await a.init();
    expect(document.documentElement.dataset.mode).toBe("rack");
    expect(a.rackShell).toBe(true);
    expect(a.vinylRecords).toBe(true);
    expect(a.scanRing).toBe(true);
    // A config written before a field existed picks up its default.
    expect(a.rack).toEqual({ deck_face: "cd", meters: "led", analyzer: "auto", lamp: "blue", eq_unit: false, lamp_brightness: 70 });
    // Rack draws its own materials: the Atmosphere effects stay off.
    expect(a.backdropArt).toBe(false);
    expect(a.glassPanels).toBe(false);
    expect(a.discSpin).toBe(false);
    expect(a.waveSeek).toBe(false);
    // Lamp colour replaces dynamic colour (RK-D9), even when set to full.
    expect(a.dynamicColor).toBe("off");
  });

  it("setRack is local-first, stores the returned value, and reverts on failure", async () => {
    const a = createAppearance();
    await a.init();
    vi.mocked(api.setRackSettings).mockImplementationOnce(async (s) => ({ ...s, lamp_brightness: 40 }));
    await a.setRack({ meters: "bars", lamp_brightness: 10 });
    expect(api.setRackSettings).toHaveBeenCalledWith(expect.objectContaining({ meters: "bars", lamp_brightness: 40 }));
    expect(a.rack.meters).toBe("bars");
    vi.mocked(api.setRackSettings).mockRejectedValueOnce(new Error("disk full"));
    await expect(a.setRack({ deck_face: "transport" })).rejects.toThrow("disk full");
    expect(a.rack.deck_face).toBe("cd");
  });

  it("leaving rack drops the shell flag", async () => {
    const a = createAppearance();
    await a.init();
    await a.setMode("atmosphere");
    expect(a.rackShell).toBe(false);
    expect(a.vinylRecords).toBe(false);
    expect(api.setUiMode).toHaveBeenCalledWith("atmosphere");
  });

  it("a mode switch applies the look the backend remembered for that mode", async () => {
    const a = createAppearance();
    await a.init();
    vi.mocked(api.setUiMode).mockResolvedValueOnce({
      typeface: "system", custom_typeface: "", density: "compact", row_separators: false,
      cover_shape: "sleeve", player_bar_style: "floating", queue_style: "floating",
      hover_panels: true, dynamic_color: "accent",
    });
    await a.setMode("instrument");
    expect(a.typeface).toBe("system");
    expect(a.density).toBe("compact");
    expect(a.rowSeparators).toBe(false);
    expect(a.coverShape).toBe("sleeve");
    expect(a.playerBarStyle).toBe("floating");
    expect(a.queueStyle).toBe("floating");
    expect(a.hoverPanels).toBe(true);
    expect(a.dynamicColor).toBe("accent");
    expect(document.documentElement.dataset.density).toBe("compact");
  });

  it("a slow answer for a mode already left is ignored", async () => {
    const a = createAppearance();
    await a.init();
    const before = a.density;
    let answer!: (look: never) => void;
    vi.mocked(api.setUiMode).mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
    const first = a.setMode("instrument");
    void a.setMode("atmosphere");
    answer({ density: "compact", dynamic_color: "off" } as never);
    await first;
    expect(a.density).toBe(before);
    expect(a.dynamicColorSetting).toBe("full");
  });

  it("auto analyzer never duplicates the amp's spectrum", () => {
    const rack = defaultRackSettings();
    expect(resolveAnalyzer(rack)).toBe("spectrum");
    expect(resolveAnalyzer({ ...rack, meters: "spectrum" })).toBe("recorder");
    expect(resolveAnalyzer({ ...rack, meters: "spectrum", analyzer: "spectrum" })).toBe("spectrum");
    expect(resolveAnalyzer({ ...rack, analyzer: "recorder" })).toBe("recorder");
    expect(resolveAnalyzer({ ...rack, analyzer: "tuner" })).toBe("tuner");
    expect(resolveAnalyzer({ ...rack, meters: "spectrum", analyzer: "eq" })).toBe("eq");
  });

  it("defaults and clamps", () => {
    expect(defaultRackSettings()).toEqual({ deck_face: "display", meters: "needles", analyzer: "auto", lamp: "amber", eq_unit: true, lamp_brightness: 100 });
    expect(clampLampBrightness(10)).toBe(40);
    expect(clampLampBrightness(150)).toBe(100);
    expect(clampLampBrightness(Number.NaN)).toBe(100);
  });
});

describe("clampQueueWidth", () => {
  it("clamps to the 260–420 dock range", () => {
    expect(clampQueueWidth(100)).toBe(260);
    expect(clampQueueWidth(320)).toBe(320);
    expect(clampQueueWidth(999)).toBe(420);
    expect(clampQueueWidth(319.6)).toBe(320);
  });
});

describe("clampZoom", () => {
  it("rounds to steps of ten within 80–150 (mirrors clamp_zoom)", () => {
    expect(clampZoom(0)).toBe(80);
    expect(clampZoom(104)).toBe(100);
    expect(clampZoom(105)).toBe(110);
    expect(clampZoom(999)).toBe(150);
    expect(clampZoom(Number.NaN)).toBe(100);
  });
});

describe("fontStack", () => {
  it("bundled and system picks", () => {
    expect(fontStack("manrope", "")).toBe('"Manrope", var(--font-cjk, system-ui), sans-serif');
    expect(fontStack("inter", "")).toBe('"Inter", var(--font-cjk, system-ui), sans-serif');
    expect(fontStack("system", "")).toBe("var(--font-cjk, system-ui), sans-serif");
  });

  it("custom names get quoted and fall back to system-ui", () => {
    expect(fontStack("custom", "Commit Mono")).toBe('"Commit Mono", var(--font-cjk, system-ui), sans-serif');
    expect(fontStack("custom", "  ")).toBe("var(--font-cjk, system-ui), sans-serif");
  });

  /// Review Focus: quotes and backslashes in a custom name must not break
  /// out of the CSS value.
  it("strips css-breaking characters from custom names", () => {
    expect(fontStack("custom", 'Evil"; } * { display:none')).toBe(
      '"Evil; } * { display:none", var(--font-cjk, system-ui), sans-serif',
    );
    expect(fontStack("custom", "a\\b")).toBe('"ab", var(--font-cjk, system-ui), sans-serif');
  });
});

describe("resolveTypeface", () => {
  it("auto follows the mode default", () => {
    expect(resolveTypeface("auto", "atmosphere")).toBe("manrope");
    expect(resolveTypeface("auto", "instrument")).toBe("inter");
    expect(resolveTypeface("auto", "rack")).toBe("manrope");
  });
  it("explicit picks always win", () => {
    expect(resolveTypeface("system", "atmosphere")).toBe("system");
    expect(resolveTypeface("custom", "instrument")).toBe("custom");
  });
});

describe("Studio's Desktop tone", () => {
  const tone: DeskTone = {
    dark: false, background: "#eff1f5", surface_1: "#e6e9ef", surface_2: "#e0e2e8", surface_3: "#dadce2", float: "#e6e9ef",
    text: "#3b3e55", text_muted: "#5c5f77", line: "#bcc0cc", error: null, success: null, warning: null,
  };
  const colors: DesktopColors = { tone, sources: ["gtk"], chosen: "auto", file: "~/.config/oxitide/colors.toml", problem: null };
  let props: Record<string, string>;
  let dataset: Record<string, string>;

  beforeEach(() => {
    props = {};
    dataset = {};
    const style = {
      setProperty: (name: string, value: string) => (props[name] = value),
      removeProperty: (name: string) => delete props[name],
    };
    vi.stubGlobal("document", { documentElement: { dataset, style } });
    vi.stubGlobal("window", { matchMedia: () => ({ matches: true, addEventListener: () => {} }) });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  });
  afterEach(() => vi.unstubAllGlobals());

  const start = async (ui: object) => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { mode: "instrument", theme: "dark", dynamic_color: "full", typeface: "auto", ...ui } } as never);
    const a = createAppearance();
    await a.init();
    return a;
  };

  it("is as light as the desktop, and gives the page back to Studio's own tones", async () => {
    vi.mocked(api.getDesktopColors).mockResolvedValue(colors);
    const a = await start({ instrument_tone: "desktop" });
    await vi.waitFor(() => expect(a.deskTone).toEqual(tone));
    expect(a.resolvedTheme).toBe("light");
    expect(dataset).toMatchObject({ theme: "light", tone: "desktop", desk: "" });
    expect(props["--bg"]).toBe("#eff1f5");
    // A chosen accent is fitted to the tone's own surface.
    expect(a.accentLook).toMatchObject({ theme: "light", tone: "desktop", ground: "#dadce2" });
    await a.setInstrumentTone("black");
    expect(a.deskTone).toBeNull();
    expect(a.resolvedTheme).toBe("dark");
    expect(props["--bg"]).toBeUndefined();
    expect(dataset.desk).toBeUndefined();
  });

  it("is Neutral where the desktop has no colours, and follows the ones that come later", async () => {
    vi.mocked(api.getDesktopColors).mockResolvedValue({ ...colors, tone: null });
    const a = await start({ instrument_tone: "desktop" });
    await vi.waitFor(() => expect(a.desktopColors).not.toBeUndefined());
    expect(a.deskTone).toBeNull();
    expect(dataset.theme).toBe("dark");
    a.desktopColorsChanged(colors);
    expect(props["--text"]).toBe("#3b3e55");
  });

  it("is asked for only when Studio uses it", async () => {
    vi.mocked(api.getDesktopColors).mockClear();
    await start({ instrument_tone: "warm" });
    await start({ mode: "atmosphere", instrument_tone: "desktop" });
    expect(api.getDesktopColors).not.toHaveBeenCalled();
  });
});

describe("resolveAccent", () => {
  it("reads a config from before the accent had a source", () => {
    expect(resolveAccent(undefined, "off")).toBe("oxitide");
    expect(resolveAccent(null, "accent")).toBe("cover");
    expect(resolveAccent("purple", "full")).toBe("cover");
    expect(resolveAccent("system", "off")).toBe("system");
  });
});

describe("resolveDynamicColor", () => {
  it("applies the setting as chosen in atmosphere and instrument", () => {
    expect(resolveDynamicColor("full", "atmosphere")).toBe("full");
    expect(resolveDynamicColor("full", "instrument")).toBe("full");
    expect(resolveDynamicColor("accent", "atmosphere")).toBe("accent");
    expect(resolveDynamicColor("off", "atmosphere")).toBe("off");
  });
  it("is always off in rack", () => {
    expect(resolveDynamicColor("full", "rack")).toBe("off");
  });
});

describe("oneko setting", () => {
  beforeEach(() => {
    vi.stubGlobal("window", {
      matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    });
    vi.stubGlobal("document", {
      documentElement: { dataset: {}, style: { setProperty: () => {} } },
    });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: vi.fn() });
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { oneko: true, theme: "dark" } } as never);
    vi.mocked(api.setOneko).mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("init reads ui.oneko and setOneko updates the singleton", async () => {
    const appearance = createAppearance();
    await appearance.init();
    expect(appearance.oneko).toBe(true);
    await appearance.setOneko(false);
    expect(appearance.oneko).toBe(false);
    expect(api.setOneko).toHaveBeenCalledWith(false);
  });

  it("setOneko rolls back when persistence fails", async () => {
    vi.mocked(api.setOneko).mockRejectedValueOnce(new Error("disk full"));
    await expect(appearance.setOneko(true)).rejects.toThrow("disk full");
    expect(appearance.oneko).toBe(false);
  });
});

describe("catjam settings", () => {
  beforeEach(() => {
    vi.stubGlobal("window", {
      matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    });
    vi.stubGlobal("document", {
      documentElement: { dataset: {}, style: { setProperty: () => {} } },
    });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: vi.fn() });
    vi.mocked(api.setCatjam).mockResolvedValue(undefined);
    vi.mocked(api.setCatjamCoat).mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("defaults to off and white", () => {
    const appearance = createAppearance();
    expect(appearance.catjam).toBe(false);
    expect(appearance.catjamCoat).toBe("white");
  });

  it("init reads the flag and coat, and the setters persist them", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { catjam: true, catjam_coat: "tuxedo", theme: "dark" } } as never);
    const appearance = createAppearance();
    await appearance.init();
    expect(appearance.catjam).toBe(true);
    expect(appearance.catjamCoat).toBe("tuxedo");
    await appearance.setCatjam(false);
    await appearance.setCatjamCoat("ginger");
    expect(appearance.catjam).toBe(false);
    expect(appearance.catjamCoat).toBe("ginger");
    expect(api.setCatjam).toHaveBeenCalledWith(false);
    expect(api.setCatjamCoat).toHaveBeenCalledWith("ginger");
  });

  it("an unknown stored coat reads as white", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { catjam_coat: "calico", theme: "dark" } } as never);
    const appearance = createAppearance();
    await appearance.init();
    expect(appearance.catjamCoat).toBe("white");
  });

  it("reads, clamps and persists the size", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { catjam_scale: 900, theme: "dark" } } as never);
    vi.mocked(api.setCatjamScale).mockImplementation(async (p: number) => p);
    const appearance = createAppearance();
    expect(appearance.catjamScale).toBe(125);
    await appearance.init();
    expect(appearance.catjamScale).toBe(200);
    await appearance.setCatjamScale(150);
    expect(appearance.catjamScale).toBe(150);
    expect(api.setCatjamScale).toHaveBeenCalledWith(150);
    vi.mocked(api.setCatjamScale).mockRejectedValueOnce(new Error("disk full"));
    await expect(appearance.setCatjamScale(100)).rejects.toThrow("disk full");
    expect(appearance.catjamScale).toBe(150);
  });

  it("reads, clamps and persists the interface zoom", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { zoom: 300, theme: "dark" } } as never);
    vi.mocked(api.setZoom).mockImplementation(async (p: number) => p);
    const appearance = createAppearance();
    expect(appearance.zoom).toBe(100);
    await appearance.init();
    expect(appearance.zoom).toBe(150);
    await appearance.setZoom(124);
    expect(appearance.zoom).toBe(120);
    expect(api.setZoom).toHaveBeenCalledWith(120);
    // At a bound, another step is a no-op (no write).
    await appearance.setZoom(70);
    await appearance.setZoom(60);
    expect(api.setZoom).toHaveBeenCalledTimes(2);
    vi.mocked(api.setZoom).mockRejectedValueOnce(new Error("disk full"));
    await expect(appearance.setZoom(100)).rejects.toThrow("disk full");
    expect(appearance.zoom).toBe(80);
  });

  it("the setters roll back when persistence fails", async () => {
    const appearance = createAppearance();
    vi.mocked(api.setCatjam).mockRejectedValueOnce(new Error("disk full"));
    vi.mocked(api.setCatjamCoat).mockRejectedValueOnce(new Error("disk full"));
    await expect(appearance.setCatjam(true)).rejects.toThrow("disk full");
    await expect(appearance.setCatjamCoat("black")).rejects.toThrow("disk full");
    expect(appearance.catjam).toBe(false);
    expect(appearance.catjamCoat).toBe("white");
  });
});

describe("panel styles", () => {
  beforeEach(() => {
    vi.stubGlobal("window", {
      matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    });
    vi.stubGlobal("document", {
      documentElement: { dataset: {}, style: { setProperty: () => {} } },
    });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: vi.fn() });
    vi.mocked(api.setPlayerBarStyle).mockResolvedValue(undefined);
    vi.mocked(api.setQueueStyle).mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("default to docked, read the config, and the setters persist them", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({
      ui: { theme: "dark", player_bar_style: "floating", queue_style: "floating" },
    } as never);
    const appearance = createAppearance();
    expect(appearance.playerBarStyle).toBe("docked");
    expect(appearance.queueStyle).toBe("docked");
    await appearance.init();
    expect(appearance.playerBarStyle).toBe("floating");
    expect(appearance.queueStyle).toBe("floating");
    await appearance.setPlayerBarStyle("docked");
    await appearance.setQueueStyle("docked");
    expect(appearance.playerBarStyle).toBe("docked");
    expect(appearance.queueStyle).toBe("docked");
    expect(api.setPlayerBarStyle).toHaveBeenCalledWith("docked");
    expect(api.setQueueStyle).toHaveBeenCalledWith("docked");
  });

  it("an unknown or missing stored style reads as docked", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { theme: "dark", player_bar_style: "hovering" } } as never);
    const appearance = createAppearance();
    await appearance.init();
    expect(appearance.playerBarStyle).toBe("docked");
    expect(appearance.queueStyle).toBe("docked");
  });

  it("the setters roll back when persistence fails", async () => {
    const appearance = createAppearance();
    vi.mocked(api.setPlayerBarStyle).mockRejectedValueOnce(new Error("disk full"));
    vi.mocked(api.setQueueStyle).mockRejectedValueOnce(new Error("disk full"));
    await expect(appearance.setPlayerBarStyle("floating")).rejects.toThrow("disk full");
    await expect(appearance.setQueueStyle("floating")).rejects.toThrow("disk full");
    expect(appearance.playerBarStyle).toBe("docked");
    expect(appearance.queueStyle).toBe("docked");
  });
});

describe("sidebar record", () => {
  beforeEach(() => {
    vi.stubGlobal("window", {
      matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    });
    vi.stubGlobal("document", {
      documentElement: { dataset: {}, style: { setProperty: () => {} } },
    });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: vi.fn() });
    vi.mocked(api.setSidebarRecordSize).mockResolvedValue(undefined);
    vi.mocked(api.setSidebarRecordFade).mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("defaults to large with the long fade, reads the config, and the setters persist", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({
      ui: { theme: "dark", sidebar_record_size: "medium", sidebar_record_fade: "medium" },
    } as never);
    const appearance = createAppearance();
    expect(appearance.sidebarRecordSize).toBe("large");
    expect(appearance.sidebarRecordFade).toBe("long");
    await appearance.init();
    expect(appearance.sidebarRecordSize).toBe("medium");
    expect(appearance.sidebarRecordFade).toBe("medium");
    await appearance.setSidebarRecordSize("large");
    await appearance.setSidebarRecordFade("long");
    expect(appearance.sidebarRecordSize).toBe("large");
    expect(appearance.sidebarRecordFade).toBe("long");
    expect(api.setSidebarRecordSize).toHaveBeenCalledWith("large");
    expect(api.setSidebarRecordFade).toHaveBeenCalledWith("long");
  });

  it("an unknown or missing stored value keeps the default", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { theme: "dark", sidebar_record_size: "huge" } } as never);
    const appearance = createAppearance();
    await appearance.init();
    expect(appearance.sidebarRecordSize).toBe("large");
    expect(appearance.sidebarRecordFade).toBe("long");
  });

  it("the setters roll back when persistence fails", async () => {
    const appearance = createAppearance();
    vi.mocked(api.setSidebarRecordSize).mockRejectedValueOnce(new Error("disk full"));
    vi.mocked(api.setSidebarRecordFade).mockRejectedValueOnce(new Error("disk full"));
    await expect(appearance.setSidebarRecordSize("medium")).rejects.toThrow("disk full");
    await expect(appearance.setSidebarRecordFade("medium")).rejects.toThrow("disk full");
    expect(appearance.sidebarRecordSize).toBe("large");
    expect(appearance.sidebarRecordFade).toBe("long");
  });
});

describe("grain and the panels' glass", () => {
  let vars: Record<string, string>;
  let dataset: Record<string, string>;
  beforeEach(() => {
    vars = {};
    dataset = {};
    vi.stubGlobal("window", { matchMedia: () => ({ matches: false, addEventListener: () => {} }) });
    vi.stubGlobal("document", {
      documentElement: { dataset, style: { setProperty: (k: string, v: string) => (vars[k] = v) } },
    });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: vi.fn() });
    vi.mocked(api.setUiMode).mockResolvedValue(undefined as never);
    vi.mocked(api.setGrain).mockResolvedValue(undefined);
    vi.mocked(api.setPanelGlass).mockImplementation(async (glass) => glass);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("clamps to the backend's ranges and fills what is missing", () => {
    expect(clampPanelGlass({})).toEqual({ dim: 40, blur: 28 });
    expect(clampPanelGlass({ dim: 0, blur: 400 })).toEqual({ dim: 10, blur: 60 });
    expect(clampPanelGlass({ dim: 100, blur: 0 })).toEqual({ dim: 90, blur: 10 });
    expect(clampPanelGlass({ dim: Number.NaN, blur: 14.4 })).toEqual({ dim: 40, blur: 14 });
  });

  it("starts on the defaults and reads the config", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({
      ui: { mode: "atmosphere", theme: "dark", grain: false, panel_dim: 30, panel_blur: 14 },
    } as never);
    const a = createAppearance();
    expect(a.grain).toBe(true);
    expect(a.panelGlass).toEqual({ dim: 40, blur: 28 });
    await a.init();
    expect(a.grain).toBe(false);
    expect(a.panelGlass).toEqual({ dim: 30, blur: 14 });
    expect(dataset.grain).toBe("off");
    expect(vars["--panel-dim"]).toBe("30%");
    expect(vars["--panel-blur"]).toBe("14px");
  });

  it("shows grain and panel glass only in Atmosphere, and keeps both choices in the others", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { mode: "atmosphere", theme: "dark" } } as never);
    const a = createAppearance();
    await a.init();
    expect([a.grain, a.glassPanels]).toEqual([true, true]);
    await a.setMode("instrument");
    expect([a.grain, a.glassPanels, a.grainSetting]).toEqual([false, false, true]);
  });

  it("previews without storing, stores on commit, and goes back when that fails", async () => {
    const a = createAppearance();
    a.previewPanelGlass({ dim: 80 });
    a.previewPanelGlass({ dim: 85 });
    expect(vars["--panel-dim"]).toBe("85%");
    expect(api.setPanelGlass).not.toHaveBeenCalled();
    await a.setPanelGlass({ dim: 90 });
    expect(api.setPanelGlass).toHaveBeenCalledWith({ dim: 90, blur: 28 });
    vi.mocked(api.setPanelGlass).mockRejectedValueOnce(new Error("disk full"));
    a.previewPanelGlass({ blur: 50 });
    await expect(a.setPanelGlass({ blur: 60 })).rejects.toThrow("disk full");
    // Not the value the slider passed on its way: the last one that was stored.
    expect(a.panelGlass).toEqual({ dim: 90, blur: 28 });
    expect(vars["--panel-blur"]).toBe("28px");
  });

  it("puts grain back when it cannot be stored", async () => {
    const a = createAppearance();
    await a.setGrain(false);
    expect(dataset.grain).toBe("off");
    vi.mocked(api.setGrain).mockRejectedValueOnce(new Error("disk full"));
    await expect(a.setGrain(true)).rejects.toThrow("disk full");
    expect(a.grainSetting).toBe(false);
    expect(dataset.grain).toBe("off");
  });

  it("marks a mode change while the rows move, and only a change", async () => {
    vi.useFakeTimers();
    const a = createAppearance();
    await a.setMode("atmosphere");
    expect("switching" in dataset).toBe(false);
    await a.setMode("rack");
    expect("switching" in dataset).toBe(true);
    vi.runAllTimers();
    expect("switching" in dataset).toBe(false);
    vi.useRealTimers();
  });
});

describe("theme", () => {
  let themeMediaListener: ((e: { matches: boolean }) => void) | undefined;

  beforeEach(() => {
    themeMediaListener = undefined;
    vi.stubGlobal("window", {
      matchMedia: (query: string) => ({
        matches: false,
        addEventListener: (_event: string, listener: (e: { matches: boolean }) => void) => {
          if (query === "(prefers-color-scheme: dark)") themeMediaListener = listener;
        },
      }),
    });
    vi.stubGlobal("document", {
      documentElement: { dataset: {}, style: { setProperty: () => {} } },
    });
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: vi.fn() });
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { oneko: false, theme: "system" } } as never);
    vi.mocked(api.setTheme).mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("init resolves system, applies data-theme, and mirrors the setting", async () => {
    const appearance = createAppearance();
    await appearance.init();
    expect(appearance.theme).toBe("system");
    expect(appearance.resolvedTheme).toBe("light"); // matchMedia matches: false
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(document.documentElement.style.colorScheme).toBe("light");
    expect(localStorage.setItem).toHaveBeenCalledWith("oxitide.theme", "system");
  });

  it("setTheme applies and persists", async () => {
    const appearance = createAppearance();
    await appearance.init();
    await appearance.setTheme("dark");
    expect(appearance.resolvedTheme).toBe("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(api.setTheme).toHaveBeenCalledWith("dark");
  });

  /// An embedder may throw on the localStorage property getter itself, before
  /// theme.ts's item-level guards can run; boot must not reject for that.
  it("init survives an embedder whose localStorage getter throws", async () => {
    Object.defineProperty(globalThis, "localStorage", {
      configurable: true,
      get() {
        throw new Error("denied");
      },
    });
    const appearance = createAppearance();
    await expect(appearance.init()).resolves.toBeUndefined();
    expect(appearance.theme).toBe("system");
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("system follows an OS preference change", async () => {
    const appearance = createAppearance();
    await appearance.init();
    expect(appearance.resolvedTheme).toBe("light");
    expect(themeMediaListener).toBeDefined();
    themeMediaListener?.({ matches: true });
    expect(appearance.resolvedTheme).toBe("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(document.documentElement.style.colorScheme).toBe("dark");
  });
});

/// Mode and Studio tone are mirrored like the theme so index.html's pre-paint
/// script draws the first frame in the saved look.
describe("look mirror", () => {
  let stored: Record<string, string>;

  beforeEach(() => {
    stored = {};
    vi.stubGlobal("window", {
      matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    });
    vi.stubGlobal("document", {
      documentElement: { dataset: {}, style: { setProperty: () => {} } },
    });
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => stored[key] ?? null,
      setItem: vi.fn((key: string, value: string) => { stored[key] = value; }),
    });
    vi.mocked(api.setUiMode).mockResolvedValue(undefined as never);
    vi.mocked(api.setInstrumentTone).mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("starts from the mirror before the config arrives", () => {
    stored = { "oxitide.mode": "rack", "oxitide.tone": "black" };
    const a = createAppearance();
    expect(a.mode).toBe("rack");
    expect(a.rackShell).toBe(true);
    expect(a.instrumentTone).toBe("black");
  });

  it("ignores unknown mirrored values", () => {
    stored = { "oxitide.mode": "evil", "oxitide.tone": "plaid" };
    const a = createAppearance();
    expect(a.mode).toBe("atmosphere");
    expect(a.instrumentTone).toBe("warm");
  });

  it("init reconciles the mirror with the config", async () => {
    stored = { "oxitide.mode": "rack", "oxitide.tone": "black" };
    vi.mocked(api.getConfig).mockResolvedValue({
      ui: { mode: "instrument", theme: "dark", instrument_tone: "neutral" },
    } as never);
    const a = createAppearance();
    await a.init();
    expect(a.mode).toBe("instrument");
    expect(document.documentElement.dataset.tone).toBe("neutral");
    expect(stored["oxitide.mode"]).toBe("instrument");
    expect(stored["oxitide.tone"]).toBe("neutral");
  });

  it("setMode and setInstrumentTone write the mirror", async () => {
    vi.mocked(api.getConfig).mockResolvedValue({ ui: { theme: "dark" } } as never);
    const a = createAppearance();
    await a.init();
    await a.setMode("instrument");
    await a.setInstrumentTone("black");
    expect(stored["oxitide.mode"]).toBe("instrument");
    expect(stored["oxitide.tone"]).toBe("black");
    expect(document.documentElement.dataset.tone).toBe("black");
    expect(api.setInstrumentTone).toHaveBeenCalledWith("black");
  });
});
