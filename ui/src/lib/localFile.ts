import { api } from "./api";
import { libraryErrorMessage } from "./localLibrary";
import type { TrackRef } from "./refs";
import type { Toasts } from "./toasts.svelte";

/// "Show in folder" for a local track: Rust reveals the file in the file manager. A refusal
/// (its drive is away, or the file is no longer on it) is shown as an error toast, with the
/// two known refusals translated. Without a toast store the refusal has nowhere to show.
export async function showLocalFile(track: TrackRef, toasts?: Toasts): Promise<void> {
  try {
    await api.localShowInFolder(track);
  } catch (error) {
    toasts?.show(libraryErrorMessage(String(error)), { severity: "error" });
  }
}
