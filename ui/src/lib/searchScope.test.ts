import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SourceEntry } from "./sources.svelte";

const apiMock = vi.hoisted(() => ({ setSearchScope: vi.fn() }));
vi.mock("./api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./api")>();
  return { ...actual, api: { ...actual.api, ...apiMock } };
});

import { ALL, inScope, resolveScope, scopeOptions, scopePlaceholder, searchScope, stepScope } from "./searchScope.svelte";

const entry = (key: string, overrides: Partial<SourceEntry> = {}): SourceEntry => ({
  key,
  kind: key === "tidal" ? "tidal" : "local",
  name: key === "tidal" ? "TIDAL" : "Local",
  state: "ready",
  caps: { search: true, library: false, favorites: false, lyrics: false, artwork: false, tag_editing: false },
  ...overrides,
});

const both = [entry("tidal"), entry("local")];

beforeEach(() => {
  searchScope.reset();
  apiMock.setSearchScope.mockReset().mockResolvedValue(undefined);
});

describe("scopeOptions", () => {
  it("is All, then each source that searches, in the list's order, each in its own colour", () => {
    expect(scopeOptions(both).map((option) => [option.value, option.label, option.icon, option.tone])).toEqual([
      [ALL, "All", "library", ALL],
      ["tidal", "TIDAL", "tidal", "tidal"],
      ["local", "Local", "hard-drive", "local"],
    ]);
  });

  it("is empty while fewer than two sources search", () => {
    expect(scopeOptions([entry("tidal"), entry("local", { state: "disabled" })])).toEqual([]);
    expect(scopeOptions([])).toEqual([]);
  });
});

describe("resolveScope", () => {
  it("keeps a scope whose source still searches, else All", () => {
    expect(resolveScope(both, "local")).toBe("local");
    expect(resolveScope(both, ALL)).toBe(ALL);
    expect(resolveScope([...both, entry("nas", { state: "disabled" })], "nas")).toBe(ALL);
  });

  it("is the one source that searches when there is only one", () => {
    expect(resolveScope([entry("tidal"), entry("local", { state: "disabled" })], ALL)).toBe("tidal");
    expect(resolveScope([entry("tidal", { state: "disabled" }), entry("local")], "tidal")).toBe("local");
  });

  it("keeps the wanted scope before the source list has loaded", () => {
    expect(resolveScope([], ALL)).toBe(ALL);
  });
});

describe("inScope", () => {
  it("asks every source under All and only its own source otherwise", () => {
    expect(inScope(ALL, "tidal")).toBe(true);
    expect(inScope("local", "local")).toBe(true);
    expect(inScope("local", "tidal")).toBe(false);
  });
});

describe("stepScope", () => {
  it("moves forward and back through the options, wrapping", () => {
    expect(stepScope(both, ALL, 1)).toBe("tidal");
    expect(stepScope(both, "local", 1)).toBe(ALL);
    expect(stepScope(both, ALL, -1)).toBe("local");
  });

  it("starts from All when the current scope is gone, and is null with no switch", () => {
    expect(stepScope(both, "nas", 1)).toBe("tidal");
    expect(stepScope([entry("tidal")], ALL, 1)).toBeNull();
  });
});

describe("scopePlaceholder", () => {
  it("names the scope", () => {
    expect(scopePlaceholder(both, ALL)).toBe("Search your sources");
    expect(scopePlaceholder(both, "tidal")).toBe("Search TIDAL");
    expect(scopePlaceholder(both, "local")).toBe("Search Local");
  });

  it("says Search TIDAL when TIDAL is the only source that searches", () => {
    expect(scopePlaceholder([entry("tidal"), entry("local", { state: "disabled" })], ALL)).toBe("Search TIDAL");
  });
});

describe("searchScope", () => {
  it("loads the config's scope, and saves a new pick once", () => {
    searchScope.load("local");
    expect(searchScope.value).toBe("local");
    searchScope.pick("local");
    expect(apiMock.setSearchScope).not.toHaveBeenCalled();
    searchScope.pick("tidal");
    expect(searchScope.value).toBe("tidal");
    expect(apiMock.setSearchScope).toHaveBeenCalledWith("tidal");
  });

  it("hands the scope keys to the newest field on screen, and to none once released", () => {
    const first = vi.fn();
    const second = vi.fn();
    expect(searchScope.canStep).toBe(false);
    const releaseFirst = searchScope.attach(first);
    const releaseSecond = searchScope.attach(second);
    searchScope.step(1);
    expect(second).toHaveBeenCalledWith(1);
    expect(first).not.toHaveBeenCalled();
    releaseSecond();
    searchScope.step(-1);
    expect(first).toHaveBeenCalledWith(-1);
    releaseFirst();
    expect(searchScope.canStep).toBe(false);
  });

  it("keeps the pick when saving fails", async () => {
    apiMock.setSearchScope.mockRejectedValue("disk full");
    searchScope.pick("local");
    await Promise.resolve();
    expect(searchScope.value).toBe("local");
  });
});
