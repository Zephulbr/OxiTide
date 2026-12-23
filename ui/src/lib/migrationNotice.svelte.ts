import { api, type MigrationNoticeDto } from "./api";

/// The release build's one-time first-run notice (V2 M7, M7-D7): what happened to the 1.x
/// data. The backend keeps it until it is dismissed (`migration.json`); the UI asks for it
/// once per start, so the notice area's remounts (mini mode) never ask again.

export type MigrationKey =
  | "notices.migrated"
  | "notices.adopted"
  | "notices.adoptedUndated"
  | "notices.takenBack"
  | "notices.migrationFailed";

/// How long the notice stays up when it goes away by itself (owner, 2026-12-23).
export const MIGRATION_NOTICE_MS = 8000;

export interface MigrationView {
  tone: "info" | "warning";
  key: MigrationKey;
  params: Record<string, string | number>;
  /// Whether there is a copy of the 1.x data to look at: Settings → Storage lists it (BK-D14).
  copy: boolean;
  /// The files that did not read, joined as the language joins a list; null when none.
  skipped: string | null;
  /// Whether it goes away by itself. Bad news stays until it is closed.
  leaves: boolean;
}

/// The notice's words and parts. Pure: `formatDate` and `joinList` take `i18n.locale`.
export function migrationView(
  dto: MigrationNoticeDto,
  formatDate: (rfc3339: string) => string | null,
  joinList: (items: string[]) => string,
): MigrationView {
  const skipped = dto.skipped?.length ? joinList(dto.skipped) : null;
  const rest = { copy: !!dto.backup_dir, skipped, leaves: dto.outcome !== "failed" && skipped === null };
  switch (dto.outcome) {
    case "migrated":
      return { tone: "info", key: "notices.migrated", params: {}, ...rest };
    case "adopted": {
      const date = dto.since ? formatDate(dto.since) : null;
      return date === null
        ? { tone: "info", key: "notices.adoptedUndated", params: {}, ...rest }
        : { tone: "info", key: "notices.adopted", params: { date }, ...rest };
    }
    case "taken_back": {
      // The backend always gives a time; a date that will not format is shown as it came.
      const date = (dto.since && formatDate(dto.since)) || dto.since || "";
      return { tone: "info", key: "notices.takenBack", params: { date, count: dto.plays_added }, ...rest };
    }
    case "failed":
      return { tone: "warning", key: "notices.migrationFailed", params: {}, ...rest };
  }
}

/// The notice's `since` as a date alone (M7-D7); null when it does not parse.
export function formatMigrationDate(locale: string, rfc3339: string): string | null {
  const date = new Date(rfc3339);
  if (Number.isNaN(date.getTime())) return null;
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium" }).format(date);
}

/// `Intl.ListFormat` is ES2021; the project's TypeScript lib stops at ES2020, so it is typed here.
type ListFormatter = new (locale: string, options: { style: string; type: string }) => {
  format(list: string[]): string;
};

/// File names as the language reads a list. Where the webview has no `Intl.ListFormat`
/// they are comma-separated.
export function joinFileNames(locale: string, names: string[]): string {
  const ListFormat = (Intl as unknown as { ListFormat?: ListFormatter }).ListFormat;
  return ListFormat ? new ListFormat(locale, { style: "long", type: "conjunction" }).format(names) : names.join(", ");
}

export interface MigrationNoticeDeps {
  get(): Promise<MigrationNoticeDto | null>;
  dismiss(): Promise<void>;
}

const apiDeps: MigrationNoticeDeps = {
  get: () => api.getMigrationNotice(),
  dismiss: () => api.dismissMigrationNotice(),
};

export function createMigrationNotice(deps: MigrationNoticeDeps = apiDeps) {
  let notice = $state<MigrationNoticeDto | null>(null);
  let started = false;
  return {
    get notice(): MigrationNoticeDto | null {
      return notice;
    },
    /// Asks the backend once; later calls do nothing. A failed read shows nothing: the
    /// backend keeps the notice, so the next start asks again.
    start() {
      if (started) return;
      started = true;
      void (async () => {
        try {
          notice = await deps.get();
        } catch {
          notice = null;
        }
      })();
    },
    /// Hides the notice and records the dismissal; a refusal rejects (the notice stays
    /// hidden for this start, and the backend shows it again next time).
    async dismiss(): Promise<void> {
      notice = null;
      await deps.dismiss();
    },
  };
}

export type MigrationNotice = ReturnType<typeof createMigrationNotice>;

export const migrationNotice = createMigrationNotice();
