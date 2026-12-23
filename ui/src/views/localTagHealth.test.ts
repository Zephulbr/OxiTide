// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { LOCAL_TAG_HEALTH_CHANGED_EVENT, type SourceInfo, type SourceState, type TagHealth } from "../lib/api";
import { t } from "../lib/i18n.svelte";
import { menu } from "../lib/menu.svelte";
import type { Nav } from "../lib/nav.svelte";
import type { TrackRef } from "../lib/refs";
import { sources } from "../lib/sources.svelte";
import { tagEditor } from "../lib/tagEditor.svelte";
import { tagHealth } from "../lib/tagHealth.svelte";
import { tagFix } from "../lib/tagFix.svelte";
import { FIXES, edit, fix, indexed, issue, report } from "../lib/tagHealthFixtures";
import { tagJobs } from "../lib/tagJobs.svelte";
import type { Toasts } from "../lib/toasts.svelte";

const mocks = vi.hoisted(() => ({
  api: {
    localTagHealth: vi.fn(),
    localTagHealthIgnore: vi.fn(),
    localTagHealthUnignore: vi.fn(),
    localTagsIndexed: vi.fn(),
    localRescan: vi.fn(),
    localTagsWrite: vi.fn(),
    localTagsPickCover: vi.fn(),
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
  mocks.listen.mockImplementation(async (event: string, handler: () => void) => {
    // The dialog listens for a job's progress too.
    if (event === LOCAL_TAG_HEALTH_CHANGED_EVENT) changed = handler;
    return () => {};
  });
  mocks.api.localTagsIndexed.mockImplementation(async (refs: TrackRef[]) => refs.map((ref) => indexed(ref)));
  mocks.api.localRescan.mockResolvedValue(undefined);
  mocks.api.localTagHealthIgnore.mockResolvedValue(undefined);
  mocks.api.localTagHealthUnignore.mockResolvedValue(undefined);
  vi.spyOn(tagEditor, "open").mockResolvedValue(undefined);
});

afterEach(() => {
  menu.close();
  cleanup();
  // The dialog and the line of jobs are the app's: a test leaves them empty.
  tagFix.close();
  tagJobs.settle(Number.MAX_SAFE_INTEGER);
  vi.restoreAllMocks();
  sources.apply([]);
});

const rowOf = (label: string) => screen.getByText(label).closest(".row") as HTMLElement;

const headOf = (label: string) => within(rowOf(label)).getByRole("button", { expanded: false });

/// Opens a closed row and answers it: its text changes with it, so it is found by its state.
async function openRow(label: string): Promise<HTMLElement> {
  await fireEvent.click(headOf(label));
  return screen.getByRole("button", { expanded: true, name: (_, node) => node.classList.contains("row-main") }).closest(".row") as HTMLElement;
}

/// Runs one entry of a row's menu, by a right click.
async function fromMenu(label: string, item: string) {
  await fireEvent.contextMenu(headOf(label));
  const entry = menu.open?.items.find((candidate) => candidate.label === item);
  expect(entry, `${item} in the menu`).toBeTruthy();
  entry?.run();
  menu.close();
}

const saved = (refs: TrackRef[]) => ({ job: "j", saved: refs, failed: [], favorites_moved: [], album_moves: [] });
const text = (node: Element) => node.textContent?.replace(/\s+/g, " ").trim();
const change = (count: number) => t("tagHealth.bench.apply", { count });

describe("the tag health page", () => {
  it("groups the issues in sections, each heading with its count", async () => {
    setup(
      report({
        issues: [
          issue("missing_title", "Group one"),
          issue("missing_title", "Group two", { artist: "Kansas" }),
          issue("inconsistent_year", "Help Album", { fix: FIXES.year() }),
        ],
      }),
    );
    expect(await screen.findByText("Help Album")).toBeTruthy();
    const headings = screen.getAllByRole("heading", { level: 3 });
    expect(headings.map((heading) => heading.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      `${t("tagHealth.section.differs")} 1`,
      `${t("tagHealth.section.missing")} 2`,
    ]);
    expect(screen.getByText(t("tagHealth.summary", { count: 3, tracks: 120 }))).toBeTruthy();
    // An album's row says who it is by, after what is wrong.
    const kind = t("tagHealth.kind.missingTitle");
    expect(within(rowOf("Group one")).getByText(kind)).toBeTruthy();
    expect(within(rowOf("Group two")).getByText(`${kind} · Kansas`)).toBeTruthy();
  });

  it("folds a section shut and open again", async () => {
    setup(report({ issues: [issue("missing_title", "Foldable")] }));
    await screen.findByText("Foldable");
    const head = () => screen.getByRole("button", { name: new RegExp(`^${t("tagHealth.section.missing")}`) });
    await fireEvent.click(head());
    expect(screen.queryByText("Foldable")).toBeNull();
    await fireEvent.click(head());
    expect(screen.getByText("Foldable")).toBeTruthy();
  });

  it("shows each closed row's change: the old value, the new one and how many files", async () => {
    const values = ["Punk Rock", "Punk-Rock", "punk rock"].map((value, index) => ({ value, count: 9 - index, files: [] }));
    setup(
      report({
        issues: [
          issue("near_duplicate_artist", "Punk", { values, fix: FIXES.genreSpelling() }),
          issue("missing_year", "Undated"),
          issue("not_reliable", "Odd files"),
        ],
      }),
    );
    await screen.findByText("Punk");
    const row = rowOf("Punk");
    expect(within(row).getByText("Punk-Rock", { selector: "del" })).toBeTruthy();
    expect(within(row).getByText("Punk Rock", { selector: "ins" })).toBeTruthy();
    expect(within(row).getByText(t("tagHealth.more", { count: 1 }))).toBeTruthy();
    expect(within(row).getByText(t("tagHealth.fileCount", { count: 2 }))).toBeTruthy();
    // Nothing found and nothing to suggest: the user's to say.
    expect(within(rowOf("Undated")).getByText(t("tagHealth.value.notSet"))).toBeTruthy();
    expect(within(rowOf("Undated")).getByText(t("tagHealth.change.open"))).toBeTruthy();
    expect(rowOf("Odd files").querySelector(".chip")).toBeNull();
  });

  const smash = () =>
    issue("inconsistent_year", "Smash", {
      artist: "The Offspring",
      files: ["local:a", "local:b", "local:c"],
      values: [
        { value: "1994", count: 2, files: ["local:a", "local:c"] },
        { value: "2008", count: 1, files: ["local:b"] },
      ],
      fix: fix("most_common_value", [edit("b", { year: { set: "1994" } })], { value: "1994" }),
    });

  it("opens a row on its picker and the songs that change, and turns with the choice", async () => {
    setup(report({ issues: [smash(), issue("missing_title", "Another")] }));
    await screen.findByText("Smash");
    const row = await openRow("Smash");
    expect(within(row).getByText(t("tagHealth.kind.inconsistentYear"))).toBeTruthy();
    expect(within(row).getByText("Smash · The Offspring")).toBeTruthy();
    const tiles = (await within(row).findAllByRole("radio")).map((tile) => [text(tile), tile.getAttribute("aria-checked")]);
    expect(tiles).toEqual([
      [`1994 ${t("tagHealth.fileCount", { count: 2 })}`, "true"],
      [`2008 ${t("tagHealth.fileCount", { count: 1 })}`, "false"],
      [`${t("tagHealth.bench.other")} ${t("tagHealth.bench.typeIt")}`, "false"],
    ]);
    expect(within(row).getByText("Title of b")).toBeTruthy();
    expect(within(row).queryByText("Title of a")).toBeNull();
    expect(within(row).getByText(t("tagHealth.bench.already", { count: 2, value: "1994" }))).toBeTruthy();
    expect(within(row).getByRole("button", { name: change(1) })).toBeTruthy();

    await fireEvent.click(within(row).getByRole("radio", { name: /2008/ }));
    expect(within(row).queryByText("Title of b")).toBeNull();
    // The cover is the tick: a click leaves a song out, another takes it back in.
    const song = within(row).getByRole("checkbox", { name: /Title of a/ });
    await fireEvent.click(song);
    expect(song.getAttribute("aria-checked")).toBe("false");
    expect(within(song).getByText(t("tagHealth.bench.stays"))).toBeTruthy();
    expect(within(row).getByRole("button", { name: change(1) })).toBeTruthy();

    // One row is open at a time.
    await openRow("Another");
    expect(document.querySelectorAll(".row.open")).toHaveLength(1);
  });

  it("chooses with the arrow keys, which stop at the choice that asks for more", async () => {
    setup(report({ issues: [smash()] }));
    await screen.findByText("Smash");
    const row = await openRow("Smash");
    const [first] = await within(row).findAllByRole("radio");
    await fireEvent.keyDown(first, { key: "ArrowRight" });
    const second = within(row).getByRole("radio", { name: /2008/ });
    expect(second.getAttribute("aria-checked")).toBe("true");
    await waitFor(() => expect(document.activeElement).toBe(second));
    await fireEvent.keyDown(second, { key: "ArrowRight" });
    const other = within(row).getByRole("radio", { name: new RegExp(t("tagHealth.bench.other")) });
    await waitFor(() => expect(document.activeElement).toBe(other));
    expect(other.getAttribute("aria-checked")).toBe("false");
  });

  it("writes the picked songs at once, says so on the row, and forgets it when the check has run", async () => {
    mocks.api.localTagsWrite.mockImplementation(async (_job: string, edits: { ref: TrackRef }[]) => saved(edits.map((entry) => entry.ref)));
    setup(report({ issues: [smash()] }));
    await screen.findByText("Smash");
    const row = await openRow("Smash");
    await fireEvent.click(await within(row).findByRole("radio", { name: /2008/ }));
    expect(mocks.api.localTagsWrite).not.toHaveBeenCalled();
    await fireEvent.click(within(row).getByRole("button", { name: change(2) }));
    await waitFor(() => expect(mocks.api.localTagsWrite).toHaveBeenCalledTimes(1));
    expect(mocks.api.localTagsWrite.mock.calls[0][1]).toEqual([edit("a", { year: { set: "2008" } }), edit("c", { year: { set: "2008" } })]);
    const done = t("tagEditor.report.allSaved", { count: 2 });
    await screen.findByText("Smash");
    expect(await within(rowOf("Smash")).findByText(done)).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(headOf("Smash")));

    mocks.api.localTagHealth.mockResolvedValue(report({ issues: [issue("missing_title", "Next")], computed_at: Date.now() + 1_000 }));
    changed?.();
    await screen.findByText("Next");
    expect(screen.queryByText(done)).toBeNull();
  });

  it("goes on while files are written: the row shows how far, and one more change waits its turn", async () => {
    const ends: (() => void)[] = [];
    mocks.api.localTagsWrite.mockImplementation(
      (_job: string, edits: { ref: TrackRef }[]) => new Promise((resolve) => ends.push(() => resolve(saved(edits.map((entry) => entry.ref))))),
    );
    const other = issue("inconsistent_year", "Ignition", {
      files: ["local:x", "local:y"],
      values: [
        { value: "1992", count: 1, files: ["local:x"] },
        { value: "2008", count: 1, files: ["local:y"] },
      ],
      fix: fix("most_common_value", [edit("y", { year: { set: "1992" } })], { value: "1992" }),
    });
    // The same file as Smash's fix: what it says is about to change.
    const same = issue("missing_title", "Same file", { files: ["local:b"] });
    setup(report({ issues: [smash(), other, same] }));
    await screen.findByText("Smash");
    await fireEvent.click(await within(await openRow("Smash")).findByRole("button", { name: change(1) }));
    expect(await within(rowOf("Smash")).findByText(t("tagEditor.saving", { done: 1, total: 1 }))).toBeTruthy();
    await fireEvent.click(await within(await openRow("Ignition")).findByRole("button", { name: change(1) }));
    expect(within(rowOf("Ignition")).getByText(t("tagHealth.bench.queued"))).toBeTruthy();
    expect(mocks.api.localTagsWrite).toHaveBeenCalledTimes(1);
    const blocked = await openRow("Same file");
    await waitFor(() => expect((within(blocked).getByRole("button", { name: change(1) }) as HTMLButtonElement).disabled).toBe(true));

    ends[0]();
    await waitFor(() => expect(mocks.api.localTagsWrite).toHaveBeenCalledTimes(2));
    expect(within(rowOf("Smash")).getByText(t("tagEditor.report.allSaved", { count: 1 }))).toBeTruthy();
    await waitFor(() => expect((within(blocked).getByRole("button", { name: change(1) }) as HTMLButtonElement).disabled).toBe(false));
    ends[1]();
    await waitFor(() => expect(within(rowOf("Ignition")).getByText(t("tagEditor.report.allSaved", { count: 1 }))).toBeTruthy());
  });

  it("says on the row why a job was refused, and shows a file that failed in the dialog", async () => {
    mocks.api.localTagsWrite.mockRejectedValueOnce(new Error("busy: another tag job is running"));
    setup(report({ issues: [smash()] }));
    await screen.findByText("Smash");
    await fireEvent.click(await within(await openRow("Smash")).findByRole("button", { name: change(1) }));
    expect(await within(rowOf("Smash")).findByText(t("tagEditor.fail.busy"))).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
    // Opened again, it is as it was.
    const row = await openRow("Smash");
    expect(screen.queryByText(t("tagEditor.fail.busy"))).toBeNull();

    const failed = { ref: "local:b", code: "read_only", field: null, reason: null, message: "english only", restorable: false };
    mocks.api.localTagsWrite.mockResolvedValueOnce({ ...saved([]), failed: [failed] });
    await fireEvent.click(await within(row).findByRole("button", { name: change(1) }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(t("tagEditor.fail.readOnly"))).toBeTruthy();
  });

  it("takes a typed value where nothing was found, and waits for one the field can hold", async () => {
    setup(report({ issues: [issue("missing_year", "Undated", { files: ["local:a"] })] }));
    await screen.findByText("Undated");
    const row = await openRow("Undated");
    const field = await within(row).findByLabelText(t("tagEditor.field.year"));
    const button = within(row).getByRole("button", { name: change(1) }) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    await fireEvent.input(field, { target: { value: "196" } });
    expect(button.disabled).toBe(true);
    await fireEvent.input(field, { target: { value: "1968" } });
    expect(button.disabled).toBe(false);
    expect(within(row).getByText("1968", { selector: "ins" })).toBeTruthy();
  });

  it("gives each song without a title a field, filled in from its file name", async () => {
    mocks.api.localTagsWrite.mockImplementation(async (_job: string, edits: { ref: TrackRef }[]) => saved(edits.map((entry) => entry.ref)));
    mocks.api.localTagsIndexed.mockImplementation(async (refs: TrackRef[]) =>
      refs.map((ref) => indexed(ref, { title: null, file_name: `0${ref.slice(-1)} - Song ${ref.slice(-1)}.flac` })),
    );
    setup(report({ issues: [issue("missing_title", "Untitled", { files: ["local:1", "local:2"] })] }));
    await screen.findByText("Untitled");
    const row = await openRow("Untitled");
    const fields = (await within(row).findAllByRole("textbox")) as HTMLInputElement[];
    expect(fields.map((field) => field.value)).toEqual(["Song 1", "Song 2"]);
    await fireEvent.input(fields[1], { target: { value: "Second" } });
    await fireEvent.click(within(row).getByRole("button", { name: change(2) }));
    await waitFor(() => expect(mocks.api.localTagsWrite).toHaveBeenCalled());
    expect(mocks.api.localTagsWrite.mock.calls[0][1]).toEqual([edit("1", { title: { set: "Song 1" } }), edit("2", { title: { set: "Second" } })]);
  });

  it("asks for a cover image first where the folder has none", async () => {
    mocks.api.localTagsPickCover.mockResolvedValueOnce(null).mockResolvedValueOnce({ token: "tok", mime: "image/png", size: 9, preview: null });
    setup(report({ issues: [issue("missing_cover", "Zeit", { files: ["local:a"] })] }));
    await screen.findByText("Zeit");
    const row = await openRow("Zeit");
    const ask = await within(row).findByRole("button", { name: t("tagHealth.cover.choose") });
    await fireEvent.click(ask);
    expect(within(row).getByRole("button", { name: t("tagHealth.cover.choose") })).toBeTruthy();
    await fireEvent.click(ask);
    expect(await within(row).findByRole("button", { name: change(1) })).toBeTruthy();
    expect(mocks.api.localTagsWrite).not.toHaveBeenCalled();
  });

  it("explains files it leaves alone, and offers nothing to write", async () => {
    setup(report({ issues: [issue("not_reliable", "Odd files")] }));
    await screen.findByText("Odd files");
    const row = await openRow("Odd files");
    expect(await within(row).findByText(t("tagHealth.help.notReliable"))).toBeTruthy();
    expect(within(row).queryByRole("checkbox")).toBeNull();
    expect(within(row).getAllByRole("button").map((button) => button.getAttribute("aria-label") ?? "head")).toEqual(["head", t("detail.moreActions")]);
  });

  it("keeps a row open across the refresh the backend's event brings", async () => {
    setup(report({ issues: [smash()] }));
    await screen.findByText("Smash");
    const row = await openRow("Smash");
    await fireEvent.click(await within(row).findByRole("radio", { name: /2008/ }));
    mocks.api.localTagHealth.mockResolvedValue(report({ issues: [smash(), issue("missing_title", "Another")] }));
    changed?.();
    await screen.findByText("Another");
    await waitFor(() => expect(screen.getByRole("radio", { name: /2008/ }).getAttribute("aria-checked")).toBe("true"));
    expect(screen.getByText("Title of a")).toBeTruthy();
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
    const editTags = t("tagHealth.action.editTags");
    await fromMenu("Fixable Year", editTags);
    expect(tagEditor.open).toHaveBeenLastCalledWith(["local:a", "local:b"], { prefill: { year: { set: "1969" } } });
    // Each file has its own number: nothing single to prefill.
    await fromMenu("Revolver", editTags);
    expect(tagEditor.open).toHaveBeenLastCalledWith(["local:c"], { prefill: undefined });
    // No fix at all: the editor opens on the files as they are, from the open row's button too.
    const row = await openRow("Untitled one");
    await fireEvent.click(within(row).getByRole("button", { name: t("detail.moreActions") }));
    menu.open?.items.find((item) => item.label === editTags)?.run();
    expect(tagEditor.open).toHaveBeenLastCalledWith(["local:d"], { prefill: undefined });
  });

  it("ignores an issue by its subject and kind, and brings it back with Undo", async () => {
    const entry = issue("missing_title", "Ignorable", { subject: "folder:1f" });
    const old = issue("inconsistent_year", "Old news", { subject: "local:album-old" });
    setup(report({ issues: [entry], ignored: [old] }));
    await screen.findByText("Ignorable");
    await fromMenu("Ignorable", t("tagHealth.action.ignore"));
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
    await fromMenu("Ignorable too", t("tagHealth.action.ignore"));
    await waitFor(() => expect(toasts.show).toHaveBeenCalledWith("library is busy", { severity: "error" }));
  });

  it("renders a window of a long list and grows it as the end scrolls into view", async () => {
    const many = Array.from({ length: 250 }, (_, index) =>
      issue("missing_title", `Folder ${String(index).padStart(3, "0")}`, { subject: `folder:${index}` }),
    );
    setup(report({ issues: many }));
    await screen.findByText("Folder 000");
    expect(document.querySelectorAll(".row")).toHaveLength(100);
    expect(screen.queryByText("Folder 150")).toBeNull();
    mocks.reach.current?.onEnd();
    await waitFor(() => expect(document.querySelectorAll(".row")).toHaveLength(200));
    mocks.reach.current?.onEnd();
    await waitFor(() => expect(document.querySelectorAll(".row")).toHaveLength(250));
    expect(mocks.reach.current).toBeNull();
  });
});

describe("the tag health page's hints and its own buttons", () => {
  const hint = (label: string, artist: string, id: string) =>
    issue("maybe_compilation", label, { artist, subject: `local:hint-${id}`, fix: FIXES.compilation(id) });

  it("lists likely compilations as one row that is not counted, and marks the ticked ones", async () => {
    mocks.api.localTagsWrite.mockImplementation(async (_job: string, edits: { ref: TrackRef }[]) => saved(edits.map((entry) => entry.ref)));
    const hints = [hint("Greatest Hits", "Kansas", "k"), hint("Greatest Hits", "Aerosmith", "s"), hint("Smash Hits", "Hendrix", "h")];
    setup(report({ issues: [], hints }));
    const title = t("tagHealth.compilations.found", { count: 3 });
    await screen.findByText(title);
    // Nothing to fix, whatever the hints say.
    expect(screen.getByText(t("tagHealth.empty.clean"))).toBeTruthy();
    expect(screen.getByText("Greatest Hits · Kansas")).toBeTruthy();
    const row = await openRow(title);
    expect(within(row).getByText(t("tagHealth.compilations.intro"))).toBeTruthy();
    await fireEvent.click(within(row).getByRole("checkbox", { name: /Kansas/ }));
    await fireEvent.click(within(row).getByRole("button", { name: t("tagHealth.compilations.apply", { count: 2 }) }));
    await waitFor(() => expect(mocks.api.localTagsWrite).toHaveBeenCalled());
    expect(mocks.api.localTagsWrite.mock.calls[0][1]).toEqual([edit("s", { compilation: { set: true } }), edit("h", { compilation: { set: true } })]);
  });

  it("ignores every hint of the row at once", async () => {
    setup(report({ issues: [], hints: [hint("Best Of A", "A", "a"), hint("Best Of B", "B", "b")] }));
    await screen.findByText("Best Of A");
    await fromMenu("Best Of A", t("tagHealth.action.ignore"));
    await waitFor(() => expect(mocks.api.localTagHealthIgnore).toHaveBeenCalledTimes(2));
    expect(mocks.api.localTagHealthIgnore).toHaveBeenLastCalledWith("local:hint-b", "maybe_compilation");
  });

  it("reviews every fix from the top, once there are two", async () => {
    const one = issue("inconsistent_year", "Only fix", { fix: FIXES.year() });
    setup(report({ issues: [one] }));
    await screen.findByText("Only fix");
    expect(screen.queryByRole("button", { name: t("tagHealth.review.open", { count: 1 }) })).toBeNull();
    mocks.api.localTagHealth.mockResolvedValue(
      report({ issues: [one, issue("missing_album_artist", "Second fix", { fix: FIXES.albumArtist() })] }),
    );
    changed?.();
    await fireEvent.click(await screen.findByRole("button", { name: t("tagHealth.review.open", { count: 2 }) }));
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.review.title") });
    expect(within(dialog).getAllByRole("checkbox")).toHaveLength(2);
  });

  it("keeps a genre spelled two ways among the hints, with its own row and the same answer", async () => {
    const punk = issue("near_duplicate_genre", "Punk Rock", {
      files: ["local:a", "local:b"],
      values: [
        { value: "Punk Rock", count: 1, files: ["local:a"] },
        { value: "Punk-Rock", count: 1, files: ["local:b"] },
      ],
      fix: fix("most_common_spelling", [edit("b", { genres: { set: ["Punk Rock"] } })], { value: "Punk Rock" }),
    });
    setup(report({ issues: [], hints: [punk, hint("Best Of A", "A", "a")] }));
    const name = await screen.findByText("Punk Rock", { selector: ".label" });
    expect(screen.getByText(t("tagHealth.empty.clean"))).toBeTruthy();
    expect(name.closest("section")?.querySelector("h3")?.textContent).toBe(t("tagHealth.section.look"));
    await fireEvent.click(name.closest("button") as HTMLElement);
    expect((await screen.findAllByRole("radio")).map((tile) => tile.getAttribute("aria-checked"))).toEqual(["true", "false"]);
    expect(screen.getByRole("button", { name: change(1) })).toBeTruthy();
  });

  it("asks for a rescan, and waits while one runs", async () => {
    const { toasts } = setup(report({ issues: [] }));
    const button = await screen.findByRole("button", { name: t("sources.local.rescan") });
    await fireEvent.click(button);
    expect(mocks.api.localRescan).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(toasts.show).toHaveBeenCalledWith(t("sources.local.rescanning"), { severity: "success" }));
    sources.apply([{ ...local("ready"), activity: { kind: "scanning", done: 1, total: 5 } }]);
    await waitFor(() => expect((button as HTMLButtonElement).disabled).toBe(true));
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
