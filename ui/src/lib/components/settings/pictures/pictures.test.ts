// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/svelte";
import MiniRack from "./MiniRack.svelte";
import MiniWindow from "./MiniWindow.svelte";
import TrackListPicture from "./TrackListPicture.svelte";

afterEach(cleanup);

describe("MiniWindow", () => {
  it("draws another look with that look's own tokens, and the page's cover colours", () => {
    const { container } = render(MiniWindow, { look: { mode: "instrument", tone: "black", theme: "dark" } });
    const el = container.querySelector<HTMLElement>(".window")!;
    expect(el.dataset).toMatchObject({ sample: "", mode: "instrument", tone: "black", theme: "dark" });
    expect(el.style.getPropertyValue("--dyn-primary")).toBe("inherit");
    expect(el.style.getPropertyValue("--dyn-tertiary")).toBe("inherit");
  });

  it("draws the window as it is set with the page's tokens", () => {
    const { container } = render(MiniWindow, { bar: "floating", queue: "docked", hover: true, search: true });
    const el = container.querySelector<HTMLElement>(".window")!;
    expect(el.hasAttribute("data-sample")).toBe(false);
    expect(el.hasAttribute("data-mode")).toBe(false);
    for (const name of ["bar-floats", "queue-docks", "hover", "search"]) expect(el.classList).toContain(name);
    expect(el.classList).not.toContain("queue-floats");
  });
});

describe("MiniRack", () => {
  it("is a sample of Rack, whatever the page's mode", () => {
    const { container } = render(MiniRack);
    expect(container.querySelector("[data-sample][data-mode=rack]")).toBeTruthy();
  });
});

describe("TrackListPicture", () => {
  const badges = (quality: "compact" | "detailed") => {
    const { container } = render(TrackListPicture, { separators: true, quality });
    return [...container.querySelectorAll(".badge")].map((badge) =>
      [...(badge.children.length ? badge.children : [badge])].map((part) => part.textContent).join(" "),
    );
  };

  it("shows the badges the lists show", () => {
    expect(badges("compact")).toEqual(["MAX", "LOSSLESS", "LOSSLESS"]);
    cleanup();
    expect(badges("detailed")).toEqual(["96 kHz 24-bit", "44.1 kHz 16-bit", "44.1 kHz 16-bit"]);
  });
});