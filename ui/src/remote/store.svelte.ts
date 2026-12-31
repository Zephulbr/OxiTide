import type { FavoriteChange, QueueItem, RemoteQueuePage, RemoteState } from "../lib/api";
import { castPlaybackError } from "./castText";
import { QUEUE_PAGE, QueueCache } from "./queueCache";
import { RemoteError, type Call } from "./rpc";
import { t } from "./i18n.svelte";

/// connecting → live; reconnecting while the stream is down; unpaired when
/// the PC no longer knows this phone (never paired, or revoked).
export type Phase = "connecting" | "live" | "reconnecting" | "unpaired";

type SourceLike = Pick<EventSource, "addEventListener" | "close"> & {
  onerror: ((this: EventSource, ev: Event) => unknown) | null;
};

export interface StoreDeps {
  call: Call;
  openEvents?: (url: string) => SourceLike;
  now?: () => number;
  setTimer?: (fn: () => void, ms: number) => unknown;
  clearTimer?: (handle: unknown) => void;
}

const EVENTS = ["snapshot", "state", "position", "error", "session", "favorite", "revoked"] as const;
const MAX_BACKOFF_MS = 15_000;
/// How long the phone shows a skip that the PC has not confirmed (plan P-3).
const TRUST_MS = 3000;

/// The phone's playback state: SSE snapshot + deltas, a paged queue cache
/// invalidated by `queueRev`, and reconnect with backoff (spec §6.4–§6.5).
export class RemoteStore {
  phase = $state<Phase>("connecting");
  state = $state<RemoteState | null>(null);
  /// Session note ("Signed out on the PC"), empty when fine.
  session = $state("");
  /// Last playback error reported by the PC.
  playbackError = $state("");
  /// Whether *Retry* answers it. A cast's error does not: retrying would play from the PC.
  retryable = $state(true);
  /// Bumps whenever queue rows change, so views re-read the cache.
  queueVersion = $state(0);
  readonly queue = new QueueCache();
  /// A heart changed on the PC (or echoed from this phone).
  onFavorite: ((change: FavoriteChange) => void) | null = null;

  private deps: Required<StoreDeps>;
  private source: SourceLike | null = null;
  private timer: unknown = null;
  private attempts = 0;
  private anchor = { positionMs: 0, at: 0 };
  /// When the PC last said how long the sleep timer has left.
  private sleepSaidAt = 0;
  private loading = new Set<number>();
  private stopped = false;
  /// What the PC said last. `state` is ahead of it while a skip is expected.
  private told: RemoteState | null = null;
  private expected: { index: number; rev: number; timer: unknown } | null = null;

  constructor(deps: StoreDeps) {
    this.deps = {
      openEvents: (url) => new EventSource(url),
      now: () => Date.now(),
      setTimer: (fn, ms) => setTimeout(fn, ms),
      clearTimer: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
      ...deps,
    };
  }

  start() {
    this.stopped = false;
    void this.probe();
  }

  stop() {
    this.stopped = true;
    this.closeStream();
    this.clearTimer();
  }

  /// Reconnect right away (the page became visible again).
  wake() {
    if (this.stopped || this.phase === "live" || this.phase === "unpaired") return;
    this.clearTimer();
    this.attempts = 0;
    void this.probe();
  }

  /// One RPC to learn whether the PC is reachable and still knows us, then
  /// open the event stream.
  async probe() {
    try {
      const state = await this.deps.call<RemoteState>("get_remote_state");
      if (this.stopped) return;
      this.applyState(state, true);
      this.openStream();
    } catch (e) {
      if (this.stopped) return;
      if (e instanceof RemoteError && e.status === 401) {
        this.closeStream();
        this.phase = "unpaired";
        return;
      }
      this.scheduleRetry();
    }
  }

  private openStream() {
    this.closeStream();
    const source = this.deps.openEvents("/api/events");
    for (const name of EVENTS) {
      source.addEventListener(name, (event) => this.handle(name, (event as MessageEvent).data));
    }
    source.onerror = () => {
      // EventSource hides the status: drop it and re-probe, which tells a
      // revoked phone (401) from a sleeping PC (network error).
      this.closeStream();
      this.scheduleRetry();
    };
    this.source = source;
  }

  private closeStream() {
    this.source?.close();
    this.source = null;
  }

  private clearTimer() {
    if (this.timer !== null) this.deps.clearTimer(this.timer);
    this.timer = null;
  }

  private scheduleRetry() {
    this.clearTimer();
    this.phase = this.state ? "reconnecting" : "connecting";
    const delay = Math.min(MAX_BACKOFF_MS, 1000 * 2 ** this.attempts);
    this.attempts += 1;
    this.timer = this.deps.setTimer(() => {
      this.timer = null;
      void this.probe();
    }, delay);
  }

  handle(name: string, data: string) {
    let payload: unknown;
    try {
      payload = JSON.parse(data);
    } catch {
      return;
    }
    switch (name) {
      case "snapshot":
        this.attempts = 0;
        this.phase = "live";
        this.applyState(payload as RemoteState, true);
        break;
      case "state":
        this.applyState(payload as RemoteState, false);
        break;
      case "position":
        this.applyPosition(payload as { positionMs: number; durationMs: number });
        break;
      case "error": {
        const { code, message } = payload as { code: string; message: string };
        const casting = code.startsWith("cast_");
        this.playbackError = casting ? castPlaybackError(code) : message;
        this.retryable = !casting;
        break;
      }
      case "session": {
        const kind = payload as "loggedOut" | "expired" | "ok";
        this.session =
          kind === "loggedOut"
            ? t("session.loggedOut")
            : kind === "expired"
              ? t("session.expired")
              : "";
        break;
      }
      case "favorite":
        this.onFavorite?.(payload as FavoriteChange);
        break;
      case "revoked":
        this.closeStream();
        void this.probe();
        break;
    }
  }

