import { describe, expect, it } from "vitest";
import { t } from "./i18n.svelte";
import { showsCurrent, sourceStatus } from "./sourceStatus";

const scanning = { kind: "scanning", done: 42, total: 100 } as const;

describe("a source's status in the sidebar", () => {
  it("shows nothing and says nothing when ready and idle", () => {
    expect(sourceStatus("ready", undefined, { kind: "none" }, false)).toEqual({
      marker: "none",
      progress: null,
      text: null,
      label: t("source.state.ready"),
    });
  });

  it("shows the record while the current track comes from it, with no words beside it", () => {
    const status = sourceStatus("ready", undefined, { kind: "none" }, true, true);
    expect(status.marker).toBe("playing");
    expect(status.text).toBeNull();
    expect(status.label).toBe(t("nav.source.playing"));
  });

  it("keeps the record while paused, and says so", () => {
    const status = sourceStatus("ready", undefined, { kind: "none" }, true, false);
    expect(status.marker).toBe("playing");
    expect(status.label).toBe(t("nav.source.paused"));
  });

  it("fills the ring with a scan's progress", () => {
    const status = sourceStatus("ready", undefined, scanning, false);
    expect(status.marker).toBe("work");
    expect(status.progress).toBeCloseTo(0.42);
    expect(status.text).toBe(t("source.activity.scanningPercent", { progress: 0.42 }));
  });

  it("shows the record over a scan, and still says how far the scan is", () => {
    const status = sourceStatus("ready", undefined, scanning, true, true);
    expect(status.marker).toBe("playing");
    expect(status.text).toBe(t("source.activity.scanningPercent", { progress: 0.42 }));
    expect(status.label).toBe(status.text);
  });

  it("holds an unknown fill while the scan is still finding files", () => {
    const status = sourceStatus("ready", undefined, { kind: "scanning", done: 0, total: 0 }, false);
    expect(status).toMatchObject({ marker: "work", progress: null, text: t("source.activity.finding") });
  });

  it("asks for the user when signed out, offline or away, over playing and work", () => {
    expect(sourceStatus("signed_out", undefined, undefined, false)).toMatchObject({
      marker: "attention",
      text: t("source.state.signed_out"),
    });
    expect(sourceStatus("unavailable", undefined, scanning, true).marker).toBe("attention");
  });

  it("keeps a coloured logo while a playlist row holds the record; a record gives way", () => {
    // Drawn with its logo: the colour is no record, so the row holding the record leaves it.
    expect(showsCurrent(true, false, true)).toBe(true);
    // Drawn with the record: one record in the sidebar, so the row has it.
    expect(showsCurrent(true, true, true)).toBe(false);
    expect(showsCurrent(true, true, false)).toBe(true);
    expect(showsCurrent(false, false, false)).toBe(false);
  });

  it("shows a failure, with its detail in the label only", () => {
    const status = sourceStatus("error", "disk gone", undefined, false);
    expect(status.marker).toBe("error");
    expect(status.text).toBe(t("nav.source.error"));
    expect(status.label).toBe(t("source.state.withMessage", { state: t("nav.source.error"), message: "disk gone" }));
  });
});
