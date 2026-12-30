/// What lies over the page, one step of the phone's Back each (RM2-D7): the player, the queue or lyrics in
/// it, a sheet. A page is an address (`#/album/…`); a layer is a history entry on the same address, and every
/// entry's state names all the layers open at it. So Back, Forward and a reload need no counting: the entry
/// says what is open.
///
/// `history.go` answers later, with a `popstate`. Until it has, further changes wait in line.

export type Layer = "player" | "panel" | "sheet";

/// What a reload brings back. A sheet's items are gone with the page that made them.
const LASTING: readonly Layer[] = ["player", "panel"];

type Step = { kind: "push"; open: readonly Layer[] } | { kind: "back"; by: number } | { kind: "go"; hash: string };

/// A `history.go` that finds no entry answers nothing at all; the line must not wait for it for ever.
const ANSWER_MS = 700;

function layersIn(state: unknown): Layer[] {
  const named = (state as { layers?: unknown } | null)?.layers;
  if (!Array.isArray(named)) return [];
  const known = LASTING.filter((layer) => named.includes(layer));
  // The queue or lyrics are never open without the player.
  return known.includes("player") ? known : [];
}

export class Layers {
  open = $state.raw<readonly Layer[]>([]);
  private line: Step[] = [];
  private waiting: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly win: Window = window) {}

  /// Follows Back and Forward, and brings back what was open before a reload. Returns the stop.
  start(): () => void {
    const named = (this.win.history.state as { layers?: unknown } | null)?.layers;
    const kept = layersIn(this.win.history.state);
    this.open = kept;
    const lost = Array.isArray(named) ? named.length - kept.length : 0;
    if (lost > 0) this.add({ kind: "back", by: lost });
    const onPop = (event: PopStateEvent) => this.popped(event.state);
    this.win.addEventListener("popstate", onPop);
    return () => {
      this.win.removeEventListener("popstate", onPop);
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
    this.add({ kind: "push", open: this.open });
  }

  /// Closes a layer and whatever lies over it.
  close(layer: Layer) {
    const at = this.open.indexOf(layer);
    if (at < 0) return;
    const by = this.open.length - at;
    this.open = this.open.slice(0, at);
    this.add({ kind: "back", by });
  }

  /// Opens a page (`#/album/1`). What lies over the page closes first, so Back from the new page leads to the
  /// one before it.
  go(href: string) {
    if (this.open.length > 0) this.close(this.open[0]);
    this.add({ kind: "go", hash: href.replace(/^#/, "") });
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
        this.win.history.pushState({ layers: [...step.open] }, "");
      } else if (step.kind === "go") {
        this.win.location.hash = step.hash;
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
    this.open = layersIn(state);
  }
}
