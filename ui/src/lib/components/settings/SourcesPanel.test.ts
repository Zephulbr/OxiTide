// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { ComponentProps } from "svelte";
import type { AnalysisStatus, Config, LocalRootDto, SourceInfo, SourceState } from "../../api";
import { systemClock } from "../../clock.svelte";
import type { Toasts } from "../../toasts.svelte";
import { sidebarLayout } from "../../sidebarLayout.svelte";
import { sources } from "../../sources.svelte";
import { tagHealth } from "../../tagHealth.svelte";
import { issue, report } from "../../tagHealthFixtures";
import { t } from "../../i18n.svelte";
import { clearViewCache } from "../../viewCache";

const mocks = vi.hoisted(() => ({
  api: {
    getConfig: vi.fn(),
    getSources: vi.fn(),
    setSourceEnabled: vi.fn(),
    setDefaultSource: vi.fn(),
    setSourceOrder: vi.fn(),
    removeSource: vi.fn(),
    localRoots: vi.fn(),
    localAddFolder: vi.fn(),
    localRescan: vi.fn(),
    localRemoveRoot: vi.fn(),
    localForgetMissing: vi.fn(),
    localPreferFolderArt: vi.fn(),
    localFetchArtistPictures: vi.fn(),
    localFetchMissingCovers: vi.fn(),
    localAnalysis: vi.fn(),
    localAnalysisPauseWhilePlaying: vi.fn(),
    localAnalysisTracksAtOnce: vi.fn(),
    localReadBesidePlayback: vi.fn(),
    localMixesDayStart: vi.fn(),
    systemClock: vi.fn(),
    localTagHealth: vi.fn(),
    setPreferredQuality: vi.fn(),
    setAllowFallback: vi.fn(),
    getKeyringStatus: vi.fn(),
    authDeepLinkAvailable: vi.fn(),
    authBegin: vi.fn(),
    authComplete: vi.fn(),
    getMyProfile: vi.fn(),
    getArtist: vi.fn(),
  },
  /// The analysis status the Local card shows; a test sets it before rendering.
  analysis: { status: null as AnalysisStatus | null, start: vi.fn() },
}));

vi.mock("../../analysisStatus.svelte", () => ({ analysisStatus: mocks.analysis }));

vi.mock("../../api", () => ({
  api: mocks.api,
  SOURCE_CHANGED_EVENT: "source_changed",
  LOCAL_TAG_HEALTH_CHANGED_EVENT: "local_tag_health_changed",
}));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

import SourcesPanel from "./SourcesPanel.svelte";

function info(key: "tidal" | "local", state: SourceState, overrides: Partial<SourceInfo> = {}): SourceInfo {
  return {
    key,
    kind: key,
    name: key === "tidal" ? "TIDAL" : "Local",
    state,
    activity: { kind: "none" },
    caps: { search: true, library: key === "local", favorites: true, lyrics: false, artwork: true, tag_editing: false },
    ...overrides,
  };
}

function config(): Config {
  return {
    sources: { order: ["tidal", "local"], disabled: [], default: "tidal" },
    streaming: { quality: "lossless", allow_fallback: true },
    local: {
      roots: [],
      prefer_folder_art: false,
      analysis: true,
      analysis_pause_while_playing: false,
      analysis_tracks_at_once: 1,
      mixes_day_start_hour: 4,
      read_beside_playback: [],
      fetch_artist_pictures: false,
      fetch_missing_covers: false,
    },
  } as unknown as Config;
}

function root(overrides: Partial<LocalRootDto> = {}): LocalRootDto {
  return {
    id: "root-1",
    path: "E:\\Music",
    volume_label: "Music drive",
    badge: "usb",
    available: true,
    track_count: 12,
    volume_id: "win-guid:Volume{1}",
    drive_markable: false,
    drive_marked: false,
    ...overrides,
  };
}

type Props = ComponentProps<typeof SourcesPanel>;

function renderPanel(overrides: Partial<Props> = {}) {
  const props: Props = {
    config: config(),
    tidalSignedIn: true,
    toasts: { show: vi.fn() } as unknown as Toasts,
    onConfig: vi.fn(),
    onError: vi.fn(),
    onLogout: vi.fn(),
    onSignedIn: vi.fn(),
    onTidalRemoved: vi.fn(),
    ...overrides,
  };
  return { props, ...render(SourcesPanel, { props }) };
}

/// The on/off switches in the cards' header strips: TIDAL's first, then Local's.
function switches(): HTMLInputElement[] {
  return [
    screen.getByRole("checkbox", { name: "Use TIDAL" }),
    screen.getByRole("checkbox", { name: "Use Local" }),
  ] as HTMLInputElement[];
}

