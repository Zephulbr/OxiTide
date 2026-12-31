import { hrefFor, parseHash, tabFor, tabIn, type HomeFeed, type RemoteRoute, type Tab } from "./routes";

/// Where the phone is (RM2-D5, D7): one of three tabs, the pages open over it, and what lies over those: the
/// player, the queue or lyrics in it, a sheet.
///
/// Every page and every layer over a tab is one step of the phone's Back. Changing tabs is none. A page is an
/// address (`#/album/…`); a layer is a history entry on the same address. Every entry's state says all of what is
/// open at it, so Back, Forward and a reload need no counting.
///
/// `history.go` answers later, with a `popstate`. Until it has, further changes wait in line.

export type Layer = "player" | "panel" | "sheet";

/// A page that is open over the tab. It stays as it is while others cover it, and is there again on Back.
export interface OpenPage {
  readonly key: string;
  readonly route: RemoteRoute;
  /// How many entries lie under it, down to the tab's own.
  readonly depth: number;
}

/// What an entry's `history.state` says.
interface Entry {
  key: string;
  depth: number;
  /// The tab's address, under the pages.
  under: string;
  layers: Layer[];
}

/// What a reload brings back. A sheet's items are gone with the page that made them.
const LASTING: readonly Layer[] = ["player", "panel"];

/// Pages that stay loaded under the top one. One further back is loaded again when Back reaches it.
const KEPT_PAGES = 6;

type Step =
  | { kind: "push"; entry: Entry; href: string }
  | { kind: "replace"; entry: Entry; href: string }
  | { kind: "back"; by: number };

/// A `history.go` that finds no entry answers nothing at all; the line must not wait for it for ever.
const ANSWER_MS = 700;

const FIRST = "#/home";
const TAB_KEY = "tab";

let made = 0;
/// Unique across reloads too: older entries keep their keys. (`crypto.randomUUID` needs HTTPS.)
const newKey = () => `${Date.now().toString(36)}-${(made += 1)}`;

function namedLayers(state: unknown): unknown[] {
  const named = (state as { layers?: unknown } | null)?.layers;
  return Array.isArray(named) ? named : [];
}

function layersIn(state: unknown): Layer[] {
  const named = namedLayers(state);
  const known = LASTING.filter((layer) => named.includes(layer));
  // The queue or lyrics are never open without the player.
  return known.includes("player") ? known : [];
}

/// An entry this page wrote, or null.
function entryIn(state: unknown): Entry | null {
  const entry = state as Partial<Entry> | null;
  if (typeof entry?.key !== "string" || typeof entry.under !== "string") return null;
  if (typeof entry.depth !== "number" || !(entry.depth >= 0)) return null;
  return { key: entry.key, depth: entry.depth, under: entry.under, layers: layersIn(state) };
}

export class Nav {
  tab = $state<Tab>("home");
  /// Which of Home's lists is chosen.
  feed = $state<HomeFeed>("home");
  pages = $state.raw<readonly OpenPage[]>([]);
  open = $state.raw<readonly Layer[]>([]);

