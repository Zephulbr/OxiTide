import { describe, expect, it } from "vitest";
import bundled from "virtual:release-notes";
import type { ReleaseEntry } from "./api";
import { compareVersions, historyUpTo, inlineTokens, issueUrl, notesSince, releaseUrl } from "./releaseNotes";

const entry = (version: string): ReleaseEntry => ({ version, summary: `OxiTide ${version}.`, before: [], sections: [] });
const versions = (entries: ReleaseEntry[]) => entries.map((e) => e.version);

describe("bundled release notes", () => {
  it("carry every published release, parsed like the manifest's", () => {
    const shown = versions(bundled);
    expect(shown).toContain("1.0.0");
    expect(shown).toContain("1.1.16");
    for (const e of bundled) {
      expect(e.summary.length).toBeGreaterThan(20);
      for (const section of e.sections) expect(["new", "improvements", "fixes"]).toContain(section.kind);
    }
  });
});

describe("versions", () => {
  it("compare numerically, prereleases before their release", () => {
    expect(compareVersions("1.10.0", "1.9.9")).toBeGreaterThan(0);
    expect(compareVersions("2.0.0-1", "2.0.0")).toBeLessThan(0);
    expect(compareVersions("2.0.0-2", "2.0.0-10")).toBeLessThan(0);
    expect(compareVersions("1.2.0", "1.2.0")).toBe(0);
    expect(compareVersions("garbage", "1.2.0")).toBe(0);
  });
});

describe("notesSince", () => {
  const all = ["1.1.14", "1.1.15", "1.1.16", "1.2.0", "1.2.1"].map(entry);

  it("lists what is newer than the last notes shown, up to the running build", () => {
    expect(versions(notesSince("1.1.15", "1.2.0", all))).toEqual(["1.2.0", "1.1.16"]);
  });

  it("shows only the running version without a record", () => {
    expect(versions(notesSince(null, "1.2.0", all))).toEqual(["1.2.0"]);
  });

  it("is empty when the running version has no notes", () => {
    expect(notesSince(null, "9.9.9", all)).toEqual([]);
  });

  it("history runs newest first up to the running build", () => {
    expect(versions(historyUpTo("1.2.0", all))).toEqual(["1.2.0", "1.1.16", "1.1.15", "1.1.14"]);
  });
});

describe("inlineTokens", () => {
  it("splits bold, code, links and text", () => {
    expect(inlineTokens("**Lead.** Open `Settings` or [GitHub](https://github.com/x) now.")).toEqual([
      { kind: "bold", text: "Lead." },
      { kind: "text", text: " Open " },
      { kind: "code", text: "Settings" },
      { kind: "text", text: " or " },
      { kind: "link", text: "GitHub", href: "https://github.com/x" },
      { kind: "text", text: " now." },
    ]);
  });

  it("keeps only https links clickable", () => {
    expect(inlineTokens("[a](javascript:alert) [b](http://x.y) [c](file:///C:/x)")).toEqual([
      { kind: "text", text: "a" },
      { kind: "text", text: " " },
      { kind: "text", text: "b" },
      { kind: "text", text: " " },
      { kind: "text", text: "c" },
    ]);
  });

  it("never produces markup from the text", () => {
    const tokens = inlineTokens("<img src=x onerror=alert(1)> **<b>x</b>**");
    expect(tokens[0]).toEqual({ kind: "text", text: "<img src=x onerror=alert(1)> " });
    expect(tokens[1]).toEqual({ kind: "bold", text: "<b>x</b>" });
  });

  it("strips links inside bold to their text", () => {
    expect(inlineTokens("**See [this](https://x.y)**")).toEqual([{ kind: "bold", text: "See this" }]);
  });
});

describe("links", () => {
  it("point at the repository's issues and releases", () => {
    expect(issueUrl(54)).toBe("https://github.com/Zephulbr/OxiTide/issues/54");
    expect(releaseUrl("1.2.0")).toBe("https://github.com/Zephulbr/OxiTide/releases/tag/v1.2.0");
  });
});
