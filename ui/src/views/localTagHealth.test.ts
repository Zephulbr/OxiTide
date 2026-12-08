// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { LocalTags, SourceInfo, SourceState, TagHealth } from "../lib/api";
import { t } from "../lib/i18n.svelte";
import type { Nav } from "../lib/nav.svelte";
import type { TrackRef } from "../lib/refs";
import { sources } from "../lib/sources.svelte";
import { tagEditor } from "../lib/tagEditor.svelte";
import { tagHealth } from "../lib/tagHealth.svelte";
import { FIXES, issue, report } from "../lib/tagHealthFixtures";
import type { Toasts } from "../lib/toasts.svelte";

const mocks = vi.hoisted(() => ({
  api: {
    localTagHealth: vi.fn(),
    localTagHealthIgnore: vi.fn(),
    localTagHealthUnignore: vi.fn(),
    localTagsRead: vi.fn(),
    localTagsWrite: vi.fn(),
    localTagsRestore: vi.fn(),
  },
  listen: vi.fn(),
  reach: { current: null as null | { onEnd: () => void; key: unknown } },
}));

vi.mock("../lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../lib/api")>()),
  api: mocks.api,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
// The list grows when its end scrolls into view; jsdom has no IntersectionObserver, so the
// test calls `onEnd` itself.
vi.mock("../lib/endReached", () => ({
  endReached: (_node: HTMLElement, options: { onEnd: () => void; key: unknown }) => {
    mocks.reach.current = options;
    return {
      update(next: { onEnd: () => void; key: unknown }) {
        mocks.reach.current = next;
      },
      destroy() {
        mocks.reach.current = null;
      },
    };
  },
}));

import LocalTagHealth from "./LocalTagHealth.svelte";

let changed: (() => void) | null = null;

function local(state: SourceState): SourceInfo {
  return {
    key: "local",
    kind: "local",
    name: "Local",
    state,
    activity: { kind: "none" },
    caps: { search: true, library: true, favorites: true, lyrics: false, artwork: true, tag_editing: false },
  };
}

const named = (ref: TrackRef, title: string): LocalTags => ({
  ref,
  file_name: `${ref.slice(6)}.flac`,
  format: "flac",
  editable: true,
  reason: null,
  error: null,
  tags: { title } as LocalTags["tags"],
  cover: null,
});

function setup(answer: TagHealth, state: SourceState = "ready") {
  // The report first: a change of Local's state makes the store read it.
  mocks.api.localTagHealth.mockResolvedValue(answer);
  sources.apply([local(state)]);
  const nav = { goto: vi.fn() } as unknown as Nav & { goto: ReturnType<typeof vi.fn> };
  const toasts = { show: vi.fn() } as unknown as Toasts & { show: ReturnType<typeof vi.fn> };
  tagHealth.start();
  render(LocalTagHealth, { nav, toasts });
  return { nav, toasts };
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listen.mockImplementation(async (_event: string, handler: () => void) => {
    changed = handler;
    return () => {};
  });
  mocks.api.localTagsRead.mockImplementation(async (refs: TrackRef[]) =>
    refs.map((ref) => named(ref, `Title of ${ref.slice(6)}`)),
  );
  mocks.api.localTagHealthIgnore.mockResolvedValue(undefined);
  mocks.api.localTagHealthUnignore.mockResolvedValue(undefined);
  vi.spyOn(tagEditor, "open").mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  sources.apply([]);
});

const rowOf = (label: string) => screen.getByText(label).closest(".row") as HTMLElement;

