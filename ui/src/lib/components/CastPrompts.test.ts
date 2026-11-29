// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

import { cast } from "../cast.svelte";
import { dialogs } from "../dialogs.svelte";
import { createCastBackend, type CastBackend } from "../test/castBackend";
import CastQuitDialog from "./CastQuitDialog.svelte";
import NoticeArea from "./NoticeArea.svelte";

let backend: CastBackend;

beforeEach(() => {
  backend = createCastBackend();
  backend.extra.get_notices = () => ({ library: null, local_db: null, tidal_signed_out: false });
  mocks.invoke.mockImplementation(backend.invoke);
  mocks.listen.mockImplementation(backend.listen);
  cast.reset();
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("the quit dialog", () => {
  function open() {
    const onanswer = vi.fn();
    const view = render(CastQuitDialog, { props: { device: "Den", onanswer } });
    return { onanswer, view };
  }
  const stop = () => screen.getByRole("button", { name: "Stop playback on Den" });
  const leave = () => screen.getByRole("button", { name: "Leave it playing" });
  const dontAsk = () => screen.getByRole("checkbox", { name: "Don't ask again" }) as HTMLInputElement;

  it("is a modal dialog that opens on Stop, with the warning under Leave it playing", async () => {
    const { view } = open();
    const dialog = screen.getByRole("dialog", { name: "Quit while casting?" });
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    expect(dialog.contains(stop())).toBe(true);
    await waitFor(() => expect(document.activeElement).toBe(stop()));
    const help = document.getElementById(leave().getAttribute("aria-describedby")!);
    expect(help?.textContent).toBe("It may stop after a while");
    expect(dontAsk().checked).toBe(false);
    // Registered with the dialogs registry: the app behind goes inert.
    expect(dialogs.count).toBe(1);
    view.unmount();
    expect(dialogs.count).toBe(0);
  });

  it("keeps Tab inside", async () => {
    open();
    await waitFor(() => expect(document.activeElement).toBe(stop()));
    const dialog = screen.getByRole("dialog");
    for (let i = 0; i < 8; i++) {
      await fireEvent.keyDown(document.activeElement!, { key: "Tab" });
      expect(dialog.contains(document.activeElement)).toBe(true);
    }
  });

  it.each([
    ["stop", stop],
    ["leave", leave],
  ] as const)("answers %s, remembering only when asked to", async (choice, button) => {
    const { onanswer } = open();
    await fireEvent.click(button());
    await fireEvent.click(dontAsk());
    await fireEvent.click(button());
    expect(onanswer.mock.calls).toEqual([
      [choice, false],
      [choice, true],
    ]);
  });

  it("cancels from Cancel, Escape and the close button, never remembered", async () => {
    const { onanswer } = open();
    await fireEvent.click(dontAsk());
    await fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await fireEvent.keyDown(window, { key: "Escape" });
    await fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(onanswer.mock.calls).toEqual([
      ["cancel", false],
      ["cancel", false],
      ["cancel", false],
    ]);
  });
});

describe("the reattach banner", () => {
  function area() {
    render(NoticeArea, {
      props: {
        tidalSignedIn: true,
        onSignedIn: vi.fn(),
        onOpenBackups: vi.fn(),
        migration: { notice: null, start: vi.fn(), dismiss: vi.fn(async () => {}) },
      },
    });
  }

  it.each([
    ["Reconnect", true],
    ["Stop it", false],
  ])("answers with %s and goes away", async (name, reconnect) => {
    await cast.start();
    area();
    expect(screen.queryByText("Still playing on Den?")).toBeNull();
    backend.emit("cast_reattach_offer", { device_name: "Den" });
    expect(await screen.findByText("Still playing on Den?")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name }));
    expect(backend.sent("cast_reattach")).toEqual([{ reconnect }]);
    await waitFor(() => expect(screen.queryByText("Still playing on Den?")).toBeNull());
  });
});
