import type { Remote } from "./context";
import { clamp } from "./dock";
import { t } from "./i18n.svelte";

/// While a finger turns, the PC hears of it this often, and once more at the end.
const EVERY_MS = 120;

/// The PC's volume as the player shows it (RM2-D18). It keeps out of sight: `line` is the thin line round the cover,
/// and `keys` are −, + and mute with it.
export class Volume {
  line = $state(false);
  keys = $state(false);
  /// What was set here and the PC has not confirmed.
  private own = $state<number | null>(null);
  private sent = 0;
  private before = 0.5;
  private hiding: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly remote: Pick<Remote, "store" | "api" | "actions">) {}

  /// Exclusive output on the PC plays at 100 %, and the level is set on its DAC.
  get fixed(): boolean {
    return this.remote.store.state?.volumeFixed ?? false;
  }

  get level(): number {
    return this.fixed ? 1 : (this.own ?? this.remote.store.state?.volume ?? 1);
  }

  get percent(): number {
    return Math.round(this.level * 100);
  }

  /// `ms` 0: until `hide`.
  show(ms = 0, keys = false) {
    this.stay();
    this.line = true;
    this.keys = keys;
    if (ms) this.hiding = setTimeout(() => this.hide(), ms);
  }

  hide() {
    this.stay();
    this.line = false;
    this.keys = false;
  }

  /// `final` ends a turn, or is a press of its own.
  set(value: number, final = true) {
    if (this.fixed) return this.sayFixed();
    const { store, api, actions } = this.remote;
    const level = Math.round(clamp(value) * 100) / 100;
    this.own = level;
    store.noteVolume(level);
    const now = Date.now();
    if (!final && now - this.sent <= EVERY_MS) return;
    this.sent = now;
    void api
      .setVolume(level)
      .catch((e) => actions.fail(e))
      .finally(() => {
        if (final) this.own = null;
      });
  }

  /// Off, and back to where it was.
  mute() {
    if (this.level > 0) {
      this.before = this.level;
      this.set(0);
    } else this.set(this.before);
  }

  sayFixed() {
    this.remote.actions.notify(t("volume.fixed"));
  }

  private stay() {
    if (this.hiding) clearTimeout(this.hiding);
    this.hiding = null;
  }
}