describe("the tag health page", () => {
  it("groups the issues by kind, each heading with its count and explanation", async () => {
    setup(
      report({
        issues: [
          issue("missing_title", "Group one"),
          issue("missing_title", "Group two"),
          issue("inconsistent_year", "Help Album", { fix: FIXES.year() }),
        ],
      }),
    );
    expect(await screen.findByText("Help Album")).toBeTruthy();
    const headings = screen.getAllByRole("heading", { level: 3 });
    expect(headings.map((heading) => heading.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      `${t("tagHealth.kind.missingTitle")} 2`,
      `${t("tagHealth.kind.inconsistentYear")} 1`,
    ]);
    expect(screen.getByText(t("tagHealth.help.missingTitle"))).toBeTruthy();
    expect(screen.getByText(t("tagHealth.help.inconsistentYear"))).toBeTruthy();
    expect(screen.getByText(t("tagHealth.summary", { count: 3, tracks: 120 }))).toBeTruthy();
    expect(within(rowOf("Group one")).getByText(t("tagHealth.fileCount", { count: 2 }))).toBeTruthy();
  });

  it("folds a kind shut and open again", async () => {
    setup(report({ issues: [issue("missing_title", "Foldable")] }));
    await screen.findByText("Foldable");
    await fireEvent.click(screen.getByRole("button", { name: new RegExp(t("tagHealth.kind.missingTitle")) }));
    expect(screen.queryByText("Foldable")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: new RegExp(t("tagHealth.kind.missingTitle")) }));
    expect(screen.getByText("Foldable")).toBeTruthy();
  });

  it("expands a row to its values with their counts, and to its files by title", async () => {
    setup(
      report({
        issues: [
          issue("inconsistent_year", "Expandable", {
            files: ["local:a", "local:b", "local:c"],
            values: [
              { value: "1969", count: 2, files: ["local:a", "local:b"] },
              { value: null, count: 1, files: ["local:c"] },
            ],
          }),
        ],
      }),
    );
    await fireEvent.click(await screen.findByRole("button", { name: /Expandable/ }));
    expect(await screen.findByText("Title of a")).toBeTruthy();
    expect(screen.getByText("Title of c")).toBeTruthy();
    expect(screen.getByText("1969")).toBeTruthy();
    expect(screen.getByText(t("tagHealth.value.notSet"))).toBeTruthy();
    expect(mocks.api.localTagsRead).toHaveBeenCalledWith(["local:a", "local:b", "local:c"]);
  });

  it("keeps a row open across the refresh the backend's event brings", async () => {
    setup(report({ issues: [issue("inconsistent_year", "Persisting")] }));
    await fireEvent.click(await screen.findByRole("button", { name: /Persisting/ }));
    await screen.findByText("Title of Persisting-1");
    mocks.api.localTagHealth.mockResolvedValue(
      report({ issues: [issue("inconsistent_year", "Persisting"), issue("missing_title", "Another")] }),
    );
    changed?.();
    await screen.findByText("Another");
    expect(screen.getByText("Title of Persisting-1")).toBeTruthy();
  });

  it("opens the editor on the issue's files with the fix's change prefilled", async () => {
    setup(
      report({
        issues: [
          issue("inconsistent_year", "Fixable Year", { fix: FIXES.year(), files: ["local:a", "local:b"] }),
          issue("duplicate_track_number", "Revolver", { fix: FIXES.numbering(), files: ["local:c"] }),
          issue("missing_title", "Untitled one", { files: ["local:d"] }),
        ],
      }),
    );
    await screen.findByText("Fixable Year");
    const fixButton = (label: string) => within(rowOf(label)).getByRole("button", { name: t("tagHealth.action.editTags") });

    await fireEvent.click(fixButton("Fixable Year"));
    expect(tagEditor.open).toHaveBeenLastCalledWith(["local:a", "local:b"], { prefill: { year: { set: "1969" } } });
    // Each file has its own number: nothing single to prefill.
    await fireEvent.click(fixButton("Revolver"));
    expect(tagEditor.open).toHaveBeenLastCalledWith(["local:c"], { prefill: undefined });
    // No fix at all: the editor opens on the files as they are.
    await fireEvent.click(fixButton("Untitled one"));
    expect(tagEditor.open).toHaveBeenLastCalledWith(["local:d"], { prefill: undefined });
  });

  it("offers the one-click fix, worded as its change, only where there is one", async () => {
    setup(
      report({
        issues: [issue("inconsistent_year", "Offers it", { fix: FIXES.year() }), issue("missing_title", "Offers none")],
      }),
    );
    await screen.findByText("Offers it");
    const setYear = t("tagHealth.fixTo.year", { value: "1969" });
    const button = within(rowOf("Offers it")).getByRole("button", { name: setYear });
    // The whole change is the tooltip too, for a value cut by the ellipsis.
    expect(button.getAttribute("title")).toBe(setYear);
    expect(within(rowOf("Offers none")).queryByRole("button", { name: /^Set |Fix now/ })).toBeNull();
  });

  it("shows the exact change and its files before writing, then writes the fix's edits unchanged", async () => {
    const entry = issue("inconsistent_year", "Dialog Year", { fix: FIXES.year() });
    mocks.api.localTagsWrite.mockResolvedValue({
      job: "j",
      saved: ["local:a", "local:b"],
      failed: [],
      favorites_moved: [],
      album_moves: [],
    });
    setup(report({ issues: [entry] }));
    await screen.findByText("Dialog Year");
    await fireEvent.click(
      within(rowOf("Dialog Year")).getByRole("button", { name: t("tagHealth.fixTo.year", { value: "1969" }) }),
    );
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.fix.title") });
    expect(within(dialog).getByText(t("tagEditor.field.year"))).toBeTruthy();
    expect(within(dialog).getByText("1969")).toBeTruthy();
    expect(await within(dialog).findByText("Title of a")).toBeTruthy();
    expect(mocks.api.localTagsWrite).not.toHaveBeenCalled();

    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.fix.apply") }));
    await waitFor(() => expect(mocks.api.localTagsWrite).toHaveBeenCalledTimes(1));
    expect(mocks.api.localTagsWrite.mock.calls[0][1]).toBe(entry.fix?.edits);
    expect(await within(dialog).findByText(t("tagEditor.report.allSaved", { count: 2 }))).toBeTruthy();
  });

  it("ignores an issue by its subject and kind, and brings it back with Undo", async () => {
    const entry = issue("missing_title", "Ignorable", { subject: "folder:1f" });
    const old = issue("inconsistent_year", "Old news", { subject: "local:album-old" });
    setup(report({ issues: [entry], ignored: [old] }));
    await screen.findByText("Ignorable");
    await fireEvent.click(within(rowOf("Ignorable")).getByRole("button", { name: t("tagHealth.action.ignore") }));
    expect(mocks.api.localTagHealthIgnore).toHaveBeenCalledWith("folder:1f", "missing_title");

    // The Ignored section is collapsed until opened.
    expect(screen.queryByText("Old news")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: new RegExp(t("tagHealth.ignored.heading", { count: 1 }).replace(/[()]/g, "\\$&")) }));
    expect(screen.getByText("Old news")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("common.undo") }));
    expect(mocks.api.localTagHealthUnignore).toHaveBeenCalledWith("local:album-old", "inconsistent_year");
  });

  it("says so in a toast when an ignore fails", async () => {
    mocks.api.localTagHealthIgnore.mockRejectedValue("library is busy");
    const { toasts } = setup(report({ issues: [issue("missing_title", "Ignorable too")] }));
    await screen.findByText("Ignorable too");
    await fireEvent.click(within(rowOf("Ignorable too")).getByRole("button", { name: t("tagHealth.action.ignore") }));
    await waitFor(() => expect(toasts.show).toHaveBeenCalledWith("library is busy", { severity: "error" }));
  });

  it("renders a window of a long list and grows it as the end scrolls into view", async () => {
    const many = Array.from({ length: 250 }, (_, index) =>
      issue("missing_title", `Folder ${String(index).padStart(3, "0")}`, { subject: `folder:${index}` }),
    );
    setup(report({ issues: many }));
    await screen.findByText("Folder 000");
    // The head takes one of the 100 slots.
    expect(document.querySelectorAll(".row")).toHaveLength(99);
    expect(screen.queryByText("Folder 150")).toBeNull();
    mocks.reach.current?.onEnd();
    await waitFor(() => expect(document.querySelectorAll(".row")).toHaveLength(199));
    mocks.reach.current?.onEnd();
    await waitFor(() => expect(document.querySelectorAll(".row")).toHaveLength(250));
    expect(mocks.reach.current).toBeNull();
  });
});

