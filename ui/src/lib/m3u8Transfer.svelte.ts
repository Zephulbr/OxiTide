import { getContext, setContext } from "svelte";
import { api, type M3u8ExportReport, type M3u8ImportMiss, type M3u8ImportReport, type OxitidePlaylist } from "./api";
import { copyText } from "./clipboard";
import { errorMessage } from "./errors";
import { t } from "./i18n.svelte";
import { oxitidePlaylists } from "./oxitidePlaylists.svelte";
import type { PlaylistRef } from "./refs";
import type { Toasts } from "./toasts.svelte";

/// M3U8 import and export (V2-D22): the report dialog's state and the two flows, with the
/// backend injected. The dialogs that pick the files are native and run from Rust: nothing
/// here names a path, and the misses (which name the user's files) are shown and copied, never
/// logged.

/// How many misses the report lists; the rest are counted. *Copy list* copies every one.
export const MISSES_SHOWN = 200;

export interface M3u8Deps {
  importFile(): Promise<M3u8ImportReport | null>;
  exportFile(id: PlaylistRef): Promise<M3u8ExportReport | null>;
  copy(text: string): Promise<boolean>;
  /// Puts a playlist the import made into the sidebar's list.
  apply(playlist: OxitidePlaylist): void;
}

export interface M3u8Host {
  toasts: Toasts;
  /// Opens a playlist's page.
  open(id: PlaylistRef): void;
}

const defaultDeps: M3u8Deps = {
  importFile: () => api.oxitidePlaylistImport(),
  exportFile: (id) => api.oxitidePlaylistExport(id),
  copy: copyText,
  apply: (playlist) => oxitidePlaylists.apply(playlist),
};

export interface M3u8Transfer {
  /// The report the dialog shows: set when an import had misses or matched nothing.
  readonly report: M3u8ImportReport | null;
  /// An import or export is running (its file dialog may be open).
  readonly busy: boolean;
  /// The misses the dialog lists (the first `MISSES_SHOWN`) and how many more there are.
  readonly shown: readonly M3u8ImportMiss[];
  readonly hidden: number;
  /// Asks for a file and imports it. The playlist opens when one was made.
  importPlaylist(): Promise<void>;
  /// Asks where to save and writes the playlist there.
  exportPlaylist(id: PlaylistRef): Promise<void>;
  /// Copies every miss, one per line (`<line>: <text>`, then the label in brackets).
  copyMisses(): Promise<void>;
  closeReport(): void;
}

/// The text *Copy list* puts on the clipboard: one miss per line, in file order.
export function missesText(misses: readonly M3u8ImportMiss[]): string {
  return misses
    .map((miss) => `${miss.line}: ${miss.text}${miss.label !== null ? ` [${miss.label}]` : ""}`)
    .join("\n");
}

export function createM3u8Transfer(host: M3u8Host, deps: M3u8Deps = defaultDeps): M3u8Transfer {
  let report = $state.raw<M3u8ImportReport | null>(null);
  let busy = $state(false);

  return {
    get report() {
      return report;
    },
    get busy() {
      return busy;
    },
    get shown() {
      return report === null ? [] : report.misses.slice(0, MISSES_SHOWN);
    },
    get hidden() {
      return report === null ? 0 : Math.max(0, report.misses.length - MISSES_SHOWN);
    },
    async importPlaylist() {
      if (busy) return;
      busy = true;
      try {
        const done = await deps.importFile();
        // A cancelled dialog is not an event.
        if (done === null) return;
        if (done.playlist !== null) {
          deps.apply(done.playlist);
          host.open(done.playlist.id);
        }
        if (done.playlist !== null && done.misses.length === 0) {
          host.toasts.show(t("m3u8.imported", { name: done.playlist.name, count: done.added }), {
            severity: "success",
          });
        } else {
          report = done;
        }
      } catch (failure) {
        host.toasts.show(errorMessage(failure), { severity: "error" });
      } finally {
        busy = false;
      }
    },
    async exportPlaylist(id) {
      if (busy) return;
      busy = true;
      try {
        const done = await deps.exportFile(id);
        if (done === null) return;
        host.toasts.show(
          t("m3u8.exported", { file: done.file_name, comments: done.comments }),
          { severity: "success" },
        );
      } catch (failure) {
        host.toasts.show(errorMessage(failure), { severity: "error" });
      } finally {
        busy = false;
      }
    },
    async copyMisses() {
      if (report === null) return;
      const copied = await deps.copy(missesText(report.misses));
      host.toasts.show(copied ? t("m3u8.report.copied") : t("m3u8.report.copyFailed"), {
        severity: copied ? "success" : "error",
      });
    },
    closeReport() {
      report = null;
    },
  };
}

/// The context key (exported so a component test can provide a transfer).
export const M3U8_CONTEXT = Symbol("m3u8-transfer");

/// Makes `transfer` the one the app's sidebar, playlist page and report dialog use.
export function setM3u8Transfer(transfer: M3u8Transfer) {
  setContext(M3U8_CONTEXT, transfer);
}

/// The app's transfer, or `undefined` outside the app (a component under test).
export function getM3u8Transfer(): M3u8Transfer | undefined {
  return getContext<M3u8Transfer | undefined>(M3U8_CONTEXT);
}
