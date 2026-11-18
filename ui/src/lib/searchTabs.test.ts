import { beforeEach, describe, expect, it } from "vitest";
import type { SourceEntry } from "./sources.svelte";
import {
  canAnswer,
  pickTab,
  rememberedTab,
  resetTabMemory,
  resolveTab,
  searchSources,
  sourceLabel,
  sourceNotice,
  TOP,
} from "./searchTabs";

const entry = (key: string, overrides: Partial<SourceEntry> = {}): SourceEntry => ({
  key,
  kind: key === "tidal" ? "tidal" : "local",
  name: key === "tidal" ? "TIDAL" : "Local",
  state: "ready",
  caps: { search: true, library: false, favorites: false, lyrics: false, artwork: false, tag_editing: false },
  ...overrides,
});

describe("searchSources", () => {
  it("keeps enabled sources with search, in the list's order, including one still to set up", () => {
    const list = [entry("tidal"), entry("local", { state: "needs_setup" })];
    expect(searchSources(list).map((e) => e.key)).toEqual(["tidal", "local"]);
  });

  it("drops a disabled source and one without search", () => {
    const list = [
      entry("tidal", { state: "disabled" }),
      entry("other", { caps: { ...entry("other").caps, search: false } }),
      entry("local"),
    ];
    expect(searchSources(list).map((e) => e.key)).toEqual(["local"]);
  });
});

describe("canAnswer", () => {
  it.each([
    ["ready", true],
    ["offline", true],
    ["needs_setup", false],
    ["signed_out", false],
    ["unavailable", false],
    ["error", false],
    ["disabled", false],
  ] as const)("%s answers: %s", (state, answers) => {
    expect(canAnswer(entry("x", { state }))).toBe(answers);
  });

  it("asks a source the list does not know yet, as TIDAL's search always did", () => {
    expect(canAnswer(undefined)).toBe(true);
  });
});

describe("sourceNotice", () => {
  it("names the state a source cannot answer from", () => {
    expect(sourceNotice(entry("tidal", { state: "signed_out" }))).toEqual({ kind: "signedOut" });
    expect(sourceNotice(entry("local", { state: "needs_setup" }))).toEqual({ kind: "needsSetup" });
    expect(sourceNotice(entry("local", { state: "unavailable" }))).toEqual({ kind: "unavailable" });
    expect(sourceNotice(entry("local", { state: "error", message: "restart OxiTide" }))).toEqual({
      kind: "error",
      detail: "restart OxiTide",
    });
    expect(sourceNotice(entry("local", { state: "error" }))).toEqual({ kind: "error", detail: "" });
  });

  it("has no notice for a source that answers", () => {
    expect(sourceNotice(entry("tidal", { state: "ready" }))).toBeNull();
    expect(sourceNotice(entry("tidal", { state: "offline" }))).toBeNull();
  });
});

describe("sourceLabel", () => {
  it("names Local through its catalog entry and any other source by its own name", () => {
    expect(sourceLabel({ key: "local", name: "Local files" })).toBe("Local");
    expect(sourceLabel({ key: "tidal", name: "TIDAL" })).toBe("TIDAL");
  });
});

describe("resolveTab", () => {
  it("keeps a tab whose source is still a tab, and falls back to Top otherwise", () => {
    expect(resolveTab(["tidal", "local"], "local")).toBe("local");
    expect(resolveTab(["tidal"], "local")).toBe(TOP);
    expect(resolveTab([], TOP)).toBe(TOP);
  });
});

describe("tab memory", () => {
  beforeEach(() => resetTabMemory());

  it("starts a new entry on the tab picked last in the session", () => {
    expect(rememberedTab(1)).toBe(TOP);
    pickTab(1, "local");
    expect(rememberedTab(2)).toBe("local");
  });

  it("returns Back to the entry on its own tab", () => {
    pickTab(1, "local");
    pickTab(2, "tidal");
    expect(rememberedTab(1)).toBe("local");
    expect(rememberedTab(2)).toBe("tidal");
  });

  it("forgets everything on reset", () => {
    pickTab(1, "local");
    resetTabMemory();
    expect(rememberedTab(1)).toBe(TOP);
  });
});
