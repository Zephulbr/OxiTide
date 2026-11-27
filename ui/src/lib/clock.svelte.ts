import { api, type SystemClock } from "./api";

/// Clock times follow the operating system's 12- or 24-hour choice (M6 T50), not the app
/// language's default. The language still words them: the separators and the AM/PM text.
/// Every format that shows a time of day goes through `clockOptions` or `formatStamp`;
/// a format of a date alone does not.
export interface SystemClockStore {
  /// The choice, or `null` before the first answer and when the OS cannot say: times
  /// then use the language's default.
  readonly choice: SystemClock | null;
  /// Reads the setting, and again each time the window gains focus (it may have been
  /// changed meanwhile). Idempotent; nothing polls.
  start(): void;
}

export interface SystemClockDeps {
  load(): Promise<SystemClock | null>;
  onFocus(run: () => void): void;
}

const defaultDeps: SystemClockDeps = {
  load: async () => api.systemClock(),
  onFocus: (run) => window.addEventListener("focus", run),
};

export function createSystemClock(deps: SystemClockDeps = defaultDeps): SystemClockStore {
  let choice = $state<SystemClock | null>(null);
  let started = false;
  /// Reads overlap when the focus comes back quickly: only the latest one's answer counts.
  let reads = 0;
  async function read() {
    const mine = ++reads;
    try {
      const answer = await deps.load();
      if (mine === reads) choice = answer;
    } catch {
      // No answer (no desktop runtime): the last one stands.
    }
  }
  return {
    get choice() {
      return choice;
    },
    start() {
      if (started) return;
      started = true;
      deps.onFocus(() => void read());
      void read();
    },
  };
}

/// The app's one clock setting. Nothing reads the backend before `start()`.
export const systemClock: SystemClockStore = createSystemClock();

/// The options of a time of day shown on its own ("14:32", "2:32 PM").
export const TIME_OF_DAY: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit" };

/// `options`, for a format that shows a time of day, with the system's clock. 12 hours is
/// asked as `hour12`, so a language keeps its own 12-hour style. Not for `dateStyle`
/// formats, whose date some languages then write differently: `formatStamp` is for those.
export function clockOptions(
  options: Intl.DateTimeFormatOptions,
  choice: SystemClock | null = systemClock.choice,
): Intl.DateTimeFormatOptions {
  if (choice === "h24") return { ...options, hourCycle: "h23" };
  if (choice === "h12") return { ...options, hour12: true };
  return options;
}

const TIME_PARTS: readonly Intl.DateTimeFormatPartTypes[] = ["hour", "minute", "dayPeriod"];

/// A date with its time of day ("Oct 1, 2026, 2:32 PM"). The date and what joins it to the
/// time are the language's. When the system's clock is not the language's, only the time is
/// replaced: asking the whole format for another clock rewrites the date in some languages
/// (Chinese) and pads the hour in others.
export function formatStamp(locale: string, date: Date, choice: SystemClock | null = systemClock.choice): string {
  const stamp = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" });
  if (choice === null) return stamp.format(date);
  // Already the asked clock: the language's own style stands.
  if (stamp.resolvedOptions().hour12 === (choice === "h12")) return stamp.format(date);
  const parts = stamp.formatToParts(date);
  const isTime = parts.map((part) => TIME_PARTS.includes(part.type));
  const first = isTime.indexOf(true);
  if (first < 0) return stamp.format(date);
  const last = isTime.lastIndexOf(true);
  const text = (slice: Intl.DateTimeFormatPart[]) => slice.map((part) => part.value).join("");
  const time = new Intl.DateTimeFormat(locale, clockOptions(TIME_OF_DAY, choice)).format(date);
  return text(parts.slice(0, first)) + time + text(parts.slice(last + 1));
}
