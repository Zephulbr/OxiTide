// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import SearchTabs from "./SearchTabs.svelte";

afterEach(cleanup);

const tabs = [
  { key: "top", label: "Top" },
  { key: "tidal", label: "TIDAL" },
  { key: "local", label: "Local" },
];

describe("SearchTabs", () => {
  it("marks the picked tab, and keeps only that one in the tab order", () => {
    render(SearchTabs, { tabs, active: "tidal", onSelect: vi.fn() });
    const picked = screen.getByRole("tab", { name: "TIDAL" });
    expect(picked.getAttribute("aria-selected")).toBe("true");
    expect(picked.getAttribute("tabindex")).toBe("0");
    expect(screen.getByRole("tab", { name: "Top" }).getAttribute("tabindex")).toBe("-1");
    expect(screen.getByRole("tab", { name: "Top" }).getAttribute("aria-selected")).toBe("false");
  });

  it("opens the tab that is clicked", async () => {
    const onSelect = vi.fn();
    render(SearchTabs, { tabs, active: "top", onSelect });
    await fireEvent.click(screen.getByRole("tab", { name: "Local" }));
    expect(onSelect).toHaveBeenCalledWith("local");
  });

  it("moves between tabs with the arrows, wrapping at the ends, and jumps with Home and End", async () => {
    const onSelect = vi.fn();
    render(SearchTabs, { tabs, active: "top", onSelect });
    const top = screen.getByRole("tab", { name: "Top" });
    await fireEvent.keyDown(top, { key: "ArrowRight" });
    expect(onSelect).toHaveBeenLastCalledWith("tidal");
    await fireEvent.keyDown(top, { key: "ArrowLeft" });
    expect(onSelect).toHaveBeenLastCalledWith("local");
    await fireEvent.keyDown(top, { key: "End" });
    expect(onSelect).toHaveBeenLastCalledWith("local");
    await fireEvent.keyDown(top, { key: "Home" });
    expect(onSelect).toHaveBeenLastCalledWith("top");
  });

  it("ignores other keys", async () => {
    const onSelect = vi.fn();
    render(SearchTabs, { tabs, active: "top", onSelect });
    await fireEvent.keyDown(screen.getByRole("tab", { name: "Top" }), { key: "a" });
    expect(onSelect).not.toHaveBeenCalled();
  });
});
