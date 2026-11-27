import { afterEach, describe, expect, it, vi } from "vitest";
import type { SystemClock } from "./api";
import { clockOptions, createSystemClock, formatStamp, systemClock, TIME_OF_DAY } from "./clock.svelte";
import { hourLabel, hourTicks } from "./historyChart";
import { clockTime } from "./historyTime";
import { LANGUAGES } from "./languages";

/// `Intl` puts narrow and no-break spaces before "PM"; the tests read them as spaces.
const plain = (text: string) => text.replace(/\s/g, " ");
const at = (hour: number) => new Date(2001, 0, 1, hour);
const time = (locale: string, hour: number, choice: SystemClock | null) =>
  plain(new Intl.DateTimeFormat(locale, clockOptions(TIME_OF_DAY, choice)).format(at(hour)));
const stamp = (locale: string, hour: number, choice: SystemClock | null) =>
  plain(formatStamp(locale, at(hour), choice));

afterEach(() => vi.restoreAllMocks());

describe("a time of day on the system's clock", () => {
  it("writes a 24-hour clock in a 12-hour language, midnight as 00", () => {
    expect(time("en", 16, "h24")).toBe("16:00");
    expect(time("en", 0, "h24")).toBe("00:00");
    expect(clockOptions(TIME_OF_DAY, "h24")).toEqual({ hour: "numeric", minute: "2-digit", hourCycle: "h23" });
  });

  it("writes a 12-hour clock in a 24-hour language, with the language's words", () => {
    expect(time("en-GB", 16, "h12")).toBe("4:00 pm");
    expect(time("en-GB", 0, "h12")).toBe("12:00 am");
  });

  it("leaves a language its own 12-hour style", () => {
    // Asked as `hour12`, never as a cycle: Japanese may count its hours from 0.
    const options = clockOptions(TIME_OF_DAY, "h12");
    expect(options).toEqual({ hour: "numeric", minute: "2-digit", hour12: true });
    expect(time("ja", 16, "h12")).toBe(
      plain(new Intl.DateTimeFormat("ja", { ...TIME_OF_DAY, hour12: true }).format(at(16))),
    );
    expect(time("ja", 16, "h12")).toContain("午後");
    expect(time("ja", 16, "h24")).toBe("16:00");
  });

  it("is the language's default while the system's is not known", () => {
    expect(clockOptions(TIME_OF_DAY, null)).toBe(TIME_OF_DAY);
    expect(time("en", 16, null)).toBe("4:00 PM");
    expect(time("de", 16, null)).toBe("16:00");
  });
});

describe("a date with its time", () => {
  it("changes only the time", () => {
    expect(stamp("en", 16, "h24")).toBe("Jan 1, 2001, 16:00");
    expect(stamp("en", 0, "h24")).toBe("Jan 1, 2001, 00:00");
    expect(stamp("en-GB", 16, "h12")).toBe("1 Jan 2001, 4:00 pm");
    // The formats that, asked for the other clock whole, would write the date in digits.
    expect(stamp("zh-Hans", 16, "h12")).toBe("2001年1月1日 下午4:00");
    expect(stamp("zh-Hant", 16, "h24")).toBe("2001年1月1日 16:00");
  });

  it("is the language's own while the clocks agree, and while the system's is not known", () => {
    for (const [locale, choice] of [
      ["en", "h12"],
      ["de", "h24"],
      ["zh-Hant", "h12"],
      ["en", null],
      ["ko", null],
    ] as const) {
      const own = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(at(16));
      expect(stamp(locale, 16, choice), `${locale} ${choice}`).toBe(plain(own));
    }
  });

  it("keeps every shipped language's date and takes the asked clock", () => {
    for (const { code } of LANGUAGES) {
      const own = new Intl.DateTimeFormat(code, { dateStyle: "medium", timeStyle: "short" }).formatToParts(at(16));
      const first = own.findIndex((part) => part.type === "hour" || part.type === "dayPeriod");
      const date = plain(
        own
          .slice(0, first)
          .map((part) => part.value)
          .join(""),
      );
      const twenty = stamp(code, 16, "h24");
      const twelve = stamp(code, 16, "h12");
      expect(twenty.startsWith(date), `${code}: ${twenty}`).toBe(true);
      expect(twelve.startsWith(date), `${code}: ${twelve}`).toBe(true);
      expect(twenty.slice(date.length), code).toContain("16");
      expect(twelve.slice(date.length), code).not.toContain("16");
      expect(twelve.slice(date.length), code).toContain("4");
    }
  });
});

