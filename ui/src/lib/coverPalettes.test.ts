import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./api", () => ({ api: { analyzeCover: vi.fn() } }));

const { api } = await import("./api");
const { coverPalette } = await import("./coverPalettes");
const analyze = vi.mocked(api.analyzeCover);
const palette = (primary: string) => ({ primary }) as never;

describe("coverPalette", () => {
  beforeEach(() => {
    analyze.mockReset();
  });

  it("asks once for the accent and the tint of one cover", async () => {
    analyze.mockResolvedValue(palette("#111111"));
    const [accent, tint] = await Promise.all([coverPalette("tidal:a", "dark"), coverPalette("tidal:a", "dark")]);
    expect(accent).toBe(tint);
    expect(analyze).toHaveBeenCalledTimes(1);
    expect(analyze).toHaveBeenCalledWith("tidal:a", "dark", "cover");
  });

  it("asks again for another cover, theme or ground", async () => {
    analyze.mockResolvedValue(palette("#111111"));
    await coverPalette("tidal:b", "dark");
    await coverPalette("tidal:b", "light");
    await coverPalette("tidal:b", "light", true);
    await coverPalette("tidal:c", "light", true);
    expect(analyze.mock.calls.map((call) => call.join(" "))).toEqual([
      "tidal:b dark cover",
      "tidal:b light cover",
      "tidal:b light desktop",
      "tidal:c light desktop",
    ]);
  });

  it("does not keep a failure", async () => {
    analyze.mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce(palette("#222222"));
    await expect(coverPalette("tidal:d", "dark")).rejects.toThrow("offline");
    await expect(coverPalette("tidal:d", "dark")).resolves.toEqual({ primary: "#222222" });
  });
});