beforeEach(() => {
  sources.apply([info("tidal", "ready"), info("local", "ready")]);
  // Every change answers, as the backend does, so no handler reads an undefined promise.
  mocks.api.setAllowFallback.mockResolvedValue(undefined);
  mocks.api.setPreferredQuality.mockResolvedValue(undefined);
  mocks.api.localPreferFolderArt.mockResolvedValue(undefined);
  mocks.api.localFetchArtistPictures.mockResolvedValue(undefined);
  mocks.api.localFetchMissingCovers.mockResolvedValue(undefined);
  mocks.api.localAnalysis.mockResolvedValue(undefined);
  mocks.api.localAnalysisPauseWhilePlaying.mockResolvedValue(undefined);
  mocks.api.localAnalysisTracksAtOnce.mockResolvedValue(undefined);
  mocks.api.localMixesDayStart.mockResolvedValue(undefined);
  mocks.analysis.status = null;
  mocks.api.localRescan.mockResolvedValue(undefined);
  mocks.api.localRemoveRoot.mockResolvedValue(undefined);
  mocks.api.localAddFolder.mockResolvedValue(null);
  mocks.api.setSourceEnabled.mockResolvedValue([info("tidal", "ready"), info("local", "ready")]);
  mocks.api.setSourceOrder.mockResolvedValue([info("tidal", "ready"), info("local", "ready")]);
  mocks.api.setDefaultSource.mockResolvedValue([info("tidal", "ready"), info("local", "ready")]);
  mocks.api.getKeyringStatus.mockResolvedValue({ persistent: true });
  mocks.api.authDeepLinkAvailable.mockResolvedValue(true);
  mocks.api.localRoots.mockResolvedValue([]);
  mocks.api.getConfig.mockResolvedValue(config());
  mocks.api.getSources.mockResolvedValue([info("tidal", "ready"), info("local", "ready")]);
  mocks.api.getMyProfile.mockResolvedValue(null);
});

afterEach(() => {
  cleanup();
  // The Account row's profile goes through the page cache.
  clearViewCache();
  vi.clearAllMocks();
});

describe("Local's tag health row", () => {
  it("shows how many issues were found, and opens the page from Review", async () => {
    mocks.api.localTagHealth.mockResolvedValue(
      report({ issues: [issue("missing_title", "A"), issue("inconsistent_year", "B")] }),
    );
    tagHealth.start();
    await tagHealth.refresh();
    const onOpenTagHealth = vi.fn();
    renderPanel({ onOpenTagHealth });
    const row = document.querySelector('[data-source-card="local"] [data-setting="local-tag-health"]') as HTMLElement;
    expect(row.textContent).toContain(t("tagHealth.settings.description", { count: 2 }));
    await fireEvent.click(within(row).getByRole("button", { name: t("tagHealth.settings.open") }));
    expect(onOpenTagHealth).toHaveBeenCalledTimes(1);
  });

  it("has a switch for the sidebar's count, and keeps its own count either way", async () => {
    mocks.api.localTagHealth.mockResolvedValue(report({ issues: [issue("missing_title", "A")] }));
    await tagHealth.refresh();
    const layout = sidebarLayout();
    layout.setIssueCount(true);
    renderPanel();
    const toggle = screen.getByRole("checkbox", { name: t("tagHealth.settings.sidebarCount") }) as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    await fireEvent.click(toggle);
    expect(layout.prefs.issueCount).toBe(false);
    const row = document.querySelector('[data-source-card="local"] [data-setting="local-tag-health"]') as HTMLElement;
    expect(row.textContent).toContain(t("tagHealth.settings.description", { count: 1 }));
    layout.setIssueCount(true);
  });

  it("says nothing about the count while no check has finished, rather than a false all-clear", async () => {
    mocks.api.localTagHealth.mockResolvedValue(report({ issues: [], computed_at: 0 }));
    await tagHealth.refresh();
    renderPanel();
    const row = document.querySelector('[data-source-card="local"] [data-setting="local-tag-health"]') as HTMLElement;
    expect(row.textContent).not.toContain(t("tagHealth.settings.description", { count: 0 }));
  });

  it("offers no button where the panel cannot navigate, and says none were found at 0", async () => {
    mocks.api.localTagHealth.mockResolvedValue(report({ issues: [] }));
    await tagHealth.refresh();
    renderPanel();
    const row = document.querySelector('[data-source-card="local"] [data-setting="local-tag-health"]') as HTMLElement;
    expect(within(row).queryByRole("button")).toBeNull();
    expect(row.textContent).toContain(t("tagHealth.settings.description", { count: 0 }));
  });
});

