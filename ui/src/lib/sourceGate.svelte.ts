import type { AppGate, SourceInfo } from "./api";
import { tidalEnabled, viewForGate, type AppView } from "./sourceGate";
import { sources as appSources, type Sources } from "./sources.svelte";

/// The window's view and what TIDAL's state means to the app. The transitions are
/// plain calls so the app wires its side effects (queue restore, store resets) around
/// them and they can be tested without the app.
///
/// The sources are the app's one list (`lib/sources.svelte.ts`, which listens for
/// `source_changed`), not a copy: that list keeps its entries when only a source's
/// activity moves, so a scan's ticks do not re-run what reads `tidalLive`.
export function createSourceGate(sources: Sources = appSources) {
  let view = $state<AppView>("boot");
  let tidalSignedIn = $state(false);
  let sessionExpired = $state(false);

  return {
    get view() {
      return view;
    },
    /// TIDAL has a session (1.x's `loggedIn`, before V2 split it from the app's view).
    get tidalSignedIn() {
      return tidalSignedIn;
    },
    /// The full-screen login is showing because a session expired (its message).
    get sessionExpired() {
      return sessionExpired;
    },
    get sources() {
      return sources.list;
    },
    get tidalEnabled() {
      return tidalEnabled(sources.list);
    },
    /// TIDAL's data can be read: signed in and switched on. Read it through a `$derived`
    /// in effects, so they re-run when the answer changes, not when another source does.
    get tidalLive() {
      return tidalSignedIn && tidalEnabled(sources.list);
    },

    /// The start: the restored session, the gate's answer and the sources. `gate` is
    /// `null` when the gate could not be read, which falls back to 1.x's rule; `sources`
    /// is `null` when they could not be read, which leaves the list as it is.
    start(input: { gate: AppGate | null; signedIn: boolean; sources: SourceInfo[] | null }) {
      tidalSignedIn = input.signedIn;
      if (input.sources !== null) sources.apply(input.sources);
      view = input.gate !== null ? viewForGate(input.gate) : input.signedIn ? "app" : "login";
    },

    /// A setter's answer (the whole list, in order).
    setSources(next: SourceInfo[]) {
      sources.apply(next);
    },

    /// TIDAL signed in (the deep link, the paste-back, the inline sign-in or onboarding).
    /// The view is the caller's to change, once the queue has been restored.
    signedIn() {
      tidalSignedIn = true;
      sessionExpired = false;
    },
    /// Shows the app: after a full-screen login has restored its queue, or onboarding is done.
    enterApp() {
      view = "app";
    },

    /// TIDAL's session expired. With TIDAL the only source in use the full-screen login
    /// returns (`tidalOnly`, the payload's answer); with another source on, the app stays
    /// and TIDAL's pages show the inline sign-in. Returns whether the login is now the view.
    expired(tidalOnly: boolean): boolean {
      tidalSignedIn = false;
      if (!tidalOnly || view !== "app") return false;
      view = "login";
      sessionExpired = true;
      return true;
    },
    /// TIDAL signed out by the user. `gate` is the backend's answer after the sign-out,
    /// and `null` falls back to the login, as 1.x did.
    signedOut(gate: AppGate | null): AppView {
      tidalSignedIn = false;
      sessionExpired = false;
      view = gate !== null ? viewForGate(gate) : "login";
      return view;
    },
  };
}

export type SourceGate = ReturnType<typeof createSourceGate>;

export interface StartDeps {
  authRestore(): Promise<unknown>;
  getAppGate(): Promise<AppGate>;
  getSources(): Promise<SourceInfo[]>;
}

/// The start: the restored TIDAL session first (it waits for the engine), then the
/// gate and the sources. A failed restore still reads the gate, and its message comes
/// back for the window to show.
export async function startSourceGate(gate: SourceGate, deps: StartDeps): Promise<string> {
  let error = "";
  let signedIn = false;
  try {
    signedIn = Boolean(await deps.authRestore());
  } catch (e) {
    error = String(e);
  }
  const answer: AppGate | null = await deps.getAppGate().catch(() => null);
  const sources: SourceInfo[] | null = await deps.getSources().catch(() => null);
  gate.start({ gate: answer, signedIn, sources });
  return error;
}
