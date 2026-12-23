// The one update store (spec `2026-12-18-oxitide-update-flow-design.md`): the
// found release, its background download, "after this track", skip, and which
// sheet is open. App attaches it once; the caption badge, the sheet and
// Settings → Updates all read it.
import { listen } from "@tauri-apps/api/event";
import {
  api,
  UPDATE_AVAILABLE_EVENT,
  UPDATE_PROGRESS_EVENT,
  type ReleaseEntry,
  type UpdateInfo,
  type UpdateProgress,
  type UpdateStatus,
} from "./api";
import { errorMessage } from "./errors";
import { t } from "./i18n.svelte";
import { historyUpTo, majorOf, notesSince } from "./releaseNotes";
import { endOfTrackDue } from "./sleepTimer.svelte";
import type { ToastAction } from "./toasts.svelte";
import { WELCOME_MAJOR } from "./welcome/features";

export type UpdatePhase =
  | "idle"
  | "checking"
  | "current"
  | "available"
  | "downloading"
  | "ready"
  | "scheduled"
  | "installing";

export type UpdateSheet = "review" | "whatsnew" | "history";

/// The caption badge's state; `null` hides it.
export type BadgeState = "available" | "downloading" | "ready" | "scheduled";

/// What the What's new sheet shows.
export interface WhatsNewView {
  version: string;
  /// A new major: it opened by itself and greets instead, on the Welcome screen when that major
  /// has one (`WELCOME_MAJOR`), else in the sheet's title.
  major: boolean;
  entries: ReleaseEntry[];
}

/// The commands behind the store; the dev simulator swaps in a fake.
export interface UpdateBackend {
  check(): Promise<UpdateInfo | null>;
  status(): Promise<UpdateStatus>;
  download(): Promise<void>;
  cancel(): Promise<void>;
  install(resume: boolean): Promise<void>;
  skip(version: string): Promise<void>;
  onFound(callback: (info: UpdateInfo) => void): () => void;
  onProgress(callback: (progress: UpdateProgress) => void): () => void;
}

/// What the store needs from the app around it.
export interface UpdateHost {
  toast(message: string, action?: ToastAction): void;
  /// Whether music is playing (Restart now resumes only then).
  playing(): boolean;
  /// "After this track": fade out and put the queue on the next item, paused
  /// at its start. True when something follows to resume.
  finishTrack(): Promise<boolean>;
}

function subscribe<T>(event: string, callback: (payload: T) => void): () => void {
  let off: (() => void) | null = null;
  let done = false;
  void listen<T>(event, (e) => callback(e.payload)).then((unlisten) => {
    if (done) unlisten();
    else off = unlisten;
  });
  return () => {
    done = true;
    off?.();
  };
}

export function realBackend(): UpdateBackend {
  return {
    check: () => api.checkForUpdate(),
    status: () => api.getUpdateStatus(),
    download: () => api.downloadUpdate(),
    cancel: () => api.cancelUpdateDownload(),
    install: (resume) => api.installUpdate(resume),
    skip: (version) => api.skipUpdate(version),
    onFound: (callback) => subscribe(UPDATE_AVAILABLE_EVENT, callback),
    onProgress: (callback) => subscribe(UPDATE_PROGRESS_EVENT, callback),
  };
}

const NO_HOST: UpdateHost = {
  toast: () => {},
  playing: () => false,
  finishTrack: async () => false,
};

