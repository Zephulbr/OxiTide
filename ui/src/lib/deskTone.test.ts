// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import type { DeskTone } from "./api";
import { applyDeskTone, deskStyle, deskTokens, parseDeskMirror } from "./deskTone";

const mocha: DeskTone = {
  dark: true, background: "#1e1e2e", surface_1: "#313244", surface_2: "#363749", surface_3: "#3b3c4e", float: "#3b3c4e",
  text: "#cdd6f4", text_muted: "#a6adc8", line: "#45475a", error: "#f38ba8", success: null, warning: null,
};

describe("deskTone", () => {
  it("puts the desktop's colours on the page and takes all of them off again", () => {
    const root = document.createElement("div");
    root.style.setProperty("--dyn-primary", "#ffffff");
    applyDeskTone(root, mocha);
    expect(root.dataset.desk).toBe("");
    expect(root.style.getPropertyValue("--bg")).toBe("#1e1e2e");
    expect(root.style.getPropertyValue("--danger")).toBe("#f38ba8");
    expect(root.style.getPropertyValue("--success"), "the theme's own stays").toBe("");
    applyDeskTone(root, { ...mocha, dark: false, error: null });
    expect(root.style.getPropertyValue("--danger")).toBe("");
    expect(root.style.getPropertyValue("--surface-key"), "light keys are paper").toBe("");
    applyDeskTone(root, null);
    expect(root.getAttribute("style")).toBe("--dyn-primary: #ffffff;");
  });

  it("leaves the accent's tokens alone", () => {
    expect(Object.keys(deskTokens(mocha)).filter((name) => name.startsWith("--dyn"))).toEqual([]);
    expect(deskStyle(mocha)).toContain("--bg: #1e1e2e; ");
  });

  it("reads its mirror only when it is whole", () => {
    expect(parseDeskMirror(JSON.stringify(mocha))).toEqual(mocha);
    for (const bad of [null, "", "null", "{}", "[1]", JSON.stringify({ ...mocha, text: "url(x)" }), JSON.stringify({ ...mocha, error: "red" })]) {
      expect(parseDeskMirror(bad), String(bad)).toBeNull();
    }
  });
});
