// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { NoticesDto } from "../api";
import { systemClock } from "../clock.svelte";
import { createNoticeDismissals } from "../noticeDismissals.svelte";

const mocks = vi.hoisted(() => {
  const handlers = new Map<string, (event: { payload: unknown }) => void>();
  return {
    handlers,
    listen: vi.fn(async (name: string, handler: (event: { payload: unknown }) => void) => {
      handlers.set(name, handler);
      return () => {};
    }),
    openUrl: vi.fn(async () => {}),
    api: {
      getNotices: vi.fn(),
      libraryDismissWarning: vi.fn(),
      setSourceEnabled: vi.fn(),
      getKeyringStatus: vi.fn(),
      authBegin: vi.fn(),
      authComplete: vi.fn(),
    },
  };
});

vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: mocks.openUrl }));
vi.mock("../api", () => ({ api: mocks.api, SOURCE_CHANGED_EVENT: "source_changed" }));

import NoticeArea from "./NoticeArea.svelte";

const none: NoticesDto = { library: null, local_db: null, tidal_signed_out: false };

function renderArea(overrides: { tidalSignedIn?: boolean; onSignedIn?: () => void } = {}) {
  const props = {
    tidalSignedIn: false,
    onSignedIn: vi.fn(),
    onOpenBackups: vi.fn(),
    dismissals: createNoticeDismissals(),
    ...overrides,
  };
  return { props, ...render(NoticeArea, { props }) };
}

beforeEach(() => {
  mocks.api.getNotices.mockResolvedValue(none);
  mocks.api.libraryDismissWarning.mockResolvedValue(undefined);
  mocks.api.setSourceEnabled.mockResolvedValue([]);
  mocks.api.getKeyringStatus.mockResolvedValue({ persistent: true });
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  mocks.handlers.clear();
});

