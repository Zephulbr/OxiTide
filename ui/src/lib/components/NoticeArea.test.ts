// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { MigrationNoticeDto, NoticesDto } from "../api";
import { systemClock } from "../clock.svelte";
import { dialogs } from "../dialogs.svelte";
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
      getMigrationNotice: vi.fn(),
      dismissMigrationNotice: vi.fn(),
    },
  };
});

vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: mocks.openUrl }));
vi.mock("../api", () => ({ api: mocks.api, SOURCE_CHANGED_EVENT: "source_changed" }));

import NoticeArea from "./NoticeArea.svelte";
import { createMigrationNotice, MIGRATION_NOTICE_MS, type MigrationNotice } from "../migrationNotice.svelte";

const none: NoticesDto = { library: null, local_db: null, tidal_signed_out: false };

/// A store over the mocked `invoke` wrappers, as the app's singleton is over the real ones.
function migrationStore(): MigrationNotice {
  return createMigrationNotice({
    get: () => mocks.api.getMigrationNotice(),
    dismiss: () => mocks.api.dismissMigrationNotice(),
  });
}

function renderArea(
  overrides: { tidalSignedIn?: boolean; onSignedIn?: () => void; migration?: MigrationNotice } = {},
) {
  const props = {
    tidalSignedIn: false,
    onSignedIn: vi.fn(),
    onOpenBackups: vi.fn(),
    dismissals: createNoticeDismissals(),
    migration: migrationStore(),
    ...overrides,
  };
  return { props, ...render(NoticeArea, { props }) };
}

// jsdom has no Web Animations, which the notice's fade uses. A stub that ends at once.
beforeAll(() => {
  Element.prototype.animate ??= function () {
    const animation = { cancel() {}, onfinish: null as null | (() => void) };
    queueMicrotask(() => animation.onfinish?.());
    return animation as unknown as Animation;
  };
});

