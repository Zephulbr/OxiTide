import { describe, expect, it, vi } from "vitest";
import type { SourceInfo } from "./api";
import type { Route } from "./nav.svelte";
import { isTidalPage, leavesMini, startRouteFor, tidalEnabled, viewForGate } from "./sourceGate";
import { createSourceGate as createGate, startSourceGate, type StartDeps } from "./sourceGate.svelte";
import { createSources } from "./sources.svelte";

/// Each gate gets its own source list, never the app's.
const quietSources = () => createSources({ load: async () => [], listen: async () => () => {} });
const createSourceGate = () => createGate(quietSources());

function source(key: string, state: SourceInfo["state"]): SourceInfo {
  return {
    key,
    kind: key === "tidal" ? "tidal" : "local",
    name: key,
    state,
    activity: { kind: "none" },
    caps: { search: false, library: false, favorites: false, lyrics: false, artwork: false, tag_editing: false },
  };
}

/// A 1.x config that migrated: TIDAL signed out, Local appended and never set up.
const migrated = () => [source("tidal", "signed_out"), source("local", "needs_setup")];

describe("the gate's views", () => {
  it("shows the view the start gate names", () => {
    expect(viewForGate("onboarding")).toBe("onboarding");
    expect(viewForGate("tidal_login")).toBe("login");
    expect(viewForGate("app")).toBe("app");
  });

  it("counts TIDAL as enabled unless the registry has switched it off", () => {
    expect(tidalEnabled([source("tidal", "signed_out")])).toBe(true);
    expect(tidalEnabled([source("tidal", "disabled")])).toBe(false);
    expect(tidalEnabled([source("local", "ready")])).toBe(true);
  });

  it("leaves mini for the login and onboarding only", () => {
    expect(leavesMini("login")).toBe(true);
    expect(leavesMini("onboarding")).toBe(true);
    expect(leavesMini("app")).toBe(false);
    expect(leavesMini("boot")).toBe(false);
  });
});

describe("TIDAL's pages", () => {
  it("names TIDAL's pages, with and without a ref", () => {
    const tidal: Route[] = [
      { name: "albums" },
      { name: "tracks" },
      { name: "later" },
      { name: "feed" },
      { name: "playlists" },
      { name: "mixes" },
      { name: "playlist", id: "p-1" },
      { name: "album", id: "tidal:123" },
      { name: "artist", id: "tidal:9" },
      { name: "artist-all", id: "tidal:9", tab: "albums" } as unknown as Route,
      { name: "radio", id: "tidal:7" },
    ];
    for (const route of tidal) expect(isTidalPage(route), route.name).toBe(true);
  });

  it("does not count Home or a Local mix as TIDAL's: neither turns into TIDAL's sign-in (V2-D11)", () => {
    expect(isTidalPage({ name: "home" })).toBe(false);
    expect(isTidalPage({ name: "local-mix", id: "genre:jazz" })).toBe(false);
  });

  it("leaves the other sources' pages and the shared ones alone", () => {
    expect(isTidalPage({ name: "settings" })).toBe(false);
    // Explore holds every source's search, so it stays open with TIDAL signed out or off.
    expect(isTidalPage({ name: "explore" })).toBe(false);
    expect(isTidalPage({ name: "explore", q: "abba" } as unknown as Route)).toBe(false);
    expect(isTidalPage({ name: "history", tab: "recent" } as unknown as Route)).toBe(false);
    expect(isTidalPage({ name: "album", id: "local:abc" })).toBe(false);
    expect(isTidalPage({ name: "artist", id: "local:abc" })).toBe(false);
    expect(isTidalPage({ name: "radio", id: "local:abc" })).toBe(false);
    expect(isTidalPage({ name: "some-future-page" } as unknown as Route)).toBe(false);
  });

  it("follows the ref for a playlist: TIDAL's bare UUID is TIDAL's, an OxiTide ref is nobody's", () => {
    const uuid = "6f1c9b2a-1d3e-4f5a-8b6c-7d8e9f0a1b2c";
    expect(isTidalPage({ name: "playlist", id: uuid })).toBe(true);
    expect(isTidalPage({ name: "playlist", id: `tidal:${uuid}` })).toBe(true);
    // With TIDAL signed out or off, this page stays open instead of showing TIDAL's sign-in.
    expect(isTidalPage({ name: "playlist", id: `oxitide:${uuid}` })).toBe(false);
  });

  it("starts a finished setup on Home, whichever source is the default", () => {
    expect(startRouteFor("tidal")).toEqual({ name: "home" });
    expect(startRouteFor("local")).toEqual({ name: "home" });
  });
});