describe("History's clock times", () => {
  const choose = (choice: SystemClock | null) => vi.spyOn(systemClock, "choice", "get").mockReturnValue(choice);
  const played = at(16).getTime() / 1000;

  it("writes a play's time on the system's clock", () => {
    expect(plain(clockTime(played))).toBe("4:00 PM");
    choose("h24");
    expect(clockTime(played)).toBe("16:00");
    choose("h12");
    expect(plain(clockTime(played))).toBe("4:00 PM");
  });

  it("writes the peak hour and the chart's marks on it, and keeps 24 hours while it is not known", () => {
    expect([hourLabel(0), hourLabel(16)]).toEqual(["00:00", "16:00"]);
    expect(hourTicks()).toEqual(["00", "06", "12", "18", "24"]);
    choose("h24");
    expect([hourLabel(0), hourLabel(16)]).toEqual(["00:00", "16:00"]);
    expect(hourTicks()).toEqual(["00", "06", "12", "18", "24"]);
    choose("h12");
    expect([plain(hourLabel(0)), plain(hourLabel(16))]).toEqual(["12:00 AM", "4:00 PM"]);
    expect(hourTicks().map(plain)).toEqual(["12 AM", "6 AM", "12 PM", "6 PM", "12 AM"]);
  });
});

describe("the system clock's reads", () => {
  function deps() {
    const answers: Array<{ resolve(value: SystemClock | null): void; reject(error: unknown): void }> = [];
    const focus: Array<() => void> = [];
    return {
      answers,
      focus,
      load: vi.fn(
        () => new Promise<SystemClock | null>((resolve, reject) => answers.push({ resolve, reject })),
      ),
      onFocus: vi.fn((run: () => void) => void focus.push(run)),
    };
  }
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

  it("reads nothing before start, then once, and again on each focus", async () => {
    const d = deps();
    const clock = createSystemClock(d);
    expect(d.load).not.toHaveBeenCalled();
    clock.start();
    clock.start();
    expect(d.load).toHaveBeenCalledTimes(1);
    expect(d.focus).toHaveLength(1);
    expect(clock.choice).toBeNull();
    d.answers[0].resolve("h24");
    await settle();
    expect(clock.choice).toBe("h24");

    d.focus[0]();
    expect(d.load).toHaveBeenCalledTimes(2);
    d.answers[1].resolve("h12");
    await settle();
    expect(clock.choice).toBe("h12");
    // The OS can no longer say: the language's default again.
    d.focus[0]();
    d.answers[2].resolve(null);
    await settle();
    expect(clock.choice).toBeNull();
  });

  it("does not poll", async () => {
    vi.useFakeTimers();
    try {
      const d = deps();
      createSystemClock(d).start();
      await vi.advanceTimersByTimeAsync(3_600_000);
      expect(d.load).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps the latest read's answer, and the last one when a read fails", async () => {
    const d = deps();
    const clock = createSystemClock(d);
    clock.start();
    d.focus[0]();
    d.answers[1].resolve("h24");
    d.answers[0].resolve("h12");
    await settle();
    expect(clock.choice).toBe("h24");
    d.focus[0]();
    d.answers[2].reject(new Error("no runtime"));
    await settle();
    expect(clock.choice).toBe("h24");
  });
});