beforeEach(() => {
  mocks.api.getMigrationNotice.mockResolvedValue(null);
  mocks.api.dismissMigrationNotice.mockResolvedValue(undefined);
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

describe("the first-run notice (M7-D7)", () => {
  const backup = String.raw`C:\Users\someone\AppData\Roaming\OxiTide\config.v1-backup-2026-11-29`;
  const migrated: MigrationNoticeDto = { outcome: "migrated", backup_dir: backup, since: null, plays_added: 0, skipped: [] };
  const failed: MigrationNoticeDto = { ...migrated, outcome: "failed" };
  const partly: MigrationNoticeDto = { ...migrated, skipped: ["history.json", "cache/home.json"] };
  const MIGRATED =
    "Your settings, history and queue came over from OxiTide 1.x. A copy of the old data is kept, in case you want to go back to 1.x.";

  it("shows nothing when there is nothing to say", async () => {
    renderArea();
    await waitFor(() => expect(mocks.api.getMigrationNotice).toHaveBeenCalledOnce());
    await waitFor(() => expect(mocks.api.getNotices).toHaveBeenCalledOnce());
    expect(screen.queryByRole("status")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says what came over from 1.x and that a copy is kept, with a link and no path", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue(migrated);
    const { props } = renderArea();
    const notice = await screen.findByRole("status");
    expect(within(notice).getByText(MIGRATED)).toBeTruthy();
    expect(notice.textContent).not.toContain("config.v1-backup");
    expect(within(notice).queryByText(/couldn't read/)).toBeNull();
    // The link has done its job: the notice goes, and does not come back at the next start.
    await fireEvent.click(within(notice).getByRole("button", { name: "Open backups" }));
    expect(props.onOpenBackups).toHaveBeenCalledOnce();
    await waitFor(() => expect(mocks.api.dismissMigrationNotice).toHaveBeenCalledOnce());
    await waitFor(() => expect(screen.queryByText(MIGRATED)).toBeNull());
  });

  it("says the preview's data came over, and which settings to change again, by date alone", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue({
      outcome: "adopted",
      backup_dir: backup,
      // Noon UTC, so the date is the same in every zone the tests run in.
      since: "2026-11-20T12:00:00Z",
      plays_added: 0,
      skipped: [],
    } satisfies MigrationNoticeDto);
    renderArea();
    expect(
      await screen.findByText(
        "Your playlists, settings and history came over from OxiTide Preview. If you changed settings in OxiTide 1.x after Nov 20, 2026, change them again here.",
      ),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Open backups" })).toBeTruthy();
  });

  it.each([null, "not a date"])("words the preview's takeover without a date it cannot read: %s", async (since) => {
    mocks.api.getMigrationNotice.mockResolvedValue({ outcome: "adopted", backup_dir: backup, since, plays_added: 0, skipped: [] });
    renderArea();
    const text = await screen.findByText(/came over from OxiTide Preview\./);
    expect(text.textContent).toContain(
      "If you changed settings in OxiTide 1.x after you first opened the preview, change them again here.",
    );
  });

  const back = "Your OxiTide 2.0 playlists, settings and sources are back, as you left them on Nov 20, 2026.";
  it.each([
    [0, back],
    [1, `${back} 1 play from 1.x since then was added to your history.`],
    [12, `${back} 12 plays from 1.x since then were added to your history.`],
  ])("says 2.0's own data is back, with the %i plays made in 1.x since", async (plays_added, text) => {
    mocks.api.getMigrationNotice.mockResolvedValue({
      outcome: "taken_back",
      backup_dir: backup,
      since: "2026-11-20T12:00:00Z",
      plays_added,
      skipped: [],
    } satisfies MigrationNoticeDto);
    renderArea();
    const notice = await screen.findByRole("status");
    expect(within(notice).getByText(text)).toBeTruthy();
    expect(within(notice).getByRole("button", { name: "Open backups" })).toBeTruthy();
  });

  it("warns as an alert when the move failed, and stays when its copy is looked at", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue(failed);
    const { props } = renderArea();
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain(
      "OxiTide couldn't update your data for 2.0, so it's using your 1.x data for now. It will try again the next time you start it.",
    );
    await fireEvent.click(within(alert).getByRole("button", { name: "Open backups" }));
    expect(props.onOpenBackups).toHaveBeenCalledOnce();
    expect(screen.getByRole("alert")).toBeTruthy();
    expect(mocks.api.dismissMigrationNotice).not.toHaveBeenCalled();
  });

  it("offers no backups for a failure before the copy was made", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue({ ...failed, backup_dir: null });
    renderArea();
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("OxiTide couldn't update your data for 2.0");
    expect(within(alert).queryByRole("button", { name: "Open backups" })).toBeNull();
  });

  it("lists the files that could not be read", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue(partly);
    renderArea();
    expect(
      await screen.findByText("OxiTide couldn't read these files, so they weren't brought over: history.json and cache/home.json."),
    ).toBeTruthy();
  });

  it("Dismiss records the dismissal and hides the notice", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue(migrated);
    renderArea();
    const notice = await screen.findByRole("status");
    await fireEvent.click(within(notice).getByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(mocks.api.dismissMigrationNotice).toHaveBeenCalledOnce());
    await waitFor(() => expect(screen.queryByText(MIGRATED)).toBeNull());
    expect(mocks.api.libraryDismissWarning).not.toHaveBeenCalled();
  });

  it("says so when the dismissal could not be recorded", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue(migrated);
    mocks.api.dismissMigrationNotice.mockRejectedValue("io: disk full");
    renderArea();
    await fireEvent.click(within(await screen.findByRole("status")).getByRole("button", { name: "Dismiss" }));
    const error = await screen.findByRole("alert");
    expect(error.textContent).toContain("disk full");
    await waitFor(() => expect(screen.queryByText(MIGRATED)).toBeNull());
  });

  it("is asked for once per start, so a remount (mini mode) does not ask again", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue(migrated);
    const migration = migrationStore();
    const first = renderArea({ migration });
    await screen.findByText(MIGRATED);
    first.unmount();
    renderArea({ migration });
    expect(await screen.findByText(MIGRATED)).toBeTruthy();
    expect(mocks.api.getMigrationNotice).toHaveBeenCalledOnce();
    expect(mocks.api.getNotices).toHaveBeenCalledTimes(2);
  });

  it("comes before the other notices", async () => {
    mocks.api.getMigrationNotice.mockResolvedValue(migrated);
    mocks.api.getNotices.mockResolvedValue({ ...none, tidal_signed_out: true });
    renderArea();
    await screen.findByText("TIDAL is signed out.");
    const rows = await screen.findAllByRole("status");
    expect(rows[0].textContent).toContain(MIGRATED);
    expect(rows[1].textContent).toContain("TIDAL is signed out.");
  });

  describe("goes away by itself", () => {
    beforeEach(() => {
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "performance"] });
    });
    afterEach(() => {
      vi.useRealTimers();
    });

    async function shown(dto: MigrationNoticeDto) {
      mocks.api.getMigrationNotice.mockResolvedValue(dto);
      const view = renderArea();
      await vi.advanceTimersByTimeAsync(0);
      return { ...view, notice: view.container.querySelector<HTMLElement>(".notice")! };
    }
    const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms);
    const gone = () => screen.queryByText(MIGRATED) === null;

    it("after 8 seconds, for good", async () => {
      expect(MIGRATION_NOTICE_MS).toBe(8000);
      await shown(migrated);
      await wait(7900);
      expect(gone()).toBe(false);
      expect(mocks.api.dismissMigrationNotice).not.toHaveBeenCalled();
      await wait(200);
      expect(gone()).toBe(true);
      expect(mocks.api.dismissMigrationNotice).toHaveBeenCalledOnce();
    });

    it("saying nothing when that could not be recorded: the next start shows it again", async () => {
      mocks.api.dismissMigrationNotice.mockRejectedValue("io: disk full");
      await shown(migrated);
      await wait(8100);
      expect(gone()).toBe(true);
      expect(screen.queryByRole("alert")).toBeNull();
    });

    it("not while it is pointed at or focused, and then with the time it had left", async () => {
      const { notice } = await shown(migrated);
      await wait(5000);
      await fireEvent.pointerEnter(notice);
      await wait(60_000);
      expect(gone()).toBe(false);
      await fireEvent.focusIn(notice);
      await fireEvent.pointerLeave(notice);
      await wait(60_000);
      expect(gone()).toBe(false);
      await fireEvent.focusOut(notice);
      await wait(2900);
      expect(gone()).toBe(false);
      await wait(200);
      expect(gone()).toBe(true);
    });

    it("not under a dialog, such as the Welcome screen of the same start", async () => {
      const close = dialogs.register();
      await shown(migrated);
      await wait(60_000);
      expect(gone()).toBe(false);
      close();
      await wait(7900);
      expect(gone()).toBe(false);
      await wait(200);
      expect(gone()).toBe(true);
    });

    it("not while the window is hidden", async () => {
      const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      try {
        await shown(migrated);
        await wait(60_000);
        expect(gone()).toBe(false);
        hidden.mockReturnValue(false);
        document.dispatchEvent(new Event("visibilitychange"));
        await wait(8100);
        expect(gone()).toBe(true);
      } finally {
        hidden.mockRestore();
      }
    });

    it.each([
      ["a failure", failed],
      ["files that could not be read", partly],
    ])("never with bad news: %s", async (_, dto) => {
      const { notice } = await shown(dto);
      await wait(600_000);
      expect(notice.isConnected).toBe(true);
      expect(mocks.api.dismissMigrationNotice).not.toHaveBeenCalled();
    });
  });
});
