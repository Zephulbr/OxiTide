// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import type { FeedActivity } from "../api";
import type { CardActions } from "../cardActions";
import type { Nav } from "../nav.svelte";
import FeedTimeline from "./FeedTimeline.svelte";

const fake = vi.hoisted(() => ({ actions: undefined as CardActions | undefined }));

vi.mock("../cardActions", async (importOriginal) => {
  const original = await importOriginal<typeof import("../cardActions")>();
  return { ...original, getCardActions: () => fake.actions };
});

afterEach(() => {
  cleanup();
  fake.actions = undefined;
});

const release: FeedActivity = {
  id: 7,
  title: "Evangelion Finally",
  subtitle: "Arianne",
  artwork: null,
  explicit: false,
  hires: false,
  occurredAt: new Date().toISOString(),
  seen: true,
  releaseType: "ALBUM",
  artists: [],
};

function nav(): Nav {
  return { goto: vi.fn() } as unknown as Nav;
}

describe("FeedTimeline", () => {
  it("plays the release from its play button without opening it", () => {
    const play = vi.fn(async () => {});
    fake.actions = { play, openArtist: vi.fn(), menu: vi.fn(() => []) };
    const n = nav();
    render(FeedTimeline, { activities: [release], nav: n });

    screen.getByRole("button", { name: "Play Evangelion Finally" }).click();
    expect(play).toHaveBeenCalledWith({ kind: "album", id: "tidal:7", title: "Evangelion Finally" });
    expect(n.goto).not.toHaveBeenCalled();
  });

  it("still opens the album from the card", () => {
    fake.actions = { play: vi.fn(async () => {}), openArtist: vi.fn(), menu: vi.fn(() => []) };
    const n = nav();
    const { container } = render(FeedTimeline, { activities: [release], nav: n });

    container.querySelector<HTMLButtonElement>("button.card")!.click();
    expect(n.goto).toHaveBeenCalledWith({ name: "album", id: "tidal:7" });
  });

  it("shows no play button outside a card-actions provider", () => {
    render(FeedTimeline, { activities: [release], nav: nav() });
    expect(screen.queryByRole("button", { name: "Play Evangelion Finally" })).toBeNull();
  });
});
