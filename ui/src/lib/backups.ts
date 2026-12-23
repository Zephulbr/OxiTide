import type {
  BackupChoice,
  BackupOrigin,
  BackupSetDto,
  EarlierDataDto,
  MissingPlaylist,
  RestorePlanDto,
  RestoreRollback,
} from "./api";
import { clockOptions, TIME_OF_DAY } from "./clock.svelte";
import type { IconName } from "./components/Icon.svelte";
import { i18n, t, type MessageKey } from "./i18n.svelte";
import { formatSize } from "./settingsView";
import { backupReasonKey } from "./sourceSettings";

/// The words of the Backups section and its dialogs (spec
/// `2026-12-19-oxitide-backups-and-going-back-design.md`, BK-D7 to BK-D19), kept apart from
/// the components so they can be tested without a DOM. Every line is a whole message; a
/// list inside one is joined the way the language joins lists.

/// `Intl.ListFormat` is ES2021; the project's TypeScript lib stops at ES2020, so it is typed here.
type ListFormatter = new (locale: string, options: { style: string; type: string }) => { format(list: string[]): string };

export function joinList(items: string[]): string {
  const ListFormat = (Intl as unknown as { ListFormat?: ListFormatter }).ListFormat;
  return ListFormat ? new ListFormat(i18n.locale, { style: "long", type: "conjunction" }).format(items) : items.join(", ");
}

/// A sentence that may end in a date: where the language abbreviates the month with a full
/// stop ("22. Dez."), the sentence's own would double it.
export function sentence(text: string): string {
  return text.replace(/[.][.](?=\s|$)/g, ".");
}

// ---- Dates --------------------------------------------------------------------

function parse(at: string | number | null): Date | null {
  if (at === null) return null;
  const date = new Date(at);
  return Number.isNaN(date.getTime()) ? null : date;
}

function timeOf(date: Date): string {
  return new Intl.DateTimeFormat(i18n.locale, clockOptions(TIME_OF_DAY)).format(date);
}

/// The year of a date from an earlier one. A coming date is at most 30 days away.
function yearOf(date: Date, now: Date): "numeric" | undefined {
  return date.getFullYear() < now.getFullYear() ? "numeric" : undefined;
}

/// "Dec 15", with the year when it is an earlier one.
export function dayText(at: string | number | null, now = new Date()): string {
  const date = parse(at);
  if (date === null) return t("backups.unknownWhen");
  return new Intl.DateTimeFormat(i18n.locale, { month: "short", day: "numeric", year: yearOf(date, now) }).format(date);
}

/// "Dec 15, 23:16", with the year when it is an earlier one.
export function whenText(at: string | number | null, now = new Date()): string {
  const date = parse(at);
  if (date === null) return t("backups.unknownWhen");
  const options = clockOptions({ month: "short", day: "numeric", year: yearOf(date, now), ...TIME_OF_DAY });
  return new Intl.DateTimeFormat(i18n.locale, options).format(date);
}

type Near = "today" | "yesterday" | null;

/// By the calendar, not by hours: 23:50 is yesterday at 00:10.
function nearness(date: Date, now: Date): Near {
  const day = (d: Date, back = 0) => new Date(d.getFullYear(), d.getMonth(), d.getDate() - back).getTime();
  if (day(date) === day(now)) return "today";
  return day(date) === day(now, 1) ? "yesterday" : null;
}

/// "Today, 19:13", "Yesterday, 15:26", then "Dec 15, 23:16".
export function relativeWhen(at: string | null, now = new Date()): string {
  const date = parse(at);
  const near = date && nearness(date, now);
  if (!date || !near) return whenText(at, now);
  return t(near === "today" ? "backups.today" : "backups.yesterday", { time: timeOf(date) });
}

export function lastBackupText(at: string | null, now = new Date()): string {
  const date = parse(at);
  const near = date && nearness(date, now);
  if (!date || !near) return t("backups.last", { when: whenText(at, now) });
  return t(near === "today" ? "backups.lastToday" : "backups.lastYesterday", { time: timeOf(date) });
}

// ---- The list -----------------------------------------------------------------

export interface SetLine {
  icon: IconName;
  /// Taken before a change, or made by the user: the icon is tinted.
  special: boolean;
  title: string;
  facts: string;
}

/// How a set reads in the list (BK-D13): a daily set leads with when it was made, one taken
/// before a change with that change, one the user made says so.
export function setLine(set: BackupSetDto, appVersion: string, now = new Date()): SetLine {
  const inside = [
    set.counts && set.counts.playlists > 0 ? t("backups.playlists", { count: set.counts.playlists }) : "",
    set.plays ? t("backups.plays", { count: set.plays }) : "",
    formatSize(set.bytes),
    set.app_version !== null && set.app_version !== appVersion ? t("backups.version", { version: set.app_version }) : "",
  ];
  const facts = (...parts: string[]) => parts.filter((part) => part !== "").join(" · ");
  if (set.reason === "daily") {
    return { icon: "calendar-clock", special: false, title: relativeWhen(set.created_at, now), facts: facts(...inside) };
  }
  const when = whenText(set.created_at, now);
  if (set.reason === "manual") {
    return { icon: "save", special: true, title: t("backups.byYou"), facts: facts(when, ...inside, t("backups.untilDeleted")) };
  }
  const title = set.subject ? t("backups.beforeDeleting", { name: set.subject.name }) : t(backupReasonKey(set.reason));
  return { icon: "bookmark", special: true, title, facts: facts(when, ...inside) };
}

