import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createThrottledRead } from "./throttledRead";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

/// A reader whose reads end when the test says so.
function manualReader() {
  const ends: (() => void)[] = [];
  const read = vi.fn(() => new Promise<void>((resolve) => ends.push(resolve)));
  const end = async () => {
    ends.shift()?.();
    await vi.advanceTimersByTimeAsync(0);
  };
  return { read, end };
}

describe("createThrottledRead", () => {
  it("reads at once the first time, then at most once per interval, keeping the last request", async () => {
    const read = vi.fn(async () => {});
    const reads = createThrottledRead(read, 5000);
    reads.request();
    expect(read).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1000);
    reads.request();
    reads.request();
    await vi.advanceTimersByTimeAsync(3999);
    expect(read).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(read).toHaveBeenCalledTimes(2);
    // Nothing was asked since: no polling.
    await vi.advanceTimersByTimeAsync(60_000);
    expect(read).toHaveBeenCalledTimes(2);
    reads.request();
    expect(read).toHaveBeenCalledTimes(3);
  });

  it("holds one read in flight and runs one more after it, once the interval allows", async () => {
    const { read, end } = manualReader();
    const reads = createThrottledRead(read, 5000);
    reads.request();
    await vi.advanceTimersByTimeAsync(8000);
    reads.request();
    reads.request();
    expect(read).toHaveBeenCalledTimes(1);
    await end();
    // Eight seconds passed since the first started: the one that waited runs straight away.
    expect(read).toHaveBeenCalledTimes(2);
    reads.request();
    await end();
    expect(read).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(5000);
    expect(read).toHaveBeenCalledTimes(3);
  });

  it("lets a `now` request skip the interval but not the read in flight", async () => {
    const { read, end } = manualReader();
    const reads = createThrottledRead(read, 5000);
    reads.request();
    await end();
    reads.request();
    reads.request({ now: true });
    expect(read).toHaveBeenCalledTimes(2);
    reads.request({ now: true });
    reads.request();
    expect(read).toHaveBeenCalledTimes(2);
    await end();
    expect(read).toHaveBeenCalledTimes(3);
    await end();
    // The waiting timer was dropped when the `now` read started.
    await vi.advanceTimersByTimeAsync(10_000);
    expect(read).toHaveBeenCalledTimes(3);
  });

  it("carries on after a failed read, and stops when disposed", async () => {
    const read = vi.fn(async () => Promise.reject(new Error("no")));
    const reads = createThrottledRead(read, 5000);
    reads.request();
    await vi.advanceTimersByTimeAsync(0);
    reads.request();
    await vi.advanceTimersByTimeAsync(5000);
    expect(read).toHaveBeenCalledTimes(2);
    reads.request();
    reads.dispose();
    await vi.advanceTimersByTimeAsync(10_000);
    reads.request({ now: true });
    expect(read).toHaveBeenCalledTimes(2);
  });
});