describe("the Sources cards", () => {
  it("shows a card per source, in order, each with its state", () => {
    sources.apply([info("tidal", "signed_out"), info("local", "ready")]);
    renderPanel();
    const cards = Array.from(document.querySelectorAll("[data-source-card]")).map((el) =>
      el.getAttribute("data-source-card"),
    );
    expect(cards).toEqual(["tidal", "local"]);
    // The chip (`SourceStateChip`) labels its state in `.label`.
    expect(document.querySelector('[data-source-card="tidal"] [data-state="signed_out"] .label')?.textContent).toBe(
      "Signed out",
    );
    expect(document.querySelector('[data-source-card="local"] [data-state="ready"] .label')?.textContent).toBe("Ready");
  });

  it("puts TIDAL's rows on TIDAL's card and Local's rows on Local's", () => {
    renderPanel();
    const tidal = document.querySelector('[data-source-card="tidal"]') as HTMLElement;
    const local = document.querySelector('[data-source-card="local"]') as HTMLElement;
    for (const id of ["logout", "quality", "allow-fallback"]) {
      expect(tidal.querySelector(`[data-setting="${id}"]`)).not.toBeNull();
    }
    const rows = [
      "local-folders",
      "local-folder-art",
      "local-artist-pictures",
      "local-missing-covers",
      "local-analysis",
      "local-analysis-pause",
      "local-analysis-at-once",
      "local-mixes-hour",
    ];
    for (const id of [...rows, "local-tag-health"]) {
      expect(local.querySelector(`[data-setting="${id}"]`)).not.toBeNull();
    }
  });

  it("offers 1, 2 or 4 tracks analysed at once and writes the picked one", async () => {
    Element.prototype.scrollIntoView ??= () => {};
    const { props } = renderPanel();
    const picker = screen.getByRole("button", { name: "Tracks analysed at once" });
    expect(picker.textContent).toContain("1 track");
    await fireEvent.click(picker);
    const options = within(screen.getByRole("listbox", { name: "Tracks analysed at once" })).getAllByRole("option");
    expect(options.map((option) => option.textContent?.trim())).toEqual(["1 track", "2 tracks", "4 tracks"]);
    await fireEvent.click(options[2]);
    expect(mocks.api.localAnalysisTracksAtOnce).toHaveBeenCalledWith(4);
    expect(props.onConfig).toHaveBeenCalledWith(
      expect.objectContaining({ local: expect.objectContaining({ analysis_tracks_at_once: 4, analysis: true }) }),
    );
  });

  it("reads the mixes' reshuffle hour from the config and writes the picked one", async () => {
    // jsdom has none; the open dropdown brings its selected row into view.
    Element.prototype.scrollIntoView ??= () => {};
    const { props } = renderPanel();
    const picker = screen.getByRole("button", { name: "Mixes reshuffle at" });
    expect(picker.textContent).toContain("4:00 AM");
    await fireEvent.click(picker);
    const options = within(screen.getByRole("listbox", { name: "Mixes reshuffle at" })).getAllByRole("option");
    expect(options).toHaveLength(24);
    expect(options[0].textContent).toContain("12:00 AM");
    expect(options[23].textContent).toContain("11:00 PM");
    await fireEvent.click(options[17]);
    expect(mocks.api.localMixesDayStart).toHaveBeenCalledWith(17);
    expect(props.onConfig).toHaveBeenCalledWith(
      expect.objectContaining({ local: expect.objectContaining({ mixes_day_start_hour: 17, analysis: true }) }),
    );
  });

  it("writes the reshuffle hours on the system's clock, read again when the window regains focus", async () => {
    Element.prototype.scrollIntoView ??= () => {};
    mocks.api.systemClock.mockResolvedValue("h24");
    systemClock.start();
    try {
      renderPanel();
      const picker = screen.getByRole("button", { name: "Mixes reshuffle at" });
      await waitFor(() => expect(picker.textContent).toContain("04:00"));
      expect(picker.textContent).not.toContain("AM");
      await fireEvent.click(picker);
      const options = within(screen.getByRole("listbox", { name: "Mixes reshuffle at" })).getAllByRole("option");
      expect(options[0].textContent).toContain("00:00");
      expect(options[17].textContent).toContain("17:00");

      // Changed in the system's settings meanwhile.
      mocks.api.systemClock.mockResolvedValue("h12");
      window.dispatchEvent(new Event("focus"));
      await waitFor(() => expect(picker.textContent).toContain("4:00 AM"));
    } finally {
      // The store is the app's one: leave it as unread for the other tests.
      mocks.api.systemClock.mockResolvedValue(null);
      window.dispatchEvent(new Event("focus"));
      await waitFor(() => expect(systemClock.choice).toBeNull());
    }
  });

  it("turns a source off through the API, re-reads the default and order, and keeps the rest", async () => {
    mocks.api.setSourceEnabled.mockResolvedValue([info("tidal", "disabled"), info("local", "ready")]);
    const { props } = renderPanel();
    await fireEvent.click(switches()[0]);
    await waitFor(() => expect(mocks.api.setSourceEnabled).toHaveBeenCalledWith("tidal", false));
    await waitFor(() => expect(props.onConfig).toHaveBeenCalledOnce());
    // Only the sources part of the fresh config is taken; the rest of this config stays.
    expect(props.onConfig).toHaveBeenCalledWith(
      expect.objectContaining({ streaming: props.config.streaming, sources: expect.objectContaining({ default: "tidal" }) }),
    );
  });

  it("locks the switch of the last source on, with the reason, and its Remove with it", () => {
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    renderPanel();
    expect(switches()[1].disabled).toBe(true);
    // The reason heads the locked card and sits on its Remove row.
    expect(screen.getAllByText("Turn another source on first. OxiTide needs at least one source.")).toHaveLength(2);
    expect(switches()[0].disabled).toBe(false);
    expect((screen.getByRole("button", { name: "Remove…" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("makes an enabled source the default from its header, and badges the default", async () => {
    mocks.api.setDefaultSource.mockResolvedValue([info("tidal", "ready"), info("local", "ready")]);
    const { props } = renderPanel();
    const tidal = document.querySelector('[data-source-card="tidal"]') as HTMLElement;
    expect(within(tidal).getByText("Default")).toBeTruthy();
    expect(within(tidal).queryByRole("button", { name: "Make default" })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Make default" }));
    await waitFor(() => expect(mocks.api.setDefaultSource).toHaveBeenCalledWith("local"));
    expect(props.onConfig).toHaveBeenCalledWith(expect.objectContaining({ sources: expect.objectContaining({ default: "local" }) }));
  });

  it("does not offer to make a switched-off source the default, and says what off kept", () => {
    sources.apply([info("tidal", "ready"), info("local", "disabled")]);
    renderPanel();
    expect(screen.queryByRole("button", { name: "Make default" })).toBeNull();
    const local = document.querySelector('[data-source-card="local"]') as HTMLElement;
    expect(within(local).getByText(t("sources.enabled.description"))).toBeTruthy();
  });

  it("moves a source with its arrows, and keeps the focus on the arrow it used", async () => {
    mocks.api.setSourceOrder.mockResolvedValue([info("local", "ready"), info("tidal", "ready")]);
    renderPanel();
    const up = screen.getByRole("button", { name: "Move Local up" });
    expect(up.tagName).toBe("BUTTON");
    await fireEvent.click(up);
    await waitFor(() => expect(mocks.api.setSourceOrder).toHaveBeenCalledWith(["local", "tidal"]));
    await waitFor(() => expect(document.activeElement).toBe(up));
    expect(up.getAttribute("aria-disabled")).toBe("true");
  });

  it("does nothing for an arrow at the end of the list", async () => {
    renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Move TIDAL up" }));
    expect(mocks.api.setSourceOrder).not.toHaveBeenCalled();
  });

  // UP-D6: TIDAL's switch and Log out cover what Remove did.
  it("offers no Remove for TIDAL", () => {
    renderPanel();
    const tidal = document.querySelector('[data-source-card="tidal"]') as HTMLElement;
    expect(within(tidal).queryByRole("button", { name: "Remove…" })).toBeNull();
    expect(screen.getAllByRole("button", { name: "Remove…" })).toHaveLength(1);
  });

  it("removes a source in one step when its favorites stay, and says so", async () => {
    mocks.api.removeSource.mockResolvedValue({ key: "local", favorites: 0, playlist_entries: 0, set: null });
    mocks.api.getSources.mockResolvedValue([info("tidal", "ready"), info("local", "disabled")]);
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Remove…" }));
    const dialog = screen.getByRole("dialog", { name: "Remove Local?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(mocks.api.removeSource).toHaveBeenCalledWith("local", false));
    await waitFor(() =>
      expect(props.toasts.show).toHaveBeenCalledWith(
        "Removed Local. Its favorites and playlist entries stay and show as unavailable.",
        { severity: "success" },
      ),
    );
    expect(props.onTidalRemoved).not.toHaveBeenCalled();
  });

  it("deletes a source's favorites only after the second, final confirmation", async () => {
    mocks.api.removeSource.mockResolvedValue({
      key: "local",
      favorites: 2,
      playlist_entries: 3,
      set: "20261118T090000Z-source-remove",
    });
    mocks.api.getSources.mockResolvedValue([info("tidal", "ready"), info("local", "disabled")]);
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Remove…" }));
    const first = screen.getByRole("dialog", { name: "Remove Local?" });
    await fireEvent.click(within(first).getByLabelText("Also delete favorites and playlist entries from this source"));
    await fireEvent.click(within(first).getByRole("button", { name: "Remove" }));
    expect(mocks.api.removeSource).not.toHaveBeenCalled();
    const final = screen.getByRole("dialog", { name: "Delete favorites and playlist entries for good?" });
    expect(final.textContent).toContain("This can't be undone.");
    await fireEvent.click(within(final).getByRole("button", { name: "Delete and remove" }));
    await waitFor(() => expect(mocks.api.removeSource).toHaveBeenCalledWith("local", true));
    await waitFor(() =>
      expect(props.toasts.show).toHaveBeenCalledWith(
        "Removed Local. 2 favorites and 3 playlist entries deleted. Backup set: 20261118T090000Z-source-remove.",
        { severity: "success" },
      ),
    );
  });

  it("removes nothing when the removal is cancelled", async () => {
    renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Remove…" }));
    const dialog = screen.getByRole("dialog", { name: "Remove Local?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(mocks.api.removeSource).not.toHaveBeenCalled();
  });
});

describe("TIDAL's card", () => {
  it("names the signed-in profile on the Account row, and says nothing of a name it has not got", async () => {
    renderPanel();
    const row = () => document.querySelector('[data-setting="logout"]') as HTMLElement;
    await waitFor(() => expect(mocks.api.getMyProfile).toHaveBeenCalled());
    expect(row().textContent).toContain(t("settings.logout.description"));
    cleanup();
    clearViewCache();
    mocks.api.getMyProfile.mockResolvedValue({ userId: 1, name: "Zeph Listener", handle: "zeph" });
    renderPanel();
    await waitFor(() => expect(row().textContent).toContain(t("sources.tidal.signedInAs", { name: "Zeph Listener" })));
  });

  it("logs out after a confirmation", async () => {
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Log out" }));
    const dialog = screen.getByRole("dialog", { name: "Log out of TIDAL?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Log out" }));
    expect(props.onLogout).toHaveBeenCalledOnce();
  });

  it("shows the sign-in when TIDAL is on and holds no session", async () => {
    sources.apply([info("tidal", "signed_out"), info("local", "ready")]);
    renderPanel({ tidalSignedIn: false });
    expect(await screen.findByRole("button", { name: "Log in with TIDAL" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Log out" })).toBeNull();
  });

  // The account follows the session, not the switch: a switched-off TIDAL can still hold one.
  it("keeps Log out, and offers no sign-in, for a switched-off TIDAL with a session", () => {
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    renderPanel({ tidalSignedIn: true });
    expect(screen.getByRole("button", { name: "Log out" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Log in with TIDAL" })).toBeNull();
  });

  it("offers neither Log out nor sign-in for a switched-off TIDAL without a session", () => {
    sources.apply([info("tidal", "disabled"), info("local", "ready")]);
    renderPanel({ tidalSignedIn: false });
    expect(screen.queryByRole("button", { name: "Log out" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Log in with TIDAL" })).toBeNull();
    expect(screen.getByText("Turn TIDAL on to sign in.")).toBeTruthy();
  });

  it("turns fallback off through the API and the config", async () => {
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Use the best available quality" }));
    expect(mocks.api.setAllowFallback).toHaveBeenCalledWith(false);
    expect(props.onConfig).toHaveBeenCalledWith(expect.objectContaining({ streaming: expect.objectContaining({ allow_fallback: false }) }));
  });
});

describe("Local's card", () => {
  it("lists the folders, connected or missing, with their track counts", async () => {
    mocks.api.localRoots.mockResolvedValue([
      root({ id: "a", volume_label: "Music drive", available: false, track_count: 12 }),
      root({ id: "b", volume_label: "Desktop", badge: "this_pc", available: true, track_count: 1 }),
    ]);
    renderPanel();
    expect(await screen.findByText("Music drive")).toBeTruthy();
    // The folder row; *Tracks analysed at once* shows "1 track" too.
    const folders = document.querySelector('[data-setting="local-folders"]') as HTMLElement;
    expect(within(folders).getByText("Not connected")).toBeTruthy();
    expect(within(folders).getByText("12 tracks")).toBeTruthy();
    expect(within(folders).getByText("This PC")).toBeTruthy();
    expect(within(folders).getByText("1 track")).toBeTruthy();
  });

  it("marks a drive to be read beside playback for every folder on it (T51)", async () => {
    mocks.api.localRoots.mockResolvedValue([
      root({ id: "a", volume_label: "Music", volume_id: "disk-1", drive_markable: true }),
      root({ id: "b", volume_label: "Jazz", volume_id: "disk-1", drive_markable: true }),
      root({ id: "c", volume_label: "Desktop", badge: "this_pc", volume_id: "disk-2" }),
    ]);
    mocks.api.localReadBesidePlayback.mockResolvedValue(undefined);
    const { props } = renderPanel();
    const music = (await screen.findByRole("checkbox", {
      name: "Analyse Music while music plays from its drive",
    })) as HTMLInputElement;
    const jazz = screen.getByRole("checkbox", { name: "Analyse Jazz while music plays from its drive" }) as HTMLInputElement;
    // The internal drive's folder has no switch.
    expect(screen.queryByRole("checkbox", { name: "Analyse Desktop while music plays from its drive" })).toBeNull();
    await fireEvent.click(music);
    expect(mocks.api.localReadBesidePlayback).toHaveBeenCalledWith("disk-1", true);
    await waitFor(() => expect(jazz.checked).toBe(true));
    expect(music.checked).toBe(true);
    expect(props.onConfig).toHaveBeenCalledWith(
      expect.objectContaining({ local: expect.objectContaining({ read_beside_playback: ["disk-1"] }) }),
    );
  });

  it("puts both folders back when the drive's mark is refused", async () => {
    mocks.api.localRoots.mockResolvedValue([
      root({ id: "a", volume_label: "Music", volume_id: "disk-1", drive_markable: true, drive_marked: true }),
      root({ id: "b", volume_label: "Jazz", volume_id: "disk-1", drive_markable: true, drive_marked: true }),
    ]);
    mocks.api.localReadBesidePlayback.mockRejectedValue("disk full");
    const { props } = renderPanel();
    const jazz = (await screen.findByRole("checkbox", {
      name: "Analyse Jazz while music plays from its drive",
    })) as HTMLInputElement;
    expect(jazz.checked).toBe(true);
    await fireEvent.click(jazz);
    expect(mocks.api.localReadBesidePlayback).toHaveBeenCalledWith("disk-1", false);
    await waitFor(() => expect(props.onError).toHaveBeenCalledWith("disk full"));
    const music = screen.getByRole("checkbox", { name: "Analyse Music while music plays from its drive" }) as HTMLInputElement;
    expect(music.checked).toBe(true);
    expect(jazz.checked).toBe(true);
  });

  it("adds a picked folder and says so; a cancelled pick adds nothing", async () => {
    mocks.api.localAddFolder.mockResolvedValueOnce(root({ id: "c", volume_label: "Second" }));
    mocks.api.localAddFolder.mockResolvedValueOnce(null);
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    await waitFor(() => expect(props.toasts.show).toHaveBeenCalledWith("Added Second. It starts scanning now.", { severity: "success" }));
    await fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    await waitFor(() => expect(mocks.api.localAddFolder).toHaveBeenCalledTimes(2));
    expect(props.toasts.show).toHaveBeenCalledTimes(1);
  });

  it("rescans, and removes a folder", async () => {
    mocks.api.localRoots.mockResolvedValue([root()]);
    mocks.api.localRemoveRoot.mockResolvedValue(undefined);
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Rescan" }));
    await waitFor(() => expect(mocks.api.localRescan).toHaveBeenCalledOnce());
    expect(props.toasts.show).toHaveBeenCalledWith("Rescanning your folders. Progress shows on the Local source.", { severity: "success" });
    await fireEvent.click(await screen.findByRole("button", { name: "Remove Music drive" }));
    await waitFor(() => expect(mocks.api.localRemoveRoot).toHaveBeenCalledWith("root-1"));
  });

  it("forgets missing folders in one step when the favorites box is not checked", async () => {
    mocks.api.localForgetMissing.mockResolvedValue({ locations: 1, tracks: 2, favorites: 0 });
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Forget missing…" }));
    const dialog = screen.getByRole("dialog", { name: "Forget missing tracks?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Forget missing" }));
    await waitFor(() => expect(mocks.api.localForgetMissing).toHaveBeenCalledWith(false));
    expect(props.toasts.show).toHaveBeenCalledWith("1 location and 2 tracks forgotten. 0 favorites removed.", { severity: "success" });
  });

  it("removes the favorites of the gone tracks only after the final confirmation", async () => {
    mocks.api.localForgetMissing.mockResolvedValue({ locations: 1, tracks: 2, favorites: 1 });
    renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Forget missing…" }));
    const first = screen.getByRole("dialog", { name: "Forget missing tracks?" });
    await fireEvent.click(within(first).getByLabelText("Also remove favorites of tracks that are gone"));
    await fireEvent.click(within(first).getByRole("button", { name: "Forget missing" }));
    expect(mocks.api.localForgetMissing).not.toHaveBeenCalled();
    const final = screen.getByRole("dialog", { name: "Remove favorites for good?" });
    await fireEvent.click(within(final).getByRole("button", { name: "Remove favorites" }));
    await waitFor(() => expect(mocks.api.localForgetMissing).toHaveBeenCalledWith(true));
  });

  it("shows the refusal of a forget while a drive is away as its message", async () => {
    mocks.api.localForgetMissing.mockRejectedValue("a library drive is away: its favorites cannot be checked");
    renderPanel();
    await fireEvent.click(screen.getByRole("button", { name: "Forget missing…" }));
    const dialog = screen.getByRole("dialog", { name: "Forget missing tracks?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Forget missing" }));
    expect(await screen.findByText("a library drive is away: its favorites cannot be checked")).toBeTruthy();
  });

  it("turns the folder-image preference on through the API and the config", async () => {
    mocks.api.localPreferFolderArt.mockResolvedValue(undefined);
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Prefer folder image" }));
    expect(mocks.api.localPreferFolderArt).toHaveBeenCalledWith(true);
    expect(props.onConfig).toHaveBeenCalledWith(expect.objectContaining({ local: expect.objectContaining({ prefer_folder_art: true }) }));
  });

  it("turns the two picture lookups on each through its own API call and the config", async () => {
    const { props } = renderPanel();
    await fireEvent.click(screen.getByRole("checkbox", { name: "Artist pictures from TIDAL" }));
    expect(mocks.api.localFetchArtistPictures).toHaveBeenCalledWith(true);
    expect(mocks.api.localFetchMissingCovers).not.toHaveBeenCalled();
    expect(props.onConfig).toHaveBeenCalledWith(
      expect.objectContaining({ local: expect.objectContaining({ fetch_artist_pictures: true }) }),
    );
    await fireEvent.click(screen.getByRole("checkbox", { name: "Missing covers from MusicBrainz" }));
    expect(mocks.api.localFetchMissingCovers).toHaveBeenCalledWith(true);
    expect(props.onConfig).toHaveBeenCalledWith(
      expect.objectContaining({ local: expect.objectContaining({ fetch_missing_covers: true }) }),
    );
  });

  it("writes the two analysis toggles through the API and the config", async () => {
    const { props } = renderPanel();
    expect(mocks.analysis.start).toHaveBeenCalled();
    const analyse = screen.getByRole("checkbox", { name: "Analyse library" }) as HTMLInputElement;
    expect(analyse.checked).toBe(true);
    await fireEvent.click(analyse);
    expect(mocks.api.localAnalysis).toHaveBeenCalledWith(false);
    expect(props.onConfig).toHaveBeenCalledWith(
      expect.objectContaining({ local: expect.objectContaining({ analysis: false }) }),
    );
    const pause = screen.getByRole("checkbox", { name: "Pause analysis while playing" }) as HTMLInputElement;
    expect(pause.checked).toBe(false);
    await fireEvent.click(pause);
    expect(mocks.api.localAnalysisPauseWhilePlaying).toHaveBeenCalledWith(true);
    expect(props.onConfig).toHaveBeenCalledWith(
      expect.objectContaining({ local: expect.objectContaining({ analysis_pause_while_playing: true }) }),
    );
  });

  it("states the analysis's costs in its help text", () => {
    renderPanel();
    const row = document.querySelector('[data-source-card="local"] [data-setting="local-analysis"]') as HTMLElement;
    const help = row.textContent ?? "";
    for (const cost of ["CPU", "10 MB", "KB per track", "battery"]) {
      expect(help).toContain(cost);
    }
  });

  it("folds Artwork and Analysis, each heading saying what is inside while closed", async () => {
    mocks.analysis.status = { analysed: 40, failed: 2, total: 50, away: 0, missing: 0, running: true, paused_reason: null };
    renderPanel();
    const local = document.querySelector('[data-source-card="local"]') as HTMLElement;
    const [artwork, analysisGroup] = Array.from(local.querySelectorAll("details"));
    expect(artwork.open).toBe(false);
    expect(artwork.querySelector("[data-setting='local-folder-art']")).not.toBeNull();
    expect(artwork.querySelector("summary")?.textContent).toContain(
      t("sources.local.group.artworkSummary", { on: 0, total: 3 }),
    );
    expect(analysisGroup.querySelector("summary")?.textContent).toContain(
      t("sources.local.group.analysisSummaryFailed", { done: 42, total: 50, failed: 2 }),
    );
    // Open, the heading drops its summary: the rows say it.
    artwork.open = true;
    artwork.dispatchEvent(new Event("toggle"));
    await waitFor(() =>
      expect(artwork.querySelector("summary")?.textContent).not.toContain(
        t("sources.local.group.artworkSummary", { on: 0, total: 3 }),
      ),
    );
  });

  function progressText(): string {
    return (document.querySelector("[data-analysis-progress]") as HTMLElement | null)?.textContent ?? "";
  }

  it("says how many tracks wait for a drive that is away, only when some do", () => {
    const status = { analysed: 4, failed: 0, total: 10, missing: 0, running: false, paused_reason: null };
    mocks.analysis.status = { ...status, away: 1 };
    renderPanel();
    expect(progressText()).toContain("1 track waits for a drive that's away");
    cleanup();
    mocks.analysis.status = { ...status, away: 6 };
    renderPanel();
    expect(progressText()).toContain("6 tracks wait for a drive that's away");
    cleanup();
    mocks.analysis.status = { ...status, away: 0 };
    renderPanel();
    expect(progressText()).not.toContain("away");
  });

  it("says how many tracks' files are missing, points at a rescan or Forget missing, only when some are", () => {
    const status = { analysed: 4, failed: 0, total: 10, away: 0, missing: 0, running: false, paused_reason: null };
    mocks.analysis.status = { ...status, missing: 1 };
    renderPanel();
    expect(progressText()).toContain(t("sources.local.analysisMissing", { count: 1 }));
    expect(progressText()).toContain("1 track's file is missing");
    expect(progressText()).toContain("Forget missing");
    cleanup();
    mocks.analysis.status = { ...status, missing: 3, away: 2 };
    renderPanel();
    expect(progressText()).toContain("3 tracks' files are missing");
    // Beside the away line, each its own count.
    expect(progressText()).toContain("2 tracks wait for a drive that's away");
    cleanup();
    mocks.analysis.status = { ...status, missing: 0 };
    renderPanel();
    expect(progressText()).not.toContain("missing");
  });

  it("words the progress as N of M, failed tracks counted as done and said", () => {
    mocks.analysis.status = { analysed: 40, failed: 2, total: 50, away: 0, missing: 0, running: true, paused_reason: null };
    renderPanel();
    const text = progressText();
    expect(text).toContain(t("sources.local.analysisProgress", { done: 42, total: 50 }));
    expect(text).toContain("Analysed 42 of 50");
    expect(text).toContain("2 tracks couldn't be analysed");
    expect(text).toContain(t("sources.local.analysisState.running"));
  });

  it("counts the tracks whose file is missing as done, so the line can reach its total", () => {
    mocks.analysis.status = { analysed: 45, failed: 2, total: 50, away: 0, missing: 3, running: false, paused_reason: null };
    renderPanel();
    const text = progressText();
    expect(text).toContain("Analysed 50 of 50");
    expect(text).toContain("3 tracks' files are missing");
  });

  it("says why the analysis waits, and nothing about failures when there are none", () => {
    mocks.analysis.status = { analysed: 5, failed: 0, total: 50, away: 0, missing: 0, running: false, paused_reason: "battery" };
    renderPanel();
    const text = progressText();
    expect(text).toContain("Analysed 5 of 50");
    expect(text).not.toContain("couldn't be analysed");
    expect(text).toContain("Paused on battery.");
  });

  it("shows one failure in the singular, no state once all is done, and an empty library", () => {
    mocks.analysis.status = { analysed: 9, failed: 1, total: 10, away: 0, missing: 0, running: false, paused_reason: null };
    renderPanel();
    expect(progressText()).toContain("Analysed 10 of 10");
    expect(progressText()).toContain("1 track couldn't be analysed");
    expect(progressText()).not.toContain("Paused");
    cleanup();
    mocks.analysis.status = { analysed: 0, failed: 0, total: 0, away: 0, missing: 0, running: false, paused_reason: "unavailable" };
    renderPanel();
    expect(progressText()).toContain(t("sources.local.analysisEmpty"));
    expect(progressText()).toContain(t("sources.local.analysisState.unavailable"));
  });

  function scanBlock(): HTMLElement | null {
    return document.querySelector('[data-source-card="local"] [data-scan-progress]');
  }

  it("shows a running scan under the folder buttons as a bar with its file counts", () => {
    sources.apply([info("tidal", "ready"), info("local", "ready", { activity: { kind: "scanning", done: 25, total: 100 } })]);
    renderPanel();
    const block = scanBlock();
    expect(block?.textContent).toContain(t("source.activity.scanning", { done: 25, total: 100 }));
    const bar = within(block as HTMLElement).getByRole("progressbar", { name: t("sources.local.scanLabel") });
    expect(bar.getAttribute("aria-valuenow")).toBe("25");
  });

  it("says the scan is finding files while its total is not known, with what it read so far", () => {
    sources.apply([info("tidal", "ready"), info("local", "ready", { activity: { kind: "scanning", done: 0, total: 0 } })]);
    renderPanel();
    expect(scanBlock()?.textContent).toContain(t("source.activity.finding"));
    expect(scanBlock()?.textContent).not.toContain("0 of 0");
    cleanup();
    sources.apply([info("tidal", "ready"), info("local", "ready", { activity: { kind: "scanning", done: 12, total: 0 } })]);
    renderPanel();
    expect(scanBlock()?.textContent).toContain(t("sources.local.scanFinding", { count: 12 }));
    const bar = within(scanBlock() as HTMLElement).getByRole("progressbar");
    expect(bar.hasAttribute("aria-valuenow")).toBe(false);
  });

  it("shows no scan bar while Local is idle", () => {
    renderPanel();
    expect(scanBlock()).toBeNull();
  });

  it("shows no progress row before the first status", () => {
    renderPanel();
    expect(document.querySelector("[data-analysis-progress]")).toBeNull();
  });

  // Settings' jump to "Set up Local" (openLocalSetup) scrolls to this row and focuses its first
  // control, which must be Add folder.
  it("has the folders row inside Local's card, with Add folder as its first control", () => {
    renderPanel();
    const row = document.querySelector('[data-source-card="local"] [data-setting="local-folders"]') as HTMLElement;
    expect(row).not.toBeNull();
    expect(within(row).getAllByRole("button")[0].textContent?.trim()).toBe("Add folder");
  });
});
