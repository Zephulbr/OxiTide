import { describe, it, expect } from "vitest";
import { SETTINGS_TABS, nextTab } from "./settingsTabs";

describe("nextTab", () => {
  it("steps forward from Sources into Appearance", () => {
    expect(nextTab("sources", 1)).toBe("appearance");
  });
  it("steps forward", () => {
    expect(nextTab("appearance", 1)).toBe("playback");
  });
  it("steps into Connections after Playback (the Content tab is gone)", () => {
    expect(nextTab("playback", 1)).toBe("connections");
  });
  it("steps backward", () => {
    expect(nextTab("storage", -1)).toBe("connections");
  });
  it("wraps forward from the last tab to Sources", () => {
    expect(nextTab("system", 1)).toBe("sources");
  });
  it("wraps backward from the first tab (Sources) to the last", () => {
    expect(nextTab("sources", -1)).toBe("system");
  });
  it("opens on Sources, the first tab", () => {
    expect(SETTINGS_TABS[0]).toBe("sources");
  });
});
