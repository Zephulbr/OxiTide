import { t, type RemoteKey } from "./i18n.svelte";
import { RemoteError } from "./rpc";

/// The phone's words for casting's codes (TC-D12). The PC's messages are for its logs and
/// are never shown.

const ERROR_KEYS: Record<string, RemoteKey> = {
  nothing_to_cast: "cast.error.nothingToCast",
  devices_off: "cast.error.devicesOff",
  signed_out: "cast.error.signedOut",
  not_found: "cast.error.notFound",
  certificate_rejected: "cast.error.certificateRejected",
  already_casting: "cast.error.alreadyCasting",
  connect_changed: "cast.error.connectChanged",
  forbidden: "cast.error.forbidden",
};

/// What to say when `remote_cast_to` fails. A transport failure (the PC unreachable, busy)
/// keeps its own wording.
export function castFailure(error: unknown, device: string): string {
  if (error instanceof RemoteError) {
    const key = Object.prototype.hasOwnProperty.call(ERROR_KEYS, error.code) ? ERROR_KEYS[error.code] : undefined;
    if (key) return t(key, { device });
    if (["offline", "unauthorized", "timeout", "rate_limited", "busy"].includes(error.code)) return error.message;
  }
  return t("cast.error.failed", { device });
}

/// A playback error of the engine's cast (`cast_<code>`), in place of the PC's message.
export function castPlaybackError(code: string): string {
  if (code === "cast_not_responding") return t("cast.playback.notResponding");
  if (code === "cast_lost") return t("cast.playback.lost");
  // The device ended the session: a stop pressed on it, or another app taking it over.
  if (code === "cast_device_ended") return t("cast.playback.deviceEnded");
  return t("cast.playback.stopped");
}