describe("the notice area", () => {
  it("shows nothing when nothing needs saying", async () => {
    renderArea();
    await waitFor(() => expect(mocks.api.getNotices).toHaveBeenCalledOnce());
    expect(screen.queryByRole("status")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says when the library was restored, and Dismiss accepts the warning in the backend", async () => {
    mocks.api.getNotices.mockResolvedValue({
      ...none,
      library: { kind: "restored", reason: "startup", backup_at: "2026-11-10T08:30:00Z", set: "s" },
    });
    renderArea();
    const text = await screen.findByText(/Your library was restored from a backup taken/);
    expect(text.textContent).toContain("2026");
    await fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(mocks.api.libraryDismissWarning).toHaveBeenCalledOnce());
    expect(screen.queryByText(/Your library was restored/)).toBeNull();
  });

  it.each([
    ["h24", /, 16:30\b/],
    ["h12", /, 4:30\sPM/],
    [null, /, 4:30\sPM/],
  ] as const)("writes the backup's time on the system's clock: %s", async (choice, time) => {
    const clock = vi.spyOn(systemClock, "choice", "get").mockReturnValue(choice);
    try {
      // 16:30 local time, whatever the machine's zone.
      const taken = new Date(2026, 10, 10, 16, 30).toISOString();
      mocks.api.getNotices.mockResolvedValue({
        ...none,
        library: { kind: "restored", reason: "startup", backup_at: taken, set: "s" },
      });
      renderArea();
      const text = await screen.findByText(/Your library was restored from a backup taken/);
      expect(text.textContent).toMatch(time);
      expect(text.textContent).toContain("Nov 10, 2026");
    } finally {
      clock.mockRestore();
    }
  });

  it("warns as an alert for a library the app could not open, with its backups to look at", async () => {
    mocks.api.getNotices.mockResolvedValue({ ...none, library: { kind: "failed", message: "disk full" } });
    const { props } = renderArea();
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("disk full");
    await fireEvent.click(within(alert).getByRole("button", { name: "Open backups" }));
    expect(props.onOpenBackups).toHaveBeenCalledOnce();
  });

  it("tells that the local index was rebuilt, and a dismissal is for this session only", async () => {
    mocks.api.getNotices.mockResolvedValue({ ...none, local_db: { kind: "rebuilt_newer", found: 3, supported: 2 } });
    const { props } = renderArea();
    await screen.findByText(/The local index was rebuilt/);
    await fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByText(/The local index was rebuilt/)).toBeNull();
    expect(props.dismissals.ids.has("local-db")).toBe(true);
    expect(mocks.api.libraryDismissWarning).not.toHaveBeenCalled();
  });

  it("offers Sign in and Disable TIDAL for the reminder that TIDAL is signed out", async () => {
    mocks.api.getNotices.mockResolvedValue({ ...none, tidal_signed_out: true });
    renderArea();
    expect(await screen.findByText("TIDAL is signed out.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Sign in" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Disable TIDAL" }));
    await waitFor(() => expect(mocks.api.setSourceEnabled).toHaveBeenCalledWith("tidal", false));
  });

  it("opens the sign-in dialog, and a paste-back sign-in closes it and reports the sign-in", async () => {
    mocks.api.getNotices.mockResolvedValue({ ...none, tidal_signed_out: true });
    mocks.api.authBegin.mockResolvedValue({ url: "https://login.tidal.example/authorize" });
    mocks.api.authComplete.mockResolvedValue({});
    const { props } = renderArea();
    await fireEvent.click(await screen.findByRole("button", { name: "Sign in" }));

    const dialog = await screen.findByRole("dialog", { name: "Sign in to TIDAL" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Browser didn't open the app?" }));
    await fireEvent.click(within(dialog).getByRole("button", { name: "Open browser (paste-back)" }));
    await waitFor(() => expect(mocks.api.authBegin).toHaveBeenCalledWith("paste"));
    const input = within(dialog).getByPlaceholderText("Paste the redirect URL") as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "tidal://login/auth?code=abc" } });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Complete login" }));

    await waitFor(() => expect(props.onSignedIn).toHaveBeenCalledOnce());
    expect(mocks.api.authComplete).toHaveBeenCalledWith("tidal://login/auth?code=abc");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("asks again when a source changes, and a dismissed notice stays hidden", async () => {
    mocks.api.getNotices.mockResolvedValueOnce({ ...none, tidal_signed_out: true });
    mocks.api.getNotices.mockResolvedValue({ ...none, tidal_signed_out: true });
    const { props } = renderArea();
    await screen.findByText("TIDAL is signed out.");
    await fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(props.dismissals.ids.has("tidal")).toBe(true);

    const onChange = mocks.handlers.get("source_changed");
    expect(onChange).toBeDefined();
    onChange?.({ payload: { key: "local", state: "ready" } });
    await waitFor(() => expect(mocks.api.getNotices).toHaveBeenCalledTimes(2));
    expect(screen.queryByText("TIDAL is signed out.")).toBeNull();
  });

  it("does not ask again for a report that keeps the state (a scan's progress)", async () => {
    renderArea();
    await waitFor(() => expect(mocks.api.getNotices).toHaveBeenCalledOnce());
    const onChange = mocks.handlers.get("source_changed");
    onChange?.({ payload: { key: "local", state: "ready", activity: { kind: "scanning", done: 1, total: 9 } } });
    await waitFor(() => expect(mocks.api.getNotices).toHaveBeenCalledTimes(2));
    onChange?.({ payload: { key: "local", state: "ready", activity: { kind: "scanning", done: 2, total: 9 } } });
    onChange?.({ payload: { key: "local", state: "ready", activity: { kind: "none" } } });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(mocks.api.getNotices).toHaveBeenCalledTimes(2);
    onChange?.({ payload: { key: "local", state: "error", activity: { kind: "none" } } });
    await waitFor(() => expect(mocks.api.getNotices).toHaveBeenCalledTimes(3));
  });
});