describe("the gate store", () => {
  it("opens the app for a signed-in start, with TIDAL live", () => {
    const gate = createSourceGate();
    gate.start({ gate: "app", signedIn: true, sources: [source("tidal", "ready"), source("local", "ready")] });
    expect(gate.view).toBe("app");
    expect(gate.tidalSignedIn).toBe(true);
    expect(gate.tidalLive).toBe(true);
  });

  it("starts the full-screen login when the gate says so", () => {
    const gate = createSourceGate();
    gate.start({ gate: "tidal_login", signedIn: false, sources: [source("tidal", "signed_out")] });
    expect(gate.view).toBe("login");
    expect(gate.sessionExpired).toBe(false);
  });

  it("starts onboarding when the gate says so", () => {
    const gate = createSourceGate();
    gate.start({ gate: "onboarding", signedIn: false, sources: [source("tidal", "signed_out"), source("local", "needs_setup")] });
    expect(gate.view).toBe("onboarding");
  });

  it("falls back to 1.x's rule when the gate cannot be read", () => {
    const signedOut = createSourceGate();
    signedOut.start({ gate: null, signedIn: false, sources: null });
    expect(signedOut.view).toBe("login");

    const signedIn = createSourceGate();
    signedIn.start({ gate: null, signedIn: true, sources: null });
    expect(signedIn.view).toBe("app");
  });

  it("treats a switched-off TIDAL as not live, even with a session", () => {
    const gate = createSourceGate();
    gate.start({ gate: "app", signedIn: true, sources: [source("tidal", "disabled"), source("local", "ready")] });
    expect(gate.tidalSignedIn).toBe(true);
    expect(gate.tidalEnabled).toBe(false);
    expect(gate.tidalLive).toBe(false);
  });

  it("returns the login on a TIDAL-only expiry, with its message", () => {
    const gate = createSourceGate();
    gate.start({ gate: "app", signedIn: true, sources: [source("tidal", "ready")] });
    expect(gate.expired(true)).toBe(true);
    expect(gate.view).toBe("login");
    expect(gate.sessionExpired).toBe(true);
    expect(gate.tidalSignedIn).toBe(false);
  });

  it("keeps the app on an expiry with another source in use, leaving TIDAL's pages to sign in", () => {
    const gate = createSourceGate();
    gate.start({ gate: "app", signedIn: true, sources: [source("tidal", "ready"), source("local", "ready")] });
    expect(gate.expired(false)).toBe(false);
    expect(gate.view).toBe("app");
    expect(gate.sessionExpired).toBe(false);
    expect(gate.tidalSignedIn).toBe(false);
    expect(gate.tidalLive).toBe(false);
  });

  it("keeps the app when a never-set-up source is enabled, as the backend counts it (the 1.x case)", () => {
    // The backend's rule: `needs_setup` is enabled, so a migrated 1.x config is not TIDAL-only
    // and its expiry is the inline notice, not the login. Left as the backend decides; reported.
    const gate = createSourceGate();
    gate.start({ gate: "app", signedIn: true, sources: migrated() });
    expect(gate.expired(false)).toBe(false);
    expect(gate.view).toBe("app");
  });

  it("does not take the login over onboarding for an expiry", () => {
    const gate = createSourceGate();
    gate.start({ gate: "onboarding", signedIn: true, sources: [source("tidal", "ready")] });
    expect(gate.expired(true)).toBe(false);
    expect(gate.view).toBe("onboarding");
  });

  it("shows the gate's answer after a sign-out, and the login (1.x) when that answer is missing", () => {
    const gate = createSourceGate();
    gate.start({ gate: "app", signedIn: true, sources: [source("tidal", "ready")] });
    expect(gate.signedOut("tidal_login")).toBe("login");
    expect(gate.tidalSignedIn).toBe(false);

    const other = createSourceGate();
    other.start({ gate: "app", signedIn: true, sources: [source("tidal", "ready"), source("local", "ready")] });
    expect(other.signedOut("app")).toBe("app");
    expect(other.view).toBe("app");

    const unknown = createSourceGate();
    unknown.start({ gate: "app", signedIn: true, sources: [] });
    expect(unknown.signedOut(null)).toBe("login");
  });

  it("signs in from the login, then enters the app once the queue is restored", () => {
    const gate = createSourceGate();
    gate.start({ gate: "tidal_login", signedIn: false, sources: [source("tidal", "signed_out")] });
    gate.signedIn();
    expect(gate.tidalSignedIn).toBe(true);
    expect(gate.view).toBe("login");
    gate.enterApp();
    expect(gate.view).toBe("app");
  });

  it("clears the expiry message on a sign-in", () => {
    const gate = createSourceGate();
    gate.start({ gate: "app", signedIn: true, sources: [source("tidal", "ready")] });
    gate.expired(true);
    gate.signedIn();
    expect(gate.sessionExpired).toBe(false);
  });

  it("reads the shared source list: a change reaching it counts, a scan's tick changes nothing", async () => {
    let emit: (info: SourceInfo) => void = () => {};
    const list = createSources({
      load: async () => [],
      listen: async (handler) => {
        emit = handler;
        return () => {};
      },
    });
    list.start();
    await Promise.resolve();
    const gate = createGate(list);
    gate.start({ gate: "app", signedIn: true, sources: [source("tidal", "ready"), source("local", "ready")] });
    const before = gate.sources;

    emit({ ...source("local", "ready"), activity: { kind: "scanning", done: 3, total: 40 } });
    expect(gate.sources).toBe(before);

    emit(source("tidal", "disabled"));
    expect(gate.sources.map((info) => [info.key, info.state])).toEqual([
      ["tidal", "disabled"],
      ["local", "ready"],
    ]);
    expect(gate.tidalEnabled).toBe(false);
    expect(gate.tidalLive).toBe(false);
  });

  it("keeps the list it has when the start could not read the sources", () => {
    const list = quietSources();
    list.apply([source("tidal", "disabled")]);
    const gate = createGate(list);
    gate.start({ gate: "app", signedIn: true, sources: null });
    expect(gate.tidalEnabled).toBe(false);
  });
});

