import { describe, expect, it } from "vitest";
import { SETTINGS_TABS } from "./settingsTabs";
import { SETTINGS_INDEX, searchSettings, type SettingEntry } from "./settingsIndex";
import { LOCAL_SETUP_ROW } from "./localLibrary";
import { JUMP_ROWS, TIDAL_SIGN_IN_ROW } from "./settingsJump.svelte";
import { i18n } from "./i18n.svelte";
import settingsView from "../views/Settings.svelte?raw";
import remote from "./components/RemoteSettings.svelte?raw";
import updates from "./components/UpdatesSection.svelte?raw";
import autoMix from "./components/settings/AutoMixPanel.svelte?raw";
import languagePicker from "./components/settings/LanguagePicker.svelte?raw";
// The Sources and Storage rows the index points at (T30): their ids are literal in these files.
import tidalBody from "./components/settings/TidalSourceBody.svelte?raw";
import localBody from "./components/settings/LocalSourceBody.svelte?raw";
import backups from "./components/settings/Backups.svelte?raw";
import accentSettings from "./components/settings/AccentSettings.svelte?raw";
import connectSettings from "./components/settings/ConnectSettings.svelte?raw";

const ctx = { rack: false, studio: false, glass: false, wallpaper: false, grain: false, glassPanels: false, exclusive: false };

describe("settings index", () => {
  it("has unique ids on real tabs", () => {
    const ids = SETTINGS_INDEX.map((entry) => entry.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const entry of SETTINGS_INDEX) expect(SETTINGS_TABS).toContain(entry.tab);
  });

  // Every result must point at an element the page really renders: the id is
  // a literal `id="…"` on a row/card (hotkey rows build theirs from the action).
  it("only points at ids present in the page sources", () => {
    const sources = [
      settingsView,
      remote,
      updates,
      autoMix,
      languagePicker,
      tidalBody,
      localBody,
      backups,
      connectSettings,
      accentSettings,
    ].join("\n");
    const missing = SETTINGS_INDEX.filter(
      (entry) =>
        !entry.id.startsWith("hotkey-") && !entry.id.startsWith("shortcut-") && !sources.includes(`id="${entry.id}"`),
    ).map((entry) => entry.id);
    expect(missing).toEqual([]);
    expect(sources).toContain("id={`hotkey-${entry.id}`}");
    expect(sources).toContain("id={`shortcut-${def.id}`}");
  });

  // Rows only a jump opens (not searchable): each is on a real tab, rendered with a
  // literal id, and not also a search entry (the jump would then have two targets).
  it("gives every jump-only row a real tab and a rendered id", () => {
    const sources = [settingsView, tidalBody, localBody, backups].join("\n");
    for (const row of JUMP_ROWS) {
      expect(SETTINGS_TABS).toContain(row.tab);
      expect(sources).toContain(`id="${row.id}"`);
      expect(SETTINGS_INDEX.some((entry) => entry.id === row.id)).toBe(false);
    }
    expect(JUMP_ROWS).toContainEqual({ id: TIDAL_SIGN_IN_ROW, tab: "sources" });
  });
});

