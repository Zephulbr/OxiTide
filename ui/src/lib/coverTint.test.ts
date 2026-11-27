import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./api", () => ({ api: { analyzeCover: vi.fn() } }));

import { clearCoverTints, commonTint, coverTint } from "./coverTint";

beforeEach(() => clearCoverTints());

describe("coverTint", () => {
  it("returns the palette primary and caches it per theme", async () => {
    const analyze = vi.fn(async () => ({ primary: "#aabbcc" }));
    expect(await coverTint("tidal:a-b", "dark", { analyze })).toBe("#aabbcc");
    expect(await coverTint("tidal:a-b", "dark", { analyze })).toBe("#aabbcc");
    expect(analyze).toHaveBeenCalledTimes(1);
    await coverTint("tidal:a-b", "light", { analyze });
    expect(analyze).toHaveBeenCalledTimes(2);
  });

  it("shares one in-flight request between concurrent callers", async () => {
    const analyze = vi.fn(async () => ({ primary: "#123456" }));
    const [a, b] = await Promise.all([
      coverTint("tidal:x-y", "dark", { analyze }),
      coverTint("tidal:x-y", "dark", { analyze }),
    ]);
    expect([a, b]).toEqual(["#123456", "#123456"]);
    expect(analyze).toHaveBeenCalledTimes(1);
  });

  it("skips URLs, other sources and empty ids without calling the backend", async () => {
    const analyze = vi.fn(async () => ({ primary: "#000000" }));
    expect(await coverTint("url:https://example.com/a.jpg", "dark", { analyze })).toBeNull();
    expect(await coverTint("local:f3k9a", "dark", { analyze })).toBeNull();
    expect(await coverTint("https://example.com/a.jpg", "dark", { analyze })).toBeNull();
    expect(await coverTint(null, "dark", { analyze })).toBeNull();
    expect(analyze).not.toHaveBeenCalled();
  });

  it("analyses a local cover only when the caller asks for it", async () => {
    const analyze = vi.fn(async () => ({ primary: "#336699" }));
    expect(await coverTint("local:f3k9a", "dark", { analyze, local: true })).toBe("#336699");
    expect(analyze).toHaveBeenCalledTimes(1);
    expect(await coverTint("url:https://example.com/a.jpg", "dark", { analyze, local: true })).toBeNull();
    expect(analyze).toHaveBeenCalledTimes(1);
  });

  it("returns null on failure and retries next time", async () => {
    const analyze = vi
      .fn<() => Promise<{ primary: string }>>()
      .mockRejectedValueOnce(new Error("nope"))
      .mockResolvedValueOnce({ primary: "#ffffff" });
    expect(await coverTint("tidal:c-d", "dark", { analyze })).toBeNull();
    expect(await coverTint("tidal:c-d", "dark", { analyze })).toBe("#ffffff");
  });

  it("groups similar colours and takes the largest group", () => {
    // Four close blues, two close oranges, a green.
    const blue = ["#3d7bd9", "#4580dc", "#3a76d2", "#4a85de"];
    const orange = ["#e08a2e", "#da8528"];
    const green = "#3fae5a";
    expect(commonTint(blue)).toBe(blue[0]);
    expect(commonTint([green, orange[0], orange[1]])).toBe(orange[0]);
    // Two pairs: the pair with the first cover, wherever its partner stands.
    expect(commonTint([orange[0], blue[0], blue[1], orange[1]])).toBe(orange[0]);
    expect(commonTint([blue[0], orange[0], orange[1], blue[1]])).toBe(blue[0]);
    // All different: the first.
    expect(commonTint([green, "#d94f4f", "#3d7bd9", "#b45cd1"])).toBe(green);
    // None, or none readable.
    expect(commonTint([])).toBeNull();
    expect(commonTint([null, undefined, "rebeccapurple"])).toBeNull();
    // An unreadable cover is left out, not counted as a colour of its own.
    expect(commonTint([null, orange[0], null])).toBe(orange[0]);
  });

  it("takes the colour the group formed around, not the end of a chain", () => {
    // Each neighbour is close, the ends are not: the middle has the largest group.
    const chain = ["#c0605a", "#bd6c45", "#b27a32"];
    expect(commonTint(chain)).toBe(chain[1]);
  });

  it("runs at most three prefetches at once, but an urgent request skips the queue", async () => {
    const releases: (() => void)[] = [];
    let running = 0;
    let peak = 0;
    const slow = () => {
      running += 1;
      peak = Math.max(peak, running);
      return new Promise<{ primary: string }>((resolve) => {
        releases.push(() => {
          running -= 1;
          resolve({ primary: "#aabbcc" });
        });
      });
    };
    const analyze = vi.fn(slow);

    const batch = ["a-1", "a-2", "a-3", "a-4", "a-5"].map((id) => coverTint(`tidal:${id}`, "dark", { analyze }));
    await Promise.resolve();
    expect(analyze).toHaveBeenCalledTimes(3);

    // A hover while the queue is full still starts immediately.
    const urgent = coverTint("tidal:u-1", "dark", { analyze, urgent: true });
    expect(analyze).toHaveBeenCalledTimes(4);

    while (releases.length > 0) {
      releases.shift()!();
      await Promise.resolve();
      await Promise.resolve();
    }
    await Promise.all([...batch, urgent]);
    expect(analyze).toHaveBeenCalledTimes(6);
    expect(peak).toBeLessThanOrEqual(4);
  });
});
