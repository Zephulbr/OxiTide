// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it } from "vitest";
import appSource from "../App.svelte?raw";
import GlassFilters from "./components/GlassFilters.svelte";
import filters from "./components/GlassFilters.svelte?raw";
// @ts-expect-error — the svelte tsconfig has no node types; vitest runs in node.
import { readFileSync } from "node:fs";

const read = (path: string): string => readFileSync(new URL(path, import.meta.url), "utf8").replaceAll("\r\n", "\n");
const glass = read("../styles/glass.css");

/// Every desktop source that can draw glass, by its path under `src/`.
const SOURCES: Record<string, string> = {
  "app.css": read("../app.css"),
  ...Object.fromEntries(
    Object.entries(
      import.meta.glob(["../**/*.svelte", "!../remote/**"], { query: "?raw", import: "default", eager: true }),
    ).map(([path, text]) => [path.replace(/^\.\.\//, "").replace(/^\.\//, "lib/"), text as string]),
  ),
};

/// Glass that lies on an opaque picture: the sharp original never shows through it, so it needs
/// no frost. Each with what it lies on.
const ON_A_PICTURE: Record<string, string> = {
  "lib/components/FolderArt.svelte": "the folder mark, on the folder's cover",
  "lib/components/MediaCard.svelte": "the mix badge, on the card's cover",
  "views/Playlists.svelte": "the shuffle key, on the playlist's cover",
};
/// Glass with no page behind it.
const DOCKED = [".sidebar {", ".queue {"];

/// The `backdrop-filter`s of a stylesheet, each with its rule's opening line.
function filtersOf(source: string): { rule: string; value: string }[] {
  const lines = source.split("\n");
  const found: { rule: string; value: string }[] = [];
  let rule = "";
  for (const line of lines) {
    if (/\{\s*$/.test(line)) rule = line.trim();
    const value = /^\s*backdrop-filter:\s*(.+);/.exec(line)?.[1];
    if (value && value !== "none") found.push({ rule, value });
  }
  return found;
}

afterEach(cleanup);

describe("floating glass", () => {
  // Under a window material the blurred copy of the page is see-through, and the sharp page shows
  // through it (spike finding 9). A surface that floats over the page needs the frost or the
  // panels' glass; a new one that forgets it would look right everywhere but in Glass.
  it("is frosted wherever it can lie over the page", () => {
    const seen = new Set<string>();
    const bare: string[] = [];
    for (const [path, source] of Object.entries(SOURCES)) {
      for (const { rule, value } of filtersOf(source)) {
        if (["--glass-frost", "--panel-glass", "--panel-hold", "var(--hold)"].some((glass) => value.includes(glass))) continue;
        if (path in ON_A_PICTURE) seen.add(path);
        else if (!(path === "app.css" && DOCKED.includes(rule))) bare.push(`${path} ${rule} ${value}`);
      }
    }
    expect(bare).toEqual([]);
    // The list names only files that still need it.
    expect([...seen].sort()).toEqual(Object.keys(ON_A_PICTURE).sort());
  });

  it("draws every floating panel with the shared glass and fill", () => {
    const panels: [string, string][] = [
      ["app.css", ".player::before {"],
      ["app.css", ".queue.floating {"],
      ["lib/components/Sidebar.svelte", ".sidebar.peek {"],
      ["lib/components/SeekBar.svelte", ".seek-cap {"],
      ["views/Mini.svelte", ".queue-sheet {"],
    ];
    for (const [path, rule] of panels) {
      const hit = filtersOf(SOURCES[path]).find((f) => f.rule === rule);
      expect(hit?.value, `${path} ${rule}`).toBe("var(--panel-glass, blur(var(--glass-blur)))");
    }
  });

  it("points at filters that are mounted once, outside the views", () => {
    const ids = [...glass.matchAll(/url\(#([\w-]+)\)/g)].map((m) => m[1]);
    expect(ids.sort()).toEqual(["glass-frost", "glass-panel", "glass-panel-acrylic", "glass-panel-mica"]);
    render(GlassFilters);
    for (const id of ids) expect(document.getElementById(id)?.namespaceURI, id).toBe("http://www.w3.org/2000/svg");
    expect(appSource.split("<GlassFilters />")).toHaveLength(2);
    expect(appSource.indexOf("<GlassFilters />")).toBeGreaterThan(appSource.lastIndexOf("{:else if"));
  });

  describe("holds bright covers down in dark", () => {
    const rows = /<feColorMatrix[^>]*values="([^"]+)"/.exec(filters)![1].trim().split(/\s+/).map(Number);
    /// Black over the page, as opaque as the matrix's last row says.
    const kept = ([r, g, b]: number[]) => 1 - (rows[15] * r + rows[16] * g + rows[17] * b + rows[19]);

    it("lays plain black, so a colour keeps its hue", () => {
      expect(rows).toHaveLength(20);
      expect(rows.slice(0, 15)).toEqual(Array(15).fill(0));
    });

    it("takes a white cover to mid grey, and nothing past it", () => {
      expect(kept([1, 1, 1])).toBeCloseTo(0.5, 5);
      for (let step = 0; step < 20; step++) {
        const grey = step / 20;
        expect(grey * kept([grey, grey, grey])).toBeLessThan(0.5);
      }
    });

    // Halving everything made the panels darker than the page even at the lowest dim.
    it("leaves a dark page nearly as it is", () => {
      expect(kept([0.2, 0.17, 0.14])).toBeGreaterThan(0.9);
      expect(kept([0.37, 0.33, 0.2])).toBeGreaterThan(0.8);
    });
  });

  describe("matches the page around it over a material, in dark", () => {
    const curve = /<feFuncA type="table" tableValues="([^"]+)"/.exec(filters)![1].split(" ").map(Number);
    /// What is left of a brightness: black over it, as opaque as the curve says.
    const held = (v: number) => {
      const at = Math.min(v * (curve.length - 1), curve.length - 1 - 1e-9);
      const i = Math.floor(at);
      return v * (1 - (curve[i] + (curve[i + 1] - curve[i]) * (at - i)));
    };
    const grey = (name: string) => parseInt(new RegExp(`--ground-${name}: #(\\w\\w)`).exec(glass)![1], 16) / 255;

    // With the room colour under it an empty panel was far darker than the page, at any dim.
    it("leaves the glass's own ground alone", () => {
      for (const name of ["acrylic", "mica"]) expect(held(grey(name))).toBe(grey(name));
      expect(grey("acrylic")).toBeGreaterThan(grey("mica"));
    });

    it("holds bright covers down further than over the album art, to make up for it", () => {
      for (let step = 0; step <= 20; step++) expect(held(step / 20)).toBeLessThan(0.38);
    });

    it("says nothing about light, whose pass comes later", () => {
      const rules = [...glass.matchAll(/^([^\n{}]+) \{[^}]*(?:--ground-\w+: #|--panel-shade:)/gm)].map((m) => m[1]);
      expect(rules).toHaveLength(2);
      for (const rule of rules) expect(rule).toContain('[data-theme="dark"]');
    });
  });

  // The body and html must let the material through, and nothing that needs a solid room colour may
  // use the see-through one.
  it("opens only the page's own ground to a window material", () => {
    expect(read("../app.css")).toMatch(/^body \{\n {2}background: var\(--canvas\);/m);
    expect(read("../styles/tokens.css")).toContain("--canvas: var(--bg);");
    expect(glass).toMatch(/^:root\[data-material\] \{\n {2}--canvas: transparent;\n\}/m);
    expect(glass).toMatch(/^:root\[data-material\]:not\(\[data-platform="linux"\]\) \{\n {2}--glass-frost: url\(#glass-frost\);\n\}/m);
    const users = Object.entries(SOURCES).filter(([, source]) => source.includes("var(--canvas"));
    expect(users.map(([path]) => path)).toEqual(["app.css"]);
  });

  // WebKitGTK drops a whole `backdrop-filter` with a `url()` in it, blur included, and still says that
  // it supports it (Linux spec, F1). A token with one may not reach Linux.
  it("keeps every SVG filter away from Linux", () => {
    const rules = [...glass.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^}]*)\}/g)];
    const withUrl = rules.filter(([, , body]) => body.includes("url("));
    expect(withUrl.length).toBeGreaterThan(2);
    for (const [, selector] of withUrl) expect(selector).toContain(':not([data-platform="linux"])');
  });

  it("stays off the phone page, which shares modes.css, and off Linux", () => {
    expect(read("../styles/modes.css")).not.toContain("--panel-");
    expect(read("../remote/main.ts")).not.toContain("glass.css");
    const rules = [...glass.matchAll(/^:root[^{]*(?=\{)/gm)].map((m) => m[0]).filter((s) => !s.includes("data-grain") && !s.includes("data-material") && s.trim() !== ':root[data-platform="linux"]');
    expect(rules.length).toBeGreaterThan(0);
    for (const rule of rules) {
      for (const selector of rule.split(",\n")) expect(selector).toContain(':not([data-platform="linux"])');
    }
  });
});