/// Why a set can't be deleted, for its lock and its menu.
export function lockText(set: BackupSetDto): string | null {
  switch (set.lock) {
    case "newest":
      return t("backups.lock.newest");
    case "problem":
      return t("backups.lock.problem");
    case "foreign":
      return t("backups.lock.foreign");
    default:
      return null;
  }
}

/// What a folder of earlier data is and holds (BK-D14).
export function earlierLine(data: EarlierDataDto, now = new Date()): { title: string; facts: string } {
  const day = dayText(data.at, now);
  if (data.kind === "v2_set_aside") {
    return { title: t("earlier.v2"), facts: [t("earlier.setAsideOn", { day }), formatSize(data.bytes)].join(" · ") };
  }
  const has = [
    data.settings ? t("earlier.has.settings") : "",
    data.history ? t("earlier.has.history") : "",
    data.queue ? t("earlier.has.queue") : "",
  ].filter((part) => part !== "");
  const facts = [t("earlier.copiedOn", { day }), has.length > 0 ? joinList(has) : "", formatSize(data.bytes)];
  return { title: t("earlier.v1"), facts: facts.filter((part) => part !== "").join(" · ") };
}

// ---- The restore list (BK-D7) ---------------------------------------------------

export type PartKey = "library" | "history" | "queue" | "settings" | "sources";

const PART_TITLES: Record<PartKey, MessageKey> = {
  library: "backups.part.library",
  history: "backups.part.history",
  queue: "backups.part.queue",
  settings: "backups.part.settings",
  sources: "backups.part.sources",
};

export interface PartRow {
  key: PartKey;
  title: string;
  /// What ticking it does, or why it has no box.
  text: string;
  /// Ticking it would change something.
  offered: boolean;
  /// Bringing it back restarts the app.
  restarts: boolean;
}

function libraryText(plan: RestorePlanDto, old: boolean): string {
  const part = plan.library;
  switch (part.state) {
    case "absent":
      return t(old ? "backups.row.absent1x" : "backups.row.absent");
    case "unreadable":
      return t("backups.row.unreadable");
    case "closed":
      return t("backups.row.closed");
    case "same":
      return t("backups.row.same");
    case "kept":
      return t("backups.row.libraryKept");
    case "differs": {
      const { playlists, favorites } = part;
      if (playlists.length === 0) return t("backups.row.favorites", { count: favorites });
      if (favorites > 0) return t("backups.row.playlistsAndFavorites", { playlists: playlists.length, favorites });
      return playlists.length === 1
        ? t("backups.row.playlist", { name: playlists[0].name })
        : t("backups.row.playlists", { count: playlists.length });
    }
  }
}

function historyText(plan: RestorePlanDto, old: boolean): string {
  const part = plan.history;
  switch (part.state) {
    case "absent":
      return t(old ? "backups.row.absent1x" : "backups.row.absent");
    case "unreadable":
      return t("backups.row.unreadable");
    case "same":
      return t(old ? "backups.row.historyHeld1x" : "backups.row.historyHeld");
    case "full":
      return t("backups.row.historyFull", { limit: part.limit });
    case "differs":
      return t("backups.row.history", { count: part.plays });
  }
}

/// The parts in their order, each with its one line. `old` is the copy of the 1.x data.
export function partRows(plan: RestorePlanDto, old: boolean, now = new Date()): PartRow[] {
  const day = dayText(plan.created_at, now);
  const absent = t(old ? "backups.row.absent1x" : "backups.row.absent");
  const plain = { absent, unreadable: t("backups.row.unreadable"), same: t("backups.row.same") };
  const { queue, settings, sources } = plan;
  let queueText: string;
  if (queue.state !== "differs") queueText = plain[queue.state];
  else if (queue.then === 0) queueText = t("backups.row.queueEmptyThen");
  else if (queue.now === 0) queueText = t("backups.row.queueEmptyNow", { then: queue.then });
  else queueText = t("backups.row.queue", { now: queue.now, then: queue.then });
  let settingsText: string;
  if (settings.state !== "differs") settingsText = plain[settings.state];
  else if (old) settingsText = t("backups.row.settings1x", { count: settings.count });
  else settingsText = t("backups.row.settings", { count: settings.count, day });
  let sourcesText: string;
  if (sources.state !== "differs") sourcesText = plain[sources.state];
  else if (sources.folders) sourcesText = t("backups.row.folders", { now: sources.now, then: sources.then, day });
  else sourcesText = t("backups.row.sources", { day });
  const row = (key: PartKey, text: string, offered: boolean, restarts = false): PartRow => ({
    key,
    title: t(PART_TITLES[key]),
    text: sentence(text),
    offered,
    restarts,
  });
  return [
    row("library", libraryText(plan, old), plan.library.state === "differs"),
    row("history", historyText(plan, old), plan.history.state === "differs"),
    row("queue", queueText, queue.state === "differs", true),
    row("settings", settingsText, settings.state === "differs", true),
    row("sources", sourcesText, sources.state === "differs", true),
  ];
}

