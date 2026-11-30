// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import MarkProblemDialog from "./MarkProblemDialog.svelte";

afterEach(() => cleanup());

describe("MarkProblemDialog", () => {
  it("sends the typed note on Save", async () => {
    const onsave = vi.fn();
    const oncancel = vi.fn();
    render(MarkProblemDialog, { onsave, oncancel });
    const box = screen.getByRole("textbox");
    await fireEvent.input(box, { target: { value: "the seek bar froze" } });
    await fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(onsave).toHaveBeenCalledWith("the seek bar froze");
    expect(oncancel).not.toHaveBeenCalled();
  });

  it("closes without a note on Escape", async () => {
    const onsave = vi.fn();
    const oncancel = vi.fn();
    render(MarkProblemDialog, { onsave, oncancel });
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(oncancel).toHaveBeenCalled();
    expect(onsave).not.toHaveBeenCalled();
  });
});
