import { describe, expect, it, vi } from "vitest";
import cases from "./closestQuery.cases.json";
import { closestQuery, findOrClosest } from "./closestQuery";
import { formsMatch, searchForms, searchNeedle, textMatches } from "./searchText";

describe("what a query that finds nothing may have meant", () => {
  // The library's search answers the same (`index/closest.rs`).
  it.each(cases)("$about: $query", ({ query, fields, closest }) => {
    expect(closestQuery(query, fields)).toBe(closest);
  });

  it("always finds the name it came from", () => {
    for (const { fields, closest } of cases) {
      if (closest === null) continue;
      expect(fields.some((field) => formsMatch(searchForms(field), searchNeedle(closest)))).toBe(true);
    }
  });

  it("is quick over a large library", () => {
    const words = ["Night", "River", "Golden", "Stranger", "Paradise", "Summer", "Electric", "Shadow", "Heart", "Machine"];
    const fields = Array.from({ length: 20_000 }, (_, i) => `${words[i % 10]} ${words[(i * 7) % 10]} ${i} ${words[(i * 3) % 10]}`);
    const started = performance.now();
    expect(closestQuery("metalica", [...fields, "Metallica"])).toBe("Metallica");
    // Around 60 ms here; far off means it compares what it need not.
    expect(performance.now() - started).toBeLessThan(1500);
  });
});

describe("a forgiving filter", () => {
  const rows = ["Metallica", "Megadeth", "Metal Church"];
  const run = (query: string) => rows.filter((row) => textMatches(row, query));

  it("leaves a query that finds something alone, and does not read the names for it", () => {
    const fields = vi.fn(() => rows);
    expect(findOrClosest("metal", run, fields)).toEqual({ rows: ["Metallica", "Metal Church"], corrected: null });
    expect(fields).not.toHaveBeenCalled();
  });

  it("finds what a mistyped one meant, and says what that was", () => {
    expect(findOrClosest("metalica", run, () => rows)).toEqual({ rows: ["Metallica"], corrected: "Metallica" });
    expect(findOrClosest("nothing like it", run, () => rows)).toEqual({ rows: [], corrected: null });
  });
});