describe("the tag health page's other states", () => {
  it("invites setting Local up while it has no folders", async () => {
    const { nav } = setup(report({ issues: [], computed_at: 0 }), "needs_setup");
    expect(await screen.findByText(t("tagHealth.empty.off"))).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("nav.local.setUp") }));
    expect(nav.goto).toHaveBeenCalledWith({ name: "settings" });
  });

  it("says the library has not been checked while no pass has finished", async () => {
    setup(report({ issues: [], computed_at: 0 }));
    expect(await screen.findByText(t("tagHealth.empty.notChecked"))).toBeTruthy();
  });

  it("says the tags look good when nothing is wrong, and still lists what was ignored", async () => {
    setup(report({ issues: [], ignored: [issue("missing_title", "Parked")] }));
    expect(await screen.findByText(t("tagHealth.empty.clean"))).toBeTruthy();
    expect(screen.getByText(t("tagHealth.empty.cleanDetail", { tracks: 120 }))).toBeTruthy();
    expect(screen.getByRole("button", { name: new RegExp(t("tagHealth.ignored.heading", { count: 1 }).replace(/[()]/g, "\\$&")) })).toBeTruthy();
  });

  it("shows a failed load with Retry, and the report once it works", async () => {
    // Everything the store held is from earlier tests: a read that fails right now keeps the
    // last report on show, so the page names the failure above it and offers Retry.
    const found = report({ issues: [issue("missing_title", "Kept on show")] });
    setup(found);
    await screen.findByText("Kept on show");
    mocks.api.localTagHealth.mockRejectedValueOnce(new Error("the library is still opening"));
    await tagHealth.refresh();
    expect(await screen.findByText(/still opening/)).toBeTruthy();
    expect(screen.getByText("Kept on show")).toBeTruthy();
    mocks.api.localTagHealth.mockResolvedValue(found);
    await fireEvent.click(screen.getByRole("button", { name: t("common.retry") }));
    await waitFor(() => expect(screen.queryByText(/still opening/)).toBeNull());
  });
});
