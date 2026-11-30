import type { CastErrorCode, CastNoticeDto } from "./api";
import { t, type MessageKey } from "./i18n.svelte";

/// The words for casting's error and notice codes (plan 2026-11-28, "T63 and T64"). A
/// command fails as `<code>: <message>`; the message is for logs and is never shown.

const ERROR_KEYS: Record<CastErrorCode, MessageKey> = {
  nothing_to_cast: "cast.error.nothingToCast",
  devices_off: "cast.error.devicesOff",
  signed_out: "cast.error.signedOut",
  not_found: "cast.error.notFound",
  certificate_rejected: "cast.error.certificateRejected",
  already_casting: "cast.error.alreadyCasting",
  connect_changed: "cast.error.connectChanged",
  failed: "cast.error.failed",
};

function isErrorCode(code: string): code is CastErrorCode {
  return Object.prototype.hasOwnProperty.call(ERROR_KEYS, code);
}

/// The code of a failed cast command; anything unrecognized is `failed`.
export function castErrorCode(error: unknown): CastErrorCode {
  const text = error instanceof Error ? error.message : String(error);
  const code = text.split(":", 1)[0].trim();
  return isErrorCode(code) ? code : "failed";
}

/// What to say when casting to `device` fails with `code`.
export function castErrorText(code: CastErrorCode, device: string): string {
  return t(ERROR_KEYS[code], { device });
}

export interface CastNoticeText {
  text: string;
  severity: "info" | "error";
}

/// A notice's sentence. A code this build does not know says nothing.
export function castNoticeText(notice: CastNoticeDto): CastNoticeText | null {
  const params = { device: notice.device_name };
  switch (notice.code) {
    case "lost":
      return { text: t("cast.notice.lost", params), severity: "error" };
    case "certificate_rejected":
      return { text: t("cast.notice.certificateRejected", params), severity: "error" };
    case "server_error":
      return { text: t("cast.notice.serverError", params), severity: "error" };
    case "signed_out":
      return { text: t("cast.notice.signedOut", params), severity: "error" };
    case "load_failed":
      return { text: t("cast.notice.loadFailed", params), severity: "error" };
    case "connect_changed":
      return { text: t("cast.notice.connectChanged", params), severity: "error" };
    // A stop pressed on the device, or another app taking it over (not told apart yet).
    case "device_ended":
      return { text: t("cast.notice.deviceEnded", params), severity: "info" };
    case "not_responding":
      return { text: t("cast.notice.notResponding", params), severity: "info" };
    case "local_skipped": {
      const count = notice.count ?? 0;
      return count > 0 ? { text: t("cast.notice.localSkipped", { ...params, count }), severity: "info" } : null;
    }
    case "left_playing":
      return { text: t("cast.notice.leftPlaying", params), severity: "info" };
    default:
      return null;
  }
}