export function createUpdates(makeBackend: () => UpdateBackend = realBackend) {
  let host: UpdateHost = NO_HOST;
  let backend: UpdateBackend | null = null;
  let offs: (() => void)[] = [];
  let info = $state<UpdateInfo | null>(null);
  let phase = $state<UpdatePhase>("idle");
  let progress = $state<UpdateProgress | null>(null);
  let error = $state("");
  let sheet = $state<UpdateSheet | null>(null);
  let whatsNew = $state<WhatsNewView | null>(null);
  /// The Welcome screen (DESIGN §2.21) and the notes behind its Release notes; null while closed.
  let welcome = $state<WhatsNewView | null>(null);
  /// It opened for a version whose notes are not marked as seen yet.
  let welcomeUnseen = false;
  /// It opened by itself, not from Settings: closing it says where to find it again.
  let welcomeByItself = false;
  let simulated = $state(false);
  /// The running build's version (the Release notes list runs up to it).
  let current = $state("");
  /// "After this track" fires once per arming.
  let fired = false;
  let statusPoll: ReturnType<typeof setInterval> | null = null;

  function connect(next: UpdateBackend) {
    for (const off of offs) off();
    backend = next;
    offs = [
      next.onFound(found),
      next.onProgress((p) => {
        if (phase === "downloading") progress = p;
      }),
    ];
  }

  function use(): UpdateBackend {
    if (!backend) connect(makeBackend());
    return backend!;
  }

  function phaseOf(status: UpdateStatus): UpdatePhase {
    if (!status.update) return "current";
    if (status.phase === "downloading") return "downloading";
    if (status.phase === "ready") return "ready";
    return "available";
  }

  /// The startup check found a release (the `update_available` event).
  function found(next: UpdateInfo) {
    info = next;
    if (phase === "idle" || phase === "current" || phase === "checking") phase = "available";
    if (!next.skipped) {
      host.toast(t("app.updateAvailable", { version: next.version }), {
        label: t("updates.whatsNew"),
        run: openReview,
      });
    }
  }

  /// A download that outlived a page reload has no promise left to await:
  /// follow it through the status until it settles.
  function followDownload() {
    if (statusPoll !== null) return;
    statusPoll = setInterval(() => {
      void use()
        .status()
        .then((status) => {
          if (status.phase === "downloading") return;
          stopFollowing();
          info = status.update;
          phase = phaseOf(status);
        })
        .catch(stopFollowing);
    }, 1000);
  }

  function stopFollowing() {
    if (statusPoll !== null) clearInterval(statusPoll);
    statusPoll = null;
  }

  /// App mount: listen for the startup check and pick up an update found
  /// before a page reload (`auth_restore` rebuilds the page).
  async function attach(next: UpdateHost) {
    host = next;
    void api
      .getUpdateSupport()
      .then((support) => (current = support.current_version))
      .catch(() => {});
    const b = use();
    try {
      const status = await b.status();
      if (!status.update) return;
      info = status.update;
      phase = phaseOf(status);
      progress = status.progress;
      if (phase === "downloading") followDownload();
    } catch {
      // Status is a convenience; the startup check still announces.
    }
  }

  function detach() {
    for (const off of offs) off();
    offs = [];
    backend = null;
    host = NO_HOST;
    stopFollowing();
  }

  async function check() {
    phase = "checking";
    error = "";
    try {
      const next = await use().check();
      info = next;
      phase = next ? phaseOf(await use().status()) : "current";
    } catch (e) {
      error = errorMessage(e);
      phase = info ? "available" : "idle";
    }
  }

  async function download() {
    if (!info || phase === "downloading") return;
    const version = info.version;
    phase = "downloading";
    progress = null;
    error = "";
    try {
      await use().download();
      phase = "ready";
      if (sheet !== "review") {
        host.toast(t("updates.readyToast", { version }), { label: t("updates.restart"), run: openReview });
      }
    } catch (e) {
      progress = null;
      phase = "available";
      if (String(e) !== "cancelled") error = errorMessage(e);
    }
  }

  function cancelDownload() {
    void use().cancel().catch(() => {});
  }

  async function skip() {
    if (!info) return;
    const version = info.version;
    try {
      await use().skip(version);
      info = { ...info, skipped: true };
      sheet = null;
      host.toast(t("updates.skippedToast", { version }));
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function install(resume: boolean) {
    phase = "installing";
    sheet = null;
    error = "";
    try {
      // On Windows this ends the process; the simulator returns.
      await use().install(resume);
    } catch (e) {
      error = errorMessage(e);
      phase = "ready";
      host.toast(error);
    }
  }

  function restartNow() {
    return install(host.playing());
  }

  function armAfterTrack() {
    if (phase !== "ready") return;
    phase = "scheduled";
    fired = false;
    sheet = null;
    host.toast(t("updates.scheduledToast"), { label: t("common.cancel"), run: disarm });
  }

  function disarm() {
    if (phase === "scheduled") phase = "ready";
  }

  /// Fed from the player's position ticks, like the sleep timer. Pausing
  /// keeps it armed; it fires on the track's last seconds.
  function observe(positionMs: number, durationMs: number, playing: boolean, leadMs = 0) {
    if (phase !== "scheduled" || fired || !playing) return;
    if (!endOfTrackDue(positionMs, durationMs, leadMs)) return;
    fired = true;
    void (async () => {
      let resume = false;
      try {
        resume = await host.finishTrack();
      } catch {
        // Install anyway; the session still has the queue.
      }
      await install(resume);
    })();
  }

  function openReview() {
    if (info) sheet = "review";
  }

  function openHistory() {
    sheet = "history";
  }

  function showWhatsNew(view: WhatsNewView) {
    if (view.major && majorOf(view.version) === WELCOME_MAJOR) {
      welcome = view;
      welcomeByItself = true;
      sheet = null;
      return;
    }
    whatsNew = view;
    sheet = "whatsnew";
  }

  /// Settings → Updates: the running major's Welcome screen again.
  function openWelcome() {
    welcomeByItself = false;
    welcome = {
      version: current,
      major: true,
      entries: historyUpTo(current).filter((entry) => majorOf(entry.version) === majorOf(current)),
    };
  }

  /// The Welcome screen is on the window. It waits for the app (the login, setup and the mini player
  /// come first), so only now are its notes seen: closing OxiTide before keeps it for the next start.
  function welcomeShown() {
    if (!welcomeUnseen) return;
    welcomeUnseen = false;
    void api.markNotesSeen().catch(() => {});
  }

  /// Release notes from the Welcome screen: this version's, over it.
  function openWelcomeNotes() {
    if (welcome === null || welcome.entries.length === 0) {
      openHistory();
      return;
    }
    whatsNew = { ...welcome, major: false };
    sheet = "whatsnew";
  }

  /// True when closing it should say where to find it again.
  function closeWelcome(): boolean {
    const say = welcome !== null && welcomeByItself;
    welcome = null;
    return say;
  }

  function close() {
    sheet = null;
  }

  /// First start after an update: a toast with the bundled notes since the
  /// last ones shown, or for a new major its Welcome screen (or the sheet).
  async function announceWhatsNew() {
    try {
      const decision = await api.getWhatsNew();
      if (!decision) return;
      const entries = notesSince(decision.since, decision.current);
      const view: WhatsNewView = { version: decision.current, major: decision.mode === "sheet", entries };
      if (view.major && majorOf(view.version) === WELCOME_MAJOR) {
        welcomeUnseen = true;
        showWhatsNew(view);
        return;
      }
      void api.markNotesSeen().catch(() => {});
      if (entries.length === 0) return;
      if (view.major) {
        showWhatsNew(view);
      } else {
        host.toast(t("updates.updated", { version: decision.current }), {
          label: t("updates.whatsNew"),
          run: () => showWhatsNew(view),
        });
      }
    } catch {
      // Nothing to announce is fine.
    }
  }

  /// Dev builds: play an update through with a fake backend (Settings →
  /// Developer). Restart opens `after` instead of installing.
  function simulate(fake: UpdateInfo, makeFake: (restart: () => void) => UpdateBackend, after: WhatsNewView) {
    stopFollowing();
    simulated = true;
    connect(
      makeFake(() => {
        connect(makeBackend());
        simulated = false;
        info = null;
        phase = "current";
        progress = null;
        showWhatsNew(after);
      }),
    );
    info = fake;
    phase = "available";
    progress = null;
    error = "";
    sheet = "review";
  }

  return {
    get info() {
      return info;
    },
    get phase() {
      return phase;
    },
    get progress() {
      return progress;
    },
    get error() {
      return error;
    },
    get sheet() {
      return sheet;
    },
    get whatsNew() {
      return whatsNew;
    },
    get welcome() {
      return welcome;
    },
    get simulated() {
      return simulated;
    },
    get current() {
      return current;
    },
    /// Download progress 0–1, or null while the size is unknown.
    get fraction(): number | null {
      if (!progress?.total) return null;
      return Math.min(1, progress.downloaded / progress.total);
    },
    get badge(): BadgeState | null {
      if (!info) return null;
      switch (phase) {
        case "available":
          return info.skipped ? null : "available";
        case "downloading":
          return "downloading";
        case "ready":
        case "installing":
          return "ready";
        case "scheduled":
          return "scheduled";
        default:
          return null;
      }
    },
    /// "After this track" is offered only while something plays.
    get canFinishTrack() {
      return host.playing();
    },
    attach,
    detach,
    check,
    download,
    cancelDownload,
    skip,
    restartNow,
    install,
    armAfterTrack,
    disarm,
    observe,
    openReview,
    openHistory,
    showWhatsNew,
    openWelcome,
    welcomeShown,
    openWelcomeNotes,
    closeWelcome,
    close,
    announceWhatsNew,
    simulate,
  };
}

export type Updates = ReturnType<typeof createUpdates>;

export const updates = createUpdates();
