// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, waitFor } from "@testing-library/svelte";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), handlers: new Map<string, (event: { payload: unknown }) => void>() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, handler: (event: { payload: unknown }) => void) => {
    mocks.handlers.set(name, handler);
    return Promise.resolve(() => mocks.handlers.delete(name));
  },
}));

import Wallpaper from "./Wallpaper.svelte";

const place = { x: 0.1, y: 0.2, width: 2, height: 1.5 };
const emit = (name: string, payload: unknown) => mocks.handlers.get(name)!({ payload });

beforeEach(() => {
  // jsdom has no animations; the fade needs one that ends.
  Element.prototype.animate = vi.fn(() => ({ cancel() {}, finished: Promise.resolve(), onfinish: null })) as never;
  mocks.invoke.mockReset().mockImplementation((command: string) =>
    Promise.resolve(command === "get_wallpaper" ? { serial: 3, place } : null),
  );
});
afterEach(cleanup);

describe("Wallpaper", () => {
  it("shows the picture for the theme, where the window lies on it", async () => {
    const { container } = render(Wallpaper);
    await waitFor(() => expect(container.querySelector("img")).not.toBeNull());
    expect(container.querySelector("img")!.getAttribute("src")).toBe("oxiart://localhost/wallpaper/3-dark");
    const screen = container.querySelector<HTMLElement>(".screen")!;
    expect(screen.style.width).toBe("200%");
    expect(screen.style.transform).toBe("translate3d(-10%, -20%, 0)");
  });

  it("follows the window, and covers it when the place is not known", async () => {
    const { container } = render(Wallpaper);
    await waitFor(() => expect(container.querySelector("img")).not.toBeNull());
    const screen = container.querySelector<HTMLElement>(".screen")!;
    emit("wallpaper_place", { ...place, x: 0.25 });
    expect(screen.style.transform).toBe("translate3d(-25%, -20%, 0)");
    emit("wallpaper", { serial: 4, place: null });
    await waitFor(() => expect(screen.style.transform).toBe(""));
    expect([...container.querySelectorAll("img")].some((img) => img.src.endsWith("/4-dark"))).toBe(true);
  });

  it("stops listening when Glass is left", async () => {
    const { unmount } = render(Wallpaper);
    await waitFor(() => expect(mocks.handlers.size).toBe(2));
    unmount();
    await waitFor(() => expect(mocks.handlers.size).toBe(0));
  });
});
