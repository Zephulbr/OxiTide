import { describe, expect, it } from "vitest";
// @ts-expect-error — the svelte tsconfig has no node types; vitest runs in node.
import { readFileSync } from "node:fs";

const html = readFileSync(new URL("../../index.html", import.meta.url), "utf8");

interface WindowStub {
  matchMedia?: (query: string) => { matches: boolean };
}

interface BootResult {
  theme: string | undefined;
  colorScheme: string | undefined;
  mode?: string;
  tone?: string;
  material?: string;
  tint?: string;
  bg?: string;
}

function runBootScript(options: {
  stored?: string | null;
  /// Other mirrored keys (`oxitide.mode`, `oxitide.tone`).
  look?: Record<string, string>;
  throws?: boolean;
  prefersDark?: boolean;
  withMatchMedia?: boolean;
} = {}): BootResult {
  const body = html.match(/<script>([\s\S]*?)<\/script>/);
  expect(body, "index.html should have a plain inline boot script").not.toBeNull();
  const dataset: Record<string, string> = {};
  const style: Record<string, string> = {};
  const vars: Record<string, string> = {};
  const localStorage = {
    getItem: (key: string) => {
      if (options.throws) throw new Error("storage unavailable");
      if (key === "oxitide.theme") return options.stored ?? null;
      return options.look?.[key] ?? null;
    },
  };
  const window: WindowStub = {};
  if (options.withMatchMedia !== false) {
    window.matchMedia = () => ({ matches: options.prefersDark ?? false });
  }
  new Function("window", "localStorage", "document", body![1])(
    window,
    localStorage,
    { documentElement: { dataset, style: Object.assign(style, { setProperty: (k: string, v: string) => (vars[k] = v) }) } },
  );
  const result: BootResult = { theme: dataset.theme, colorScheme: style.colorScheme };
  if (dataset.mode) result.mode = dataset.mode;
  if (vars["--bg"]) result.bg = vars["--bg"];
  if (dataset.tone) result.tone = dataset.tone;
  if (dataset.material) result.material = dataset.material;
  if (vars["--tint-alpha"]) result.tint = vars["--tint-alpha"];
  return result;
}

describe("theme boot script", () => {
  it("runs before the module script", () => {
    const boot = html.indexOf("oxitide.theme");
    const module = html.indexOf('type="module"');
    expect(boot).toBeGreaterThan(-1);
    expect(module).toBeGreaterThan(-1);
    expect(boot).toBeLessThan(module);
  });

  it("applies an explicit dark mirror", () => {
    expect(runBootScript({ stored: "dark" })).toEqual({
      theme: "dark",
      colorScheme: "dark",
    });
  });

  it("applies an explicit light mirror", () => {
    expect(runBootScript({ stored: "light" })).toEqual({
      theme: "light",
      colorScheme: "light",
    });
  });

  it("resolves system against a dark OS preference", () => {
    expect(runBootScript({ stored: "system", prefersDark: true }).theme).toBe("dark");
  });

  it("resolves system against a light OS preference", () => {
    expect(runBootScript({ stored: "system", prefersDark: false }).theme).toBe("light");
  });

  it("defaults an absent mirror to dark", () => {
    expect(runBootScript({ stored: null }).theme).toBe("dark");
  });

  it("defaults a corrupt mirror to dark", () => {
    expect(runBootScript({ stored: "junk", prefersDark: false }).theme).toBe("dark");
  });

  it("defaults an unreadable store to dark", () => {
    expect(runBootScript({ throws: true, prefersDark: false }).theme).toBe("dark");
  });

  it("defaults system without matchMedia to dark", () => {
    expect(runBootScript({ stored: "system", withMatchMedia: false }).theme).toBe("dark");
  });

  it("applies the mirrored mode and Studio tone", () => {
    expect(
      runBootScript({ stored: "dark", look: { "oxitide.mode": "instrument", "oxitide.tone": "black" } }),
    ).toEqual({ theme: "dark", colorScheme: "dark", mode: "instrument", tone: "black" });
  });

  it("keeps Rack's colour scheme dark in the light theme", () => {
    expect(runBootScript({ stored: "light", look: { "oxitide.mode": "rack" } })).toEqual({
      theme: "light",
      colorScheme: "dark",
      mode: "rack",
    });
  });

  it("skips unknown or unreadable mode and tone mirrors", () => {
    expect(runBootScript({ look: { "oxitide.mode": "junk", "oxitide.tone": "plaid" } })).toEqual({
      theme: "dark",
      colorScheme: "dark",
    });
    expect(runBootScript({ throws: true })).toEqual({ theme: "dark", colorScheme: "dark" });
  });

  describe("Glass", () => {
    const glass = (look: Record<string, string> = {}) =>
      runBootScript({ look: { "oxitide.mode": "glass", "oxitide.material": "acrylic", "oxitide.tint": "20", ...look } });

    it("is Atmosphere over its material, at the tint it had", () => {
      expect(glass()).toEqual({ theme: "dark", colorScheme: "dark", mode: "atmosphere", material: "acrylic", tint: "20%" });
      expect(glass({ "oxitide.material": "mica", "oxitide.tint": "0" })).toMatchObject({ material: "mica", tint: "0%" });
    });

    it("is plain Atmosphere when it showed no material last", () => {
      for (const material of ["none", "junk", ""]) {
        expect(glass({ "oxitide.material": material })).toEqual({ theme: "dark", colorScheme: "dark", mode: "atmosphere" });
      }
    });

    it("keeps a material out of the other modes", () => {
      expect(glass({ "oxitide.mode": "instrument" }).material).toBeUndefined();
      expect(glass({ "oxitide.mode": "atmosphere" }).material).toBeUndefined();
    });

    it("takes the default tint for one it cannot read", () => {
      const boot = glass({ "oxitide.tint": "20%;color:red" });
      expect(boot.material).toBe("acrylic");
      expect(boot.tint).toBeUndefined();
    });

    // The tint lies under every view from the first frame, so it is markup, not a component.
    it("has the tint layer in the page, under the boot screen", () => {
      expect(html.indexOf('id="tint"')).toBeGreaterThan(-1);
      expect(html.indexOf('id="tint"')).toBeLessThan(html.indexOf('id="boot"'));
      expect(html).toContain("html[data-material], html[data-material] #boot { background: transparent; }");
      expect(html).toMatch(/#tint \{ display: none;[^}]*z-index: -1;/);
    });
  });

  it("draws Studio's Desktop tone as the desktop was last", () => {
    const desk = JSON.stringify({ dark: false, background: "#eff1f5", text: "#4c4f69" });
    const look = { "oxitide.mode": "instrument", "oxitide.tone": "desktop", "oxitide.desk": desk };
    const light = runBootScript({ stored: "dark", look });
    expect(light).toMatchObject({ theme: "light", colorScheme: "light", tone: "desktop", bg: "#eff1f5" });
    // Another mode has its own room, and a broken mirror changes nothing.
    expect(runBootScript({ stored: "dark", look: { ...look, "oxitide.mode": "atmosphere" } }).theme).toBe("dark");
    for (const bad of ["", "null", "{", JSON.stringify({ background: "url(x)", text: "#000000" })]) {
      const result = runBootScript({ stored: "dark", look: { ...look, "oxitide.desk": bad } });
      expect(result.theme).toBe("dark");
      expect(result.bg).toBeUndefined();
    }
  });
});