describe("searchSettings", () => {
  it("returns nothing for a blank query", () => {
    expect(searchSettings("   ", ctx)).toEqual([]);
  });

  it("ranks a label hit above a keyword hit", () => {
    const hits = searchSettings("crossfade", ctx).map((e) => e.id);
    expect(hits[0]).toBe("crossfade");
    expect(hits).toContain("automix-style");
  });

  it("matches synonyms and prefixes", () => {
    expect(searchSettings("font", ctx)[0].id).toBe("typeface");
    expect(searchSettings("loud", ctx).map((e) => e.id)).toContain("replaygain");
    expect(searchSettings("lossl", ctx)[0].id).toBe("quality");
  });

  it("requires every word to match", () => {
    expect(searchSettings("cache location", ctx)[0].id).toBe("cache-location");
    expect(searchSettings("cache zzzz", ctx)).toEqual([]);
  });

  it("hides entries whose control is not on the page", () => {
    expect(searchSettings("lamp", ctx)).toEqual([]);
    expect(searchSettings("lamp", { ...ctx, rack: true }).map((e) => e.id)).toContain("rack-lamp");
    expect(searchSettings("dynamic color", { ...ctx, rack: true })).toEqual([]);
    // The name it had before 2.1 still finds it.
    expect(searchSettings("dynamic color", ctx)[0].id).toBe("accent-color");
    expect(searchSettings("amoled", ctx)).toEqual([]);
    expect(searchSettings("amoled", { ...ctx, studio: true })[0].id).toBe("studio-tone");
    // Glass is found through Mode until it is on; then its own rows come first.
    expect(searchSettings("acrylic", ctx).map((e) => e.id)).toEqual(["mode"]);
    expect(searchSettings("acrylic", { ...ctx, glass: true }).map((e) => e.id)).toContain("glass-material");
    // Linux has one material, so its row is the wallpaper's.
    const linux = searchSettings("wallpaper", { ...ctx, glass: true, wallpaper: true }).map((e) => e.id);
    expect(linux[0]).toBe("glass-wallpaper");
    expect(linux).not.toContain("glass-material");
    expect(searchSettings("wallpaper", { ...ctx, wallpaper: true }).map((e) => e.id)).not.toContain("glass-wallpaper");
    expect(searchSettings("tint", { ...ctx, glass: true })[0].id).toBe("glass-tint");
    expect(searchSettings("grain", ctx)).toEqual([]);
    expect(searchSettings("grain", { ...ctx, grain: true })[0].id).toBe("grain");
    expect(searchSettings("panel blur", ctx)).toEqual([]);
    expect(searchSettings("panel blur", { ...ctx, glassPanels: true })[0].id).toBe("panel-blur");
    expect(searchSettings("panel dim", { ...ctx, glassPanels: true })[0].id).toBe("panel-dim");
    expect(searchSettings("exclusive fails", ctx)).toEqual([]);
    expect(searchSettings("exclusive fails", { ...ctx, exclusive: true })[0].id).toBe("exclusive-fallback");
  });

  it("finds the output mode through the device list", () => {
    expect(searchSettings("bit-perfect", ctx)[0].id).toBe("device");
    expect(searchSettings("nickname", ctx)[0].id).toBe("device");
  });

  it("finds a hotkey by its action", () => {
    expect(searchSettings("hotkey next", ctx)[0].id).toBe("hotkey-next");
  });

  it("finds an in-app shortcut by its action", () => {
    expect(searchSettings("shortcut search scope", ctx)[0].id).toBe("shortcut-search-scope-next");
  });

  // Quality, allow-fallback and log out moved to TIDAL's Sources card (V2-D38); their old
  // section names still find them, and their index entries say which tab they are on.
  it("finds the moved TIDAL rows on the Sources tab by their old names", () => {
    const quality = searchSettings("streaming quality", ctx);
    expect(quality[0]).toMatchObject({ id: "quality", tab: "sources" });
    expect(searchSettings("lossless", ctx)[0].id).toBe("quality");
    expect(searchSettings("best available quality", ctx)[0]).toMatchObject({ id: "allow-fallback", tab: "sources" });
    expect(searchSettings("log out", ctx)[0]).toMatchObject({ id: "logout", tab: "sources" });
    expect(searchSettings("account", ctx)[0]).toMatchObject({ id: "logout", tab: "sources" });
  });

  it("finds Local's folders and the library backups, each on its own tab", () => {
    expect(searchSettings("rescan folder", ctx)[0]).toMatchObject({ id: "local-folders", tab: "sources" });
    // The per-drive switch on its folder rows (T51) is found through the row.
    expect(searchSettings("ssd", ctx)[0]).toMatchObject({ id: "local-folders", tab: "sources" });
    expect(searchSettings("folder image", ctx)[0]).toMatchObject({ id: "local-folder-art", tab: "sources" });
    expect(searchSettings("restore backup", ctx)[0]).toMatchObject({ id: "library-backups", tab: "storage" });
  });

  it("finds the mixes' reshuffle hour by what it does", () => {
    for (const query of ["reshuffle", "daily mixes", "mixes reshuffle"]) {
      expect(searchSettings(query, ctx)[0], query).toMatchObject({ id: "local-mixes-hour", tab: "sources" });
    }
  });

  it("finds the TIDAL Connect rows on the Connections tab", () => {
    const first = (query: string) => searchSettings(query, ctx)[0];
    expect(first("show connect devices")).toMatchObject({ id: "connect-devices", tab: "connections" });
    expect(first("firewall")).toMatchObject({ id: "connect-devices", tab: "connections" });
    expect(first("quit while casting")).toMatchObject({ id: "connect-on-quit", tab: "connections" });
    expect(first("forget device")).toMatchObject({ id: "connect-known", tab: "connections" });
    expect(first("cast log")).toMatchObject({ id: "connect-log", tab: "connections" });
    expect(first("cast report")).toMatchObject({ id: "connect-report", tab: "connections" });
    const cast = searchSettings("cast", ctx).map((entry) => entry.id);
    for (const id of ["connect-devices", "connect-on-quit", "connect-known", "connect-log", "connect-report"]) {
      expect(cast).toContain(id);
    }
  });

  // The 2026-12-21 regrouping: each row is on its new tab, and still found by its own words.
  it("finds the regrouped rows on their new tabs", () => {
    const first = (query: string) => searchSettings(query, ctx)[0];
    expect(first("quality badge")).toMatchObject({ id: "quality-badge", tab: "appearance" });
    expect(first("block explicit")).toMatchObject({ id: "block-explicit", tab: "playback" });
    expect(first("content labels")).toMatchObject({ id: "show-labels", tab: "playback" });
    expect(first("media keys")).toMatchObject({ id: "media-controls", tab: "system" });
    expect(first("scrobble")).toMatchObject({ id: "lastfm", tab: "connections" });
    // Where to play is still chosen in Playback.
    expect(SETTINGS_INDEX.find((entry) => entry.id === "connect-output")?.tab).toBe("playback");
  });

  it("gives the Local setup jump a row on the Sources tab", () => {
    const row = SETTINGS_INDEX.find((entry) => entry.id === LOCAL_SETUP_ROW);
    expect(row?.tab).toBe("sources");
  });

  it("caps the result count", () => {
    expect(searchSettings("e", ctx).length).toBeLessThanOrEqual(8);
  });

  it("matches the current language and the English, and CJK by substring", async () => {
    const entry = (id: string, label: string, en: string): SettingEntry => ({
      id,
      tab: "appearance",
      section: "",
      label,
      keywords: "",
      en: { section: "", label: en, keywords: "" },
    });
    const entries = [entry("theme", "Design", "Theme"), entry("density", "表示密度", "Density")];
    await i18n.setLanguage("de");
    try {
      expect(searchSettings("design", ctx, entries).map((e) => e.id)).toEqual(["theme"]);
      expect(searchSettings("theme", ctx, entries).map((e) => e.id)).toEqual(["theme"]);
      expect(searchSettings("密度", ctx, entries).map((e) => e.id)).toEqual(["density"]);
    } finally {
      await i18n.setLanguage("en");
    }
  });
});