/// The playlists a tick on *Playlists and favorites* would bring back.
export function missingPlaylists(plan: RestorePlanDto): MissingPlaylist[] {
  return plan.library.state === "differs" ? plan.library.playlists : [];
}

/// What the ticked parts ask the backend for. `picked` are the playlists still ticked.
export function choiceOf(ticks: ReadonlySet<PartKey>, picked: ReadonlySet<string>): BackupChoice {
  return {
    playlists: ticks.has("library") ? [...picked] : [],
    favorites: ticks.has("library"),
    history: ticks.has("history"),
    queue: ticks.has("queue"),
    settings: ticks.has("settings"),
    sources: ticks.has("sources"),
  };
}

export function isOld(origin: BackupOrigin): boolean {
  return origin.kind === "earlier";
}

// ---- Put everything back (BK-D9, BK-D9a) -----------------------------------------

/// How many playlists a list names before "and N more".
const NAMES_SHOWN = 6;

export function nameList(names: string[]): string {
  if (names.length <= NAMES_SHOWN) return joinList(names);
  const rest = t("backups.all.moreNames", { count: names.length - NAMES_SHOWN });
  return joinList([...names.slice(0, NAMES_SHOWN), rest]);
}

function count(key: "backups.playlists" | "backups.favorites" | "backups.plays", n: number): string[] {
  return n > 0 ? [t(key, { count: n })] : [];
}

/// What putting everything back does, in sentences built from the parts that differ only.
export function rollbackSentences(back: RestoreRollback, day: string): string[] {
  const added = [
    ...count("backups.playlists", back.playlists_added.length),
    ...count("backups.favorites", back.favorites_added),
    ...count("backups.plays", back.plays_added),
  ];
  const addedCount = back.playlists_added.length + back.favorites_added + back.plays_added;
  const returns = [...count("backups.favorites", back.favorites_back), ...count("backups.plays", back.plays_back)];
  // The playlists by name while they are few, or else how many.
  if (back.playlists_back.length > 3) returns.unshift(...count("backups.playlists", back.playlists_back.length));
  else returns.unshift(...back.playlists_back);
  const reverts = [
    back.playlists_changed.length > 0 ? t("backups.all.thing.changed", { count: back.playlists_changed.length }) : "",
    back.queue ? t("backups.all.thing.queue") : "",
    back.settings > 0 ? t("backups.all.thing.settings", { count: back.settings }) : "",
    back.sources ? t("backups.all.thing.sources") : "",
  ].filter((thing) => thing !== "");
  const revertsCount =
    back.playlists_changed.length + (back.queue ? 1 : 0) + back.settings + (back.sources ? 2 : 0);
  return [
    added.length > 0 ? t("backups.all.removed", { count: addedCount, things: joinList(added), day }) : "",
    returns.length > 0
      ? t("backups.all.returns", {
          count: back.playlists_back.length + back.favorites_back + back.plays_back,
          names: joinList(returns),
        })
      : "",
    reverts.length > 0 ? t("backups.all.reverts", { count: revertsCount, things: joinList(reverts) }) : "",
    back.library_closed ? t("backups.all.closed") : "",
    t("backups.all.restarts"),
  ]
    .filter((text) => text !== "")
    .map(sentence);
}

/// The confirmation's two lists: what goes, and what comes back.
export function rollbackItems(back: RestoreRollback, day: string): { goes: string[]; returns: string[] } {
  const goes = [
    back.playlists_added.length > 0
      ? t("backups.all.playlistsAdded", { count: back.playlists_added.length, day, names: nameList(back.playlists_added) })
      : "",
    back.playlists_changed.length > 0
      ? t("backups.all.playlistsChanged", {
          count: back.playlists_changed.length,
          day,
          names: nameList(back.playlists_changed),
        })
      : "",
    back.library_closed ? t("backups.all.closed") : "",
    back.favorites_added > 0 ? t("backups.all.favoritesAdded", { count: back.favorites_added, day }) : "",
    back.plays_added > 0 ? t("backups.all.playsAdded", { count: back.plays_added, day }) : "",
    back.queue ? t("backups.all.queue", { now: back.queue[0], then: back.queue[1] }) : "",
    back.settings > 0 ? t("backups.all.settings", { count: back.settings, day }) : "",
    back.sources ? t("backups.all.sources") : "",
  ]
    .filter((item) => item !== "")
    .map(sentence);
  const line = (names: string, n: number) => t("backups.all.returns", { count: n, names });
  const returns = [
    ...(back.playlists_back.length > 0 ? [line(nameList(back.playlists_back), back.playlists_back.length)] : []),
    ...count("backups.favorites", back.favorites_back).map((names) => line(names, back.favorites_back)),
    ...count("backups.plays", back.plays_back).map((names) => line(names, back.plays_back)),
  ];
  return { goes, returns };
}
