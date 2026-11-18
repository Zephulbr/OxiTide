// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it } from "vitest";
import type { SourceState } from "../api";
import { t } from "../i18n.svelte";
import SourceStateChip from "./SourceStateChip.svelte";

afterEach(() => cleanup());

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

  it("shows a scan's count beside the state, and names it", () => {
    render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "scanning", done: 3, total: 10 } },
    });
    const text = t("source.activity.scanning", { done: 3, total: 10 });
    expect(screen.getByRole("img", { name: text })).toBeTruthy();
    expect(screen.getByText(text)).toBeTruthy();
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

  it("shows an analysis count", () => {
    render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "analysing", done: 1, total: 4 } },
    });
    expect(screen.getByText(t("source.activity.analysing", { done: 1, total: 4 }))).toBeTruthy();
  });

  it("shows no activity text when the source is idle", () => {
    const { container } = render(SourceStateChip, {
      props: { state: "ready", activity: { kind: "none" } },
    });
    expect(container.querySelector(".doing")).toBeNull();
    expect(screen.getByRole("img", { name: t("source.state.ready") })).toBeTruthy();
  });
});
