import type { SleepTimerDto } from "../lib/api";
import type { SheetItem } from "./actions.svelte";
import type { Remote } from "./context";
import { t } from "./i18n.svelte";
import { clock, REMOTE_FADE_MS } from "./nowPlaying";

const MINUTES = [15, 30, 45, 60];
const OFF: SleepTimerDto = { mode: "off", minutes: null, leftMs: null };

/// The sleep timer (RM2-D28). There is one, in the PC; this shows it and sets it.
export class Sleep {
  private nowMs = $state(Date.now());

  private readonly timer = $derived.by(() => this.remote.store.state?.sleep ?? OFF);
  readonly on = $derived.by(() => this.timer.mode !== "off");
  /// What is left, as "14:32"; empty without a time.
  readonly left = $derived.by(() => {
    const ms = this.remote.store.sleepLeftAt(this.nowMs);
    // The second that has begun counts, so that 15 minutes begin with 15:00.
    return this.timer.mode === "duration" && ms !== null ? clock(ms + 999) : "";
  });
  /// The same in words.
  readonly says = $derived.by(() =>
    this.timer.mode === "endOfTrack" ? t("sleep.leftTrack") : this.left ? t("sleep.left", { time: this.left }) : "",
  );

  constructor(private readonly remote: Pick<Remote, "api" | "actions" | "store">) {}

  /// Counts down while somebody can see it. For an effect.
  follow(seen: boolean): (() => void) | undefined {
    if (!seen || this.timer.mode !== "duration") return;
    const beat = setInterval(() => (this.nowMs = Date.now()), 500);
    return () => clearInterval(beat);
  }

  private get items(): SheetItem[] {
    const { mode, minutes } = this.timer;
    const { api, store } = this.remote;
    return [
      ...MINUTES.map((count) => ({
        label: t("sleep.minutes", { minutes: count }),
        chosen: mode === "duration" && minutes === count,
        run: () => this.set({ minutes: count }),
      })),
      { label: t("sleep.endOfTrack"), chosen: mode === "endOfTrack", run: () => this.set({ endOfTrack: true }) },
      {
        label: t("sleep.fadeNow"),
        disabled: store.state?.playing !== true,
        run: () => this.send(api.fadeAndPause(REMOTE_FADE_MS)),
      },
      ...(this.on ? [{ label: t("sleep.off"), run: () => this.set({}) }] : []),
    ];
  }

  open() {
    const [says, items] = [() => this.says, () => this.items];
    this.remote.actions.sheet = {
      title: t("sleep.title"),
      get subtitle() {
        return says();
      },
      get items() {
        return items();
      },
    };
  }

  private set(request: { minutes?: number; endOfTrack?: boolean }) {
    return this.send(this.remote.api.setSleepTimer(request));
  }

  private async send(task: Promise<unknown>) {
    try {
      await task;
    } catch (e) {
      this.remote.actions.fail(e);
    }
  }
}
