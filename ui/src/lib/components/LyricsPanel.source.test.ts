// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import type { LyricsDto } from "../api";
import { fakePlayer } from "../test/fakes";
import LyricsPanel from "./LyricsPanel.svelte";

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  Element.prototype.animate ??= function () {
    return { cancel() {}, finish() {}, finished: Promise.resolve(), playState: "finished" } as unknown as Animation;
  };
  Element.prototype.scrollTo ??= function () {};
  Element.prototype.scrollIntoView ??= function () {};
});

afterEach(cleanup);

function dto(source: LyricsDto["source"], track_id: LyricsDto["track_id"] = "local:t1"): LyricsDto {
  return { track_id, source, synced: false, rtl: false, lines: [{ time_ms: null, text: "a line", words: [] }] };
}

describe("the lyrics panel's source line", () => {
  it.each([
    ["embedded", "From the file's own tags"],
    ["file", "From the .lrc file beside it"],
    ["lrclib", "From lrclib"],
  ] as const)("names a %s source", (source, caption) => {
    render(LyricsPanel, { props: { player: fakePlayer() as never, dto: dto(source) } });
    expect(screen.getByText(caption)).toBeTruthy();
  });

  it("says nothing for TIDAL's own lyrics", () => {
    render(LyricsPanel, { props: { player: fakePlayer() as never, dto: dto("tidal", "tidal:1") } });
    expect(screen.getByText("a line")).toBeTruthy();
    expect(document.querySelector(".source")).toBeNull();
  });
});