describe("the start sequence", () => {
  function deps(overrides: Partial<StartDeps> = {}): StartDeps {
    return {
      authRestore: vi.fn(async () => null),
      getAppGate: vi.fn(async () => "tidal_login" as const),
      getSources: vi.fn(async () => [source("tidal", "signed_out")]),
      ...overrides,
    };
  }

  it("restores the session, then reads the gate and the sources", async () => {
    const gate = createSourceGate();
    const d = deps({
      authRestore: vi.fn(async () => ({ user: "x" })),
      getAppGate: vi.fn(async () => "app" as const),
      getSources: vi.fn(async () => [source("tidal", "ready")]),
    });
    expect(await startSourceGate(gate, d)).toBe("");
    expect(gate.view).toBe("app");
    expect(gate.tidalSignedIn).toBe(true);
    expect(gate.tidalLive).toBe(true);
  });

  it("starts the full-screen login for a signed-out TIDAL-only start", async () => {
    const gate = createSourceGate();
    expect(await startSourceGate(gate, deps())).toBe("");
    expect(gate.view).toBe("login");
  });

  it("starts onboarding when the gate says so", async () => {
    const gate = createSourceGate();
    await startSourceGate(gate, deps({ getAppGate: async () => "onboarding" as const }));
    expect(gate.view).toBe("onboarding");
  });

  it("reads the gate after a failed restore and returns its message", async () => {
    const gate = createSourceGate();
    const d = deps({
      authRestore: vi.fn(async () => {
        throw "token store unavailable";
      }),
      getAppGate: vi.fn(async () => "app" as const),
      getSources: vi.fn(async () => [source("tidal", "signed_out"), source("local", "ready")]),
    });
    expect(await startSourceGate(gate, d)).toBe("token store unavailable");
    expect(d.getAppGate).toHaveBeenCalledOnce();
    expect(gate.view).toBe("app");
    expect(gate.tidalSignedIn).toBe(false);
  });

  it("falls back to 1.x's rule when the gate fails, and to no sources when they fail", async () => {
    const signedOut = createSourceGate();
    await startSourceGate(
      signedOut,
      deps({ getAppGate: vi.fn(async () => {
        throw "gate";
      }) }),
    );
    expect(signedOut.view).toBe("login");

    const signedIn = createSourceGate();
    await startSourceGate(
      signedIn,
      deps({
        authRestore: async () => ({ user: "x" }),
        getAppGate: vi.fn(async () => {
          throw "gate";
        }),
        getSources: vi.fn(async () => {
          throw "sources";
        }),
      }),
    );
    expect(signedIn.view).toBe("app");
    expect(signedIn.sources).toEqual([]);
    expect(signedIn.tidalEnabled).toBe(true);
  });
});