  /// Entries under the tab's own: none, unless an address was typed over another.
  private tabDepth = 0;
  private line: Step[] = [];
  private waiting: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly win: Window = window) {}

  /// The page on top, or null on a tab's own page.
  get top(): OpenPage | null {
    return this.pages[this.pages.length - 1] ?? null;
  }

  /// The tab's own address.
  get under(): string {
    return this.tab === "home" ? `#/${this.feed}` : `#/${this.tab}`;
  }

  /// Reads the address, follows Back and Forward, and brings back what was open before a reload. Returns the stop.
  start(): () => void {
    const state: unknown = this.win.history.state;
    this.arrive(state, 0);
    const lost = namedLayers(state).length - this.open.length;
    if (lost > 0) this.add({ kind: "back", by: lost });
    const onPop = (event: PopStateEvent) => this.popped(event.state);
    // An address typed or set by hand. `popstate` tells of it too, except where it does not.
    const onHash = () => {
      if (!entryIn(this.win.history.state)) this.popped(null);
    };
    this.win.addEventListener("popstate", onPop);
    this.win.addEventListener("hashchange", onHash);
    return () => {
      this.win.removeEventListener("popstate", onPop);
      this.win.removeEventListener("hashchange", onHash);
      if (this.waiting) clearTimeout(this.waiting);
      this.waiting = null;
      this.line = [];
    };
  }

  has(layer: Layer): boolean {
    return this.open.includes(layer);
  }

  show(layer: Layer) {
    if (this.has(layer)) return;
    this.open = [...this.open, layer];
    this.push();
  }

  /// Closes a layer and whatever lies over it.
  close(layer: Layer) {
    const at = this.open.indexOf(layer);
    if (at < 0) return;
    const by = this.open.length - at;
    this.open = this.open.slice(0, at);
    this.add({ kind: "back", by });
  }

  /// Opens an address of this page (`#/album/1`). What lies over the page closes first, so Back from the new one
  /// leads to the one before it.
  go(href: string) {
    const route = parseHash(href);
    if (route.name === "now" || route.name === "queue") {
      this.show("player");
      if (route.name === "queue") this.show("panel");
      return;
    }
    if (tabIn(route)) return this.toTab(hrefFor(route));
    if (this.open.length > 0) this.close(this.open[0]);
    if (this.top && hrefFor(this.top.route) === hrefFor(route)) return;
    this.pages = [...this.pages, { key: newKey(), route, depth: this.depth + 1 }].slice(-KEPT_PAGES);
    this.push();
  }

  /// To a tab's own page (`#/library`, `#/foryou`). Everything over it closes. Not a step of Back.
  toTab(href: string) {
    const by = this.open.length + this.depth;
    this.open = [];
    this.pages = [];
    this.tabDepth = 0;
    this.setTab(href);
    if (by > 0) this.add({ kind: "back", by });
    this.add({ kind: "replace", entry: this.entry(), href: this.under });
  }

  /// The phone's Back, as a key on the page.
  back() {
    if (this.open.length > 0) return this.close(this.open[this.open.length - 1]);
    const top = this.top;
    if (!top) return;
    // The first page of this visit was opened by its address: the tab it belongs to takes its place.
    if (top.depth === 0) return this.toTab(this.under);
    const below = this.pages[this.pages.length - 2];
    if (below ? below.depth === top.depth - 1 : top.depth === this.tabDepth + 1) this.pages = this.pages.slice(0, -1);
    this.add({ kind: "back", by: 1 });
  }

  private get depth(): number {
    return this.top?.depth ?? this.tabDepth;
  }

  private entry(): Entry {
    return { key: this.top?.key ?? TAB_KEY, depth: this.depth, under: this.under, layers: [...this.open] };
  }

  private setTab(href: string) {
    const route = parseHash(href);
    this.tab = tabIn(route) ?? "home";
    if (route.name === "home" || route.name === "foryou" || route.name === "mixes") this.feed = route.name;
  }

  private push() {
    const href = this.top ? hrefFor(this.top.route) : this.under;
    this.add({ kind: "push", entry: this.entry(), href });
  }

  /// Shows what the current entry says. `depth` is what an entry that says nothing has under it.
  private arrive(state: unknown, depth: number) {
    const route = parseHash(this.win.location.hash);
    const entry = entryIn(state);
    this.open = entry?.layers ?? layersIn(state);
    if (tabIn(route)) {
      this.pages = [];
      this.tabDepth = entry?.depth ?? depth;
      this.setTab(hrefFor(route));
    } else if (route.name === "now" || route.name === "queue") {
      // The addresses of the old tabs. They are no place any more: the player opens over Home.
      this.pages = [];
      this.tabDepth = depth;
      this.setTab(FIRST);
      this.stamp();
      this.go(hrefFor(route));
      return;
    } else {
      const key = entry?.key ?? newKey();
      const at = this.pages.findIndex((page) => page.key === key);
      if (at >= 0) this.pages = this.pages.slice(0, at + 1);
      else {
        const page = { key, route, depth: entry?.depth ?? depth };
        this.pages = [...this.pages.filter((under) => under.depth < page.depth), page].slice(-KEPT_PAGES);
      }
      if (entry) this.setTab(entry.under);
      else if (depth === 0) this.setTab(tabFor(route));
    }
    if (!entry) this.stamp();
  }

  private stamp() {
    const href = this.top ? hrefFor(this.top.route) : this.under;
    this.win.history.replaceState(this.entry(), "", href);
  }

  private add(step: Step) {
    if (step.kind === "back") {
      // What is still in line was never an entry: it is dropped instead of gone back over.
      let by = step.by;
      while (by > 0 && this.line[this.line.length - 1]?.kind === "push") {
        this.line.pop();
        by -= 1;
      }
      if (by === 0) return;
      this.line.push({ kind: "back", by });
    } else {
      this.line.push(step);
    }
    this.next();
  }

  private next() {
    while (this.waiting === null) {
      const step = this.line.shift();
      if (!step) return;
      if (step.kind === "push") {
        this.win.history.pushState(step.entry, "", step.href);
      } else if (step.kind === "replace") {
        this.win.history.replaceState(step.entry, "", step.href);
      } else {
        this.waiting = setTimeout(() => this.answered(), ANSWER_MS);
        this.win.history.go(-step.by);
      }
    }
  }

  private answered() {
    if (this.waiting) clearTimeout(this.waiting);
    this.waiting = null;
    this.next();
  }

  private popped(state: unknown) {
    if (this.waiting !== null) {
      // Changes made meanwhile are about to be written; otherwise the entry knows best, also when it was
      // the phone's Back that came first.
      const settled = this.line.length === 0;
      this.answered();
      if (!settled) return;
    }
    this.arrive(state, this.depth + this.open.length + 1);
  }
}