  applyState(next: RemoteState, snapshot: boolean) {
    const changed = this.queue.sync(next.queueRev, next.queueLen);
    if (snapshot || changed) {
      this.loading.clear();
      this.queueVersion += 1;
    }
    if (next.loggedIn) this.session = "";
    else if (!this.session) this.session = t("session.signIn");
    if (next.playing) this.playbackError = "";
    this.told = next;
    this.sleepSaidAt = this.deps.now();
    // States sent before the PC took the skip still name the track before it.
    const waiting = !snapshot && this.expected !== null && next.currentIndex !== this.expected.index;
    if (waiting && next.queueRev === this.expected?.rev) this.present(this.ahead(next));
    else {
      this.forget();
      this.present(next);
    }
  }

  private present(state: RemoteState) {
    this.state = state;
    this.anchor = { positionMs: state.positionMs, at: this.deps.now() };
  }

  /// The queue row a skip goes to: the next one (round to the first with *Repeat all*) or the one before it. Null
  /// at either end.
  beside(way: 1 | -1): number | null {
    const state = this.state;
    const index = state?.currentIndex ?? null;
    if (!state || index === null) return null;
    if (way < 0) return index > 0 ? index - 1 : null;
    if (index + 1 < state.queueLen) return index + 1;
    return state.repeat === "all" && state.queueLen > 1 ? 0 : null;
  }

  /// The queue row that plays after this one, by the engine's own rule (`Queue::peek_next_index`). Null when the
  /// music ends there.
  comesNext(): number | null {
    const index = this.state?.currentIndex ?? null;
    if (!this.state || index === null) return null;
    if (this.state.repeat === "one") return index;
    if (index + 1 < this.state.queueLen) return index + 1;
    return this.state.repeat === "all" ? 0 : null;
  }

  /// Shows row `index` as the one that plays, before the PC says so. Without a word from it in 3 s, or with
  /// `null` (it refused), the phone shows what the PC says.
  expect(index: number | null) {
    this.forget();
    if (!this.told || !this.state) return;
    if (index === null) return this.present(this.told);
    if (!this.queue.get(index)) return;
    const timer = this.deps.setTimer(() => {
      this.expected = null;
      if (this.told) this.present(this.told);
    }, TRUST_MS);
    this.expected = { index, rev: this.state.queueRev, timer };
    this.present(this.ahead(this.state));
  }

  private forget() {
    if (this.expected) this.deps.clearTimer(this.expected.timer);
    this.expected = null;
  }

  private ahead(state: RemoteState): RemoteState {
    const index = this.expected?.index ?? 0;
    const row = this.queue.get(index);
    if (!row) return state;
    const shown = this.state?.currentIndex === index && this.state.current?.trackId === row.track_id;
    return {
      ...state,
      playing: true,
      currentIndex: index,
      current: {
        trackId: row.track_id,
        title: row.title,
        artist: row.artist,
        album: row.album,
        cover: row.cover ?? null,
        durationSecs: row.duration_secs,
      },
      positionMs: shown ? this.positionAt() : 0,
      durationMs: row.duration_secs * 1000,
      stream: null,
    };
  }

  applyPosition(position: { positionMs: number; durationMs: number }) {
    if (this.told) this.told = { ...this.told, ...position };
    // Still the track before the expected one.
    if (!this.state || this.expected) return;
    this.state.positionMs = position.positionMs;
    this.state.durationMs = position.durationMs;
    this.anchor = { positionMs: position.positionMs, at: this.deps.now() };
  }

  /// Seek locally at once; the PC confirms with the next position event.
  noteSeek(positionMs: number) {
    if (!this.state) return;
    this.state.positionMs = positionMs;
    this.anchor = { positionMs, at: this.deps.now() };
  }

  /// Show a new volume at once; the PC confirms with the next state event.
  noteVolume(volume: number) {
    if (this.state) this.state.volume = volume;
  }

  /// The position now, interpolated between 1 Hz position events.
  positionAt(nowMs = this.deps.now()): number {
    const state = this.state;
    if (!state) return 0;
    if (!state.playing || state.buffering) return state.positionMs;
    const position = this.anchor.positionMs + Math.max(0, nowMs - this.anchor.at);
    return state.durationMs > 0 ? Math.min(state.durationMs, position) : position;
  }

  /// What the sleep timer has left, or null without a time.
  sleepLeftAt(nowMs = this.deps.now()): number | null {
    const left = this.state?.sleep?.leftMs ?? null;
    return left === null ? null : Math.max(0, left - Math.max(0, nowMs - this.sleepSaidAt));
  }

  queueItem(index: number): QueueItem | undefined {
    void this.queueVersion;
    return this.queue.get(index);
  }

  /// Fetch the queue pages covering rows `[from, to)` that are not cached.
  async ensureQueue(from: number, to: number) {
    const pages = this.queue.missing(from, to).filter((page) => !this.loading.has(page));
    await Promise.all(pages.map((page) => this.loadPage(page)));
  }

  private async loadPage(page: number) {
    this.loading.add(page);
    try {
      const result = await this.deps.call<RemoteQueuePage>("get_queue_page", {
        offset: page * QUEUE_PAGE,
        limit: QUEUE_PAGE,
      });
      if (result.queueRev !== this.queue.rev) {
        // The queue moved while the page was in flight: resync and let the
        // view ask again.
        this.queue.sync(result.queueRev, result.total);
        this.queueVersion += 1;
        return;
      }
      if (this.queue.set(page, result.items, result.queueRev)) this.queueVersion += 1;
    } catch {
      // A failed page stays missing; scrolling asks again.
    } finally {
      this.loading.delete(page);
    }
  }
}
