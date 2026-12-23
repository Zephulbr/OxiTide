import { describe, expect, it, vi } from "vitest";
import type { IndexedTags } from "./api";
import { createFileNames, nameOf } from "./fileNames.svelte";
import type { TrackRef } from "./refs";
import { indexed } from "./tagHealthFixtures";

const file = (ref: TrackRef, title: string | null) => indexed(ref, { title });

describe("nameOf", () => {
  it("prefers the title, then the file name", () => {
    expect(nameOf(file("local:a", "A song"))).toBe("A song");
    expect(nameOf(file("local:a", "  "))).toBe("a.flac");
    expect(nameOf(file("local:a", null))).toBe("a.flac");
  });
});

describe("the file names cache", () => {
  it("reads each file once, and only the ones not read yet", async () => {
    const read = vi.fn(async (refs: TrackRef[]) => refs.map((ref) => file(ref, `T ${ref}`)));
    const names = createFileNames(read);
    await names.load(["local:a", "local:b"]);
    await names.load(["local:b", "local:c"]);
    expect(read.mock.calls.map((call) => call[0])).toEqual([["local:a", "local:b"], ["local:c"]]);
    expect(names.names["local:c"]).toBe("T local:c");
  });

  it("does not ask for a file whose read is still in flight", async () => {
    const answers: ((files: IndexedTags[]) => void)[] = [];
    const read = vi.fn((_refs: TrackRef[]) => new Promise<IndexedTags[]>((resolve) => answers.push(resolve)));
    const names = createFileNames(read);
    const first = names.load(["local:a"]);
    const second = names.load(["local:a", "local:b"]);
    expect(read).toHaveBeenCalledTimes(2);
    expect(read.mock.calls[1][0]).toEqual(["local:b"]);
    answers[0]([file("local:a", "A")]);
    answers[1]([file("local:b", "B")]);
    await Promise.all([first, second]);
    expect(names.names).toEqual({ "local:a": "A", "local:b": "B" });
  });

  it("marks a file that cannot be read as unnamed rather than asking again", async () => {
    const read = vi.fn(async () => {
      throw new Error("drive away");
    });
    const names = createFileNames(read);
    await names.load(["local:a"]);
    expect(names.names["local:a"]).toBeNull();
    await names.load(["local:a"]);
    expect(read).toHaveBeenCalledTimes(1);
  });

  it("forgets everything on clear, and drops a read that was in flight", async () => {
    let finish: (files: IndexedTags[]) => void = () => {};
    const read = vi.fn(() => new Promise<IndexedTags[]>((resolve) => (finish = resolve)));
    const names = createFileNames(read);
    const loading = names.load(["local:a"]);
    names.clear();
    finish([file("local:a", "Stale")]);
    await loading;
    expect(names.names).toEqual({});
  });
});
