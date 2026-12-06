// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { SourceState } from "../api";
import { t } from "../i18n.svelte";

/// The look the chip takes for work: water by default, the ring when a test turns it on.
const look = vi.hoisted(() => ({ scanRing: false }));
vi.mock("../appearance.svelte", () => ({ appearance: look }));

import SourceStateChip from "./SourceStateChip.svelte";

afterEach(() => {
  cleanup();
  look.scanRing = false;
});

describe("SourceStateChip", () => {
  const labels: [SourceState, string][] = [
    ["ready", t("source.state.ready")],
    ["needs_setup", t("source.state.needs_setup")],
    ["signed_out", t("source.state.signed_out")],
    ["offline", t("source.state.offline")],
    ["unavailable", t("nav.source.unavailable")],
    ["error", t("nav.source.error")],
    ["disabled", t("source.state.disabled")],
  ];

  it.each(labels)("names the %s state with its label", (state, label) => {
    const { container, unmount } = render(SourceStateChip, { props: { state } });
    const chip = container.querySelector(".source-chip");
    expect(chip?.getAttribute("data-state")).toBe(state);
    expect(screen.getByRole("img", { name: label }).textContent).toContain(label);
    unmount();
  });

  it("puts the detail message in its title and its accessible name, with the state", () => {
    const message = "the drives that hold the library folders are not connected";
    const { container } = render(SourceStateChip, { props: { state: "unavailable", message } });
    const chip = container.querySelector(".source-chip");
    expect(chip?.getAttribute("title")).toBe(message);
    expect(screen.getByRole("img", { name: t("source.state.withMessage", { state: t("nav.source.unavailable"), message }) })).toBeTruthy();
  });

  it("has no title when there is no message", () => {
    const { container } = render(SourceStateChip, { props: { state: "ready" } });
    expect(container.querySelector(".source-chip")?.hasAttribute("title")).toBe(false);
  });

  it("fills a ready source's chip like water as it scans, its percentage in place of the label", () => {
    const { container } = render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "scanning", done: 3, total: 10 } },
    });
    const text = t("source.activity.scanningPercent", { progress: 0.3 });
    expect(text).toContain("30");
    expect(screen.getByRole("img", { name: text })).toBeTruthy();
    expect(screen.getByText(text)).toBeTruthy();
    expect(container.querySelector(".label")).toBeNull();
    expect(container.querySelector(".dot")).toBeNull();
    expect(container.querySelector(".ring")).toBeNull();
    const water = container.querySelector<HTMLElement>(".water");
    expect(water?.style.width).toBe("30%");
    expect(water?.classList.contains("unknown")).toBe(false);
  });

  it("says it is finding files while the scan's total is not known, never 0 of 0", () => {
    const { container } = render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "scanning", done: 0, total: 0 } },
    });
    expect(screen.getByText(t("source.activity.finding"))).toBeTruthy();
    expect(container.querySelector(".water.unknown")).not.toBeNull();
  });

  it("in the ring look, turns the dot into a ring and shows the bare percentage", () => {
    look.scanRing = true;
    const { container } = render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "scanning", done: 3, total: 10 } },
    });
    // The sentence stays the accessible name; the visible text is the number alone.
    expect(screen.getByRole("img", { name: t("source.activity.scanningPercent", { progress: 0.3 }) })).toBeTruthy();
    expect(container.querySelector(".doing")?.textContent).toBe("30%");
    expect(container.querySelector(".water")).toBeNull();
    expect(container.querySelector(".dot")).toBeNull();
    const arc = container.querySelector(".ring .arc");
    const [drawn, whole] = (arc?.getAttribute("stroke-dasharray") ?? "").split(" ").map(Number);
    expect(drawn / whole).toBeCloseTo(0.3);
  });

  it("in the ring look, spins the ring and keeps the sentence while the size is not known", () => {
    look.scanRing = true;
    const { container } = render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "scanning", done: 0, total: 0 } },
    });
    expect(container.querySelector(".ring.unknown")).not.toBeNull();
    expect(screen.getByText(t("source.activity.finding"))).toBeTruthy();
  });

  it("keeps the label of a state that is not ready beside the work", () => {
    render(SourceStateChip, {
      props: { state: "offline", activity: { kind: "scanning", done: 1, total: 2 } },
    });
    expect(screen.getByText(t("source.state.offline"))).toBeTruthy();
    expect(screen.getByText(t("source.activity.scanningPercent", { progress: 0.5 }))).toBeTruthy();
  });

  it("shows the indexing count with the plural its number takes", () => {
    const { unmount } = render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "indexing", count: 1 } },
    });
    expect(screen.getByText(t("source.activity.indexing", { count: 1 }))).toBeTruthy();
    unmount();
    render(SourceStateChip, { props: { state: "ready", activity: { kind: "indexing", count: 2 } } });
    expect(screen.getByText(t("source.activity.indexing", { count: 2 }))).toBeTruthy();
  });

  it("shows an analysis as its percentage", () => {
    render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "analysing", done: 1, total: 4 } },
    });
    expect(screen.getByText(t("source.activity.analysingPercent", { progress: 0.25 }))).toBeTruthy();
  });

  it("shows no activity text when the source is idle", () => {
    const { container } = render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "none" } },
    });
    expect(container.querySelector(".doing")).toBeNull();
    expect(container.querySelector(".water")).toBeNull();
    expect(container.querySelector(".ring")).toBeNull();
    expect(container.querySelector(".dot")).not.toBeNull();
    expect(screen.getByRole("img", { name: t("source.state.ready") })).toBeTruthy();
  });
});
