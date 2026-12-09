import { describe, expect, it } from "vitest";
import { t } from "./i18n.svelte";
import { sourceStatus } from "./sourceStatus";

const scanning = { kind: "scanning", done: 42, total: 100 } as const;

describe("a source's status in the sidebar", () => {
  it("rests unlit and silent when ready and idle", () => {
    expect(sourceStatus("ready", undefined, { kind: "none" }, false)).toEqual({
      lamp: "off",
      progress: null,
      text: null,
      label: t("source.state.ready"),
    });
  });

  it("lights while playing, with no words beside it", () => {
    const status = sourceStatus("ready", undefined, { kind: "none" }, true);
    expect(status.lamp).toBe("lit");
    expect(status.text).toBeNull();
    expect(status.label).toBe(t("nav.source.playing"));
  });

  it("fills with a scan's progress, over playing", () => {
    const status = sourceStatus("ready", undefined, scanning, true);
    expect(status.lamp).toBe("work");
    expect(status.progress).toBeCloseTo(0.42);
    expect(status.text).toBe(t("source.activity.scanningPercent", { progress: 0.42 }));
  });

  it("holds an unknown fill while the scan is still finding files", () => {
    const status = sourceStatus("ready", undefined, { kind: "scanning", done: 0, total: 0 }, false);
    expect(status).toMatchObject({ lamp: "work", progress: null, text: t("source.activity.finding") });
  });

  it("asks for the user when signed out, offline or away, over any work", () => {
    expect(sourceStatus("signed_out", undefined, undefined, false)).toMatchObject({
      lamp: "attention",
      text: t("source.state.signed_out"),
    });
    expect(sourceStatus("unavailable", undefined, scanning, true).lamp).toBe("attention");
  });

  it("shows a failure, with its detail in the label only", () => {
    const status = sourceStatus("error", "disk gone", undefined, false);
    expect(status.lamp).toBe("error");
    expect(status.text).toBe(t("nav.source.error"));
    expect(status.label).toBe(t("source.state.withMessage", { state: t("nav.source.error"), message: "disk gone" }));
  });
});
