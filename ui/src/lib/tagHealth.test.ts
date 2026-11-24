import { describe, expect, it, vi } from "vitest";
import type { SourceState, TagHealth } from "./api";
import { createTagHealth, type TagHealthDeps } from "./tagHealth.svelte";
import { FIXES, issue, report } from "./tagHealthFixtures";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/// A store whose load answers `answers` in turn, and whose event and Local state the test drives.
function rig(answers: (TagHealth | Error)[], initial: SourceState | undefined = "ready") {
  let changed: (() => void) | null = null;
  let sourceChanged: (() => void) | null = null;
  let state = initial;
  const queue = [...answers];
  const deps: TagHealthDeps = {
    load: vi.fn(async () => {
      const next = queue.length > 1 ? queue.shift() : queue[0];
      if (next instanceof Error) throw next;
      return next as TagHealth;
    }),
    listen: vi.fn(async (handler) => {
      changed = handler;
      return () => {};
    }),
    ignore: vi.fn(async () => {}),
    unignore: vi.fn(async () => {}),
    localState: () => state,
    onLocalChange: vi.fn((handler) => {
      sourceChanged = handler;
      return () => {};
    }),
  };
  return {
    deps,
    emit: () => changed?.(),
    setLocal(next: SourceState) {
      state = next;
      sourceChanged?.();
    },
  };
}

describe("the tag health store", () => {
  it("loads once however often it is started, and exposes the report and its count", async () => {
    const found = report({ issues: [issue("missing_title", "A"), issue("inconsistent_year", "B")] });
    const { deps } = rig([found]);
    const store = createTagHealth(deps);
    expect(store.count).toBe(0);
    expect(store.view).toBe("loading");
    store.start();
    store.start();
    await settle();
    expect(deps.load).toHaveBeenCalledTimes(1);
    expect(deps.listen).toHaveBeenCalledTimes(1);
    expect(store.count).toBe(2);
    expect(store.view).toBe("ready");
    expect(store.report).toBe(found);
  });

  it("keeps a fix's edits as they came: the report is held raw, never proxied", async () => {
    const withFix = issue("inconsistent_year", "A", { fix: FIXES.year() });
    const { deps } = rig([report({ issues: [withFix] })]);
    const store = createTagHealth(deps);
    store.start();
    await settle();
    expect(store.report?.issues[0].fix?.edits).toBe(withFix.fix?.edits);
  });

  it("reads again on the backend's event, and coalesces reads that overlap", async () => {
    const { deps, emit } = rig([report({ issues: [issue("missing_title", "A")] }), report({ issues: [] })]);
    const store = createTagHealth(deps);
    store.start();
    await settle();
    expect(store.count).toBe(1);
    emit();
    emit();
    emit();
    await settle();
    await settle();
    expect(store.count).toBe(0);
    // The first read, one for the burst, and one more for the events that came during it.
    expect(vi.mocked(deps.load).mock.calls.length).toBeLessThanOrEqual(3);
  });

  it("counts 0 and reads as off while Local is disabled or has no folders, whatever the report says", async () => {
    const { deps, setLocal } = rig([report({ issues: [issue("missing_title", "A")] })]);
    const store = createTagHealth(deps);
    store.start();
    await settle();
    expect(store.count).toBe(1);
    setLocal("disabled");
    await settle();
    expect(store.count).toBe(0);
    expect(store.view).toBe("off");
    setLocal("needs_setup");
    expect(store.view).toBe("off");
    setLocal("ready");
    await settle();
    expect(store.count).toBe(1);
    expect(store.view).toBe("ready");
  });

  it("reads again when Local changes state, so a removed library does not keep its count", async () => {
    const { deps, setLocal } = rig([report({ issues: [issue("missing_title", "A")] }), report({ issues: [], computed_at: 0 })]);
    const store = createTagHealth(deps);
    store.start();
    await settle();
    setLocal("ready");
    await settle();
    await settle();
    expect(deps.load).toHaveBeenCalledTimes(2);
    expect(store.count).toBe(0);
  });

  it("tells a library that has not been checked yet from one with no issues", async () => {
    const { deps } = rig([report({ issues: [], count: 0, tracks: 0, computed_at: 0 })]);
    const store = createTagHealth(deps);
    store.start();
    await settle();
    expect(store.view).toBe("notChecked");
    const clean = rig([report({ issues: [] })]);
    const other = createTagHealth(clean.deps);
    other.start();
    await settle();
    expect(other.view).toBe("ready");
    expect(other.count).toBe(0);
  });

  it("reports a failed first read, keeps the last good report after a later failure, and recovers on retry", async () => {
    const { deps } = rig([new Error("local library is still opening"), report({ issues: [issue("missing_title", "A")] })]);
    const store = createTagHealth(deps);
    store.start();
    await settle();
    expect(store.view).toBe("error");
    expect(store.error).toContain("still opening");
    await store.refresh();
    expect(store.view).toBe("ready");
    expect(store.error).toBe("");
    expect(store.count).toBe(1);

    const later = rig([report({ issues: [issue("missing_title", "A")] }), new Error("boom")]);
    const second = createTagHealth(later.deps);
    second.start();
    await settle();
    later.emit();
    await settle();
    expect(second.error).toContain("boom");
    expect(second.count).toBe(1);
    expect(second.view).toBe("ready");
  });

  it("ignores and un-ignores by subject and kind, leaving the refresh to the backend's event", async () => {
    const entry = issue("missing_title", "A", { subject: "folder:1f" });
    const { deps } = rig([report({ issues: [entry] })]);
    const store = createTagHealth(deps);
    await store.ignore(entry);
    expect(deps.ignore).toHaveBeenCalledWith("folder:1f", "missing_title");
    await store.unignore(entry);
    expect(deps.unignore).toHaveBeenCalledWith("folder:1f", "missing_title");
    expect(deps.load).not.toHaveBeenCalled();
  });
});
