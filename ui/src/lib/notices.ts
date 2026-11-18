import type { LibraryNotice, NoticesDto } from "./api";

/// The notice area's items (V2-D31, V2-D36): one per kind the backend reports, in the
/// order the area shows them. Pure; the component chooses the words and the buttons.
export type NoticeId = "library" | "local-db" | "tidal";
export type NoticeKey =
  | "notices.libraryNewer"
  | "notices.libraryRestored"
  | "notices.libraryLost"
  | "notices.libraryFailed"
  | "notices.localDbRebuilt"
  | "notices.tidalSignedOut";

export interface NoticeView {
  id: NoticeId;
  tone: "info" | "warning";
  key: NoticeKey;
  params: Record<string, string>;
  /// Dismissing also accepts the warning in the backend (`library_dismiss_warning`);
  /// otherwise the dismissal lasts for this session only.
  persistent: boolean;
  /// Offers Settings, where the library's backups are kept.
  settings: boolean;
  /// Offers *Sign in* and *Disable TIDAL*.
  tidal: boolean;
}

export function noticeViews(
  dto: NoticesDto,
  dismissed: ReadonlySet<NoticeId>,
  formatWhen: (rfc3339: string) => string,
): NoticeView[] {
  const views: NoticeView[] = [];
  if (dto.library !== null && !dismissed.has("library")) views.push(libraryView(dto.library, formatWhen));
  if (dto.local_db !== null && !dismissed.has("local-db")) {
    views.push({
      id: "local-db",
      tone: "info",
      key: "notices.localDbRebuilt",
      params: {},
      persistent: false,
      settings: false,
      tidal: false,
    });
  }
  if (dto.tidal_signed_out && !dismissed.has("tidal")) {
    views.push({
      id: "tidal",
      tone: "info",
      key: "notices.tidalSignedOut",
      params: {},
      persistent: false,
      settings: false,
      tidal: true,
    });
  }
  return views;
}

function libraryView(library: LibraryNotice, formatWhen: (rfc3339: string) => string): NoticeView {
  const common = { id: "library" as const, persistent: true, settings: true, tidal: false };
  switch (library.kind) {
    case "newer":
      return { ...common, tone: "warning", key: "notices.libraryNewer", params: {} };
    case "restored":
      return {
        ...common,
        tone: "info",
        key: "notices.libraryRestored",
        params: { when: formatWhen(library.backup_at) },
      };
    case "lost":
      return { ...common, tone: "warning", key: "notices.libraryLost", params: {} };
    case "failed":
      return { ...common, tone: "warning", key: "notices.libraryFailed", params: { message: library.message } };
  }
}
