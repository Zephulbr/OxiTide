// Dev builds only (Settings → Developer): a fake update played through the
// real store and sheets, with the bundled notes and a fake download (update
// flow spec §5, tier A). Nothing here talks to the updater.
import type { ReleaseEntry, UpdateInfo, UpdateProgress } from "./api";
import { historyUpTo } from "./releaseNotes";
import type { UpdateBackend, WhatsNewView } from "./updates.svelte";

/// Sample notes for a major update (the real ones come from v2.0.0.md).
const SAMPLE_MAJOR: ReleaseEntry = {
  version: "2.0.0",
  summary: "Sample notes: OxiTide 2.0 plays your own music files beside TIDAL.",
  before: [
    "Sample: the first start moves your library, queue and history to 2.0's format. Your settings carry over. 1.x can't read the new format.",
  ],
  sections: [
    {
      kind: "new",
      items: [
        { text: "**Local files.** Add music folders; they get their own tab beside TIDAL.", issues: [] },
        { text: "**Tag editor.** Fix titles, artists and covers of your own files.", issues: [] },
      ],
    },
    {
      kind: "improvements",
      items: [{ text: "**Pictures for local music.** Off until you turn it on.", issues: [] }],
    },
    { kind: "fixes", items: [{ text: "**Everything from 1.x.** Every fix up to 1.2.x.", issues: [54] }] },
  ],
};

export type SimulatedKind = "minor" | "major";

/// The fake update and what What's new shows after its "restart". A minor
/// update offers the newest bundled release to a build two releases older.
export function simulation(kind: SimulatedKind, current: string): { info: UpdateInfo; after: WhatsNewView } {
  if (kind === "major") {
    return {
      info: { version: "2.0.0", current_version: current, notes: null, date: null, changelog: [SAMPLE_MAJOR], skipped: false },
      after: { version: "2.0.0", major: true, entries: [SAMPLE_MAJOR] },
    };
  }
  const recent = historyUpTo(current).slice(0, 3);
  const offered = recent[0]?.version ?? current;
  const installed = recent[recent.length - 1]?.version ?? current;
  const changelog = recent.slice(0, 2);
  return {
    info: { version: offered, current_version: installed, notes: null, date: null, changelog, skipped: false },
    after: { version: offered, major: false, entries: changelog },
  };
}

const FAKE_SIZE = 14_600_000;

/// A backend whose download ticks for a few seconds and whose install calls
/// `restart` instead of installing.
export function fakeBackend(info: UpdateInfo, restart: () => void): UpdateBackend {
  let onProgress: ((progress: UpdateProgress) => void) | null = null;
  let cancelled = false;
  return {
    check: async () => info,
    status: async () => ({ update: info, phase: "available", progress: null }),
    download: () =>
      new Promise<void>((resolve, reject) => {
        cancelled = false;
        let downloaded = 0;
        const timer = setInterval(() => {
          if (cancelled) {
            clearInterval(timer);
            reject("cancelled");
            return;
          }
          downloaded = Math.min(FAKE_SIZE, downloaded + 450_000 + Math.random() * 300_000);
          onProgress?.({ downloaded, total: FAKE_SIZE });
          if (downloaded >= FAKE_SIZE) {
            clearInterval(timer);
            resolve();
          }
        }, 120);
      }),
    cancel: async () => {
      cancelled = true;
    },
    install: async () => restart(),
    skip: async () => {},
    onFound: () => () => {},
    onProgress: (callback) => {
      onProgress = callback;
      return () => {
        onProgress = null;
      };
    },
  };
}
