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
import { FIXES, indexed, issue, report } from "../lib/tagHealthFixtures";
import type { Toasts } from "../lib/toasts.svelte";

const mocks = vi.hoisted(() => ({
  api: {
    localTagHealth: vi.fn(),
    localTagHealthIgnore: vi.fn(),
    localTagHealthUnignore: vi.fn(),
    localTagsIndexed: vi.fn(),
    localRescan: vi.fn(),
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
  vi.restoreAllMocks();
  sources.apply([]);
});

const rowOf = (label: string) => screen.getByText(label).closest(".row") as HTMLElement;

/// Runs one entry of a row's … menu.
async function fromMenu(row: HTMLElement, label: string) {
  await fireEvent.click(within(row).getByRole("button", { name: t("detail.moreActions") }));
  const item = menu.open?.items.find((entry) => entry.label === label);
  expect(item, `${label} in the menu`).toBeTruthy();
  item?.run();
  menu.close();
}

describe("the tag health page", () => {
  it("groups the issues in sections, each heading with its count and explanation", async () => {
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
    expect(screen.getByText(t("tagHealth.section.missingHelp"))).toBeTruthy();
    expect(screen.getByText(t("tagHealth.summary", { count: 3, tracks: 120 }))).toBeTruthy();
    expect(within(rowOf("Group one")).getByText(t("tagHealth.found.noTitle", { count: 2 }))).toBeTruthy();
    // An album's row says who it is by.
    expect(within(rowOf("Group two")).getByText("Kansas")).toBeTruthy();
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

  it("shows the values found with their counts, and marks the one the fix writes", async () => {
    setup(
      report({
        issues: [
          issue("near_duplicate_genre", "Punk Rock", {
            values: ["Punk Rock", "Punk-Rock", "punk rock", "Punkrock"].map((value, index) => ({
              value,
              count: 9 - index,
              files: [],
            })),
            fix: FIXES.genreSpelling(),
          }),
        ],
      }),
    );
    const row = (await screen.findByText("Punk-Rock")).closest(".row") as HTMLElement;
    const chips = [...row.querySelectorAll(".value")];
    expect(chips.map((chip) => chip.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "Punk Rock 9",
      "Punk-Rock 8",
      "punk rock 7",
      t("tagHealth.more", { count: 1 }),
    ]);
    expect(chips.map((chip) => chip.classList.contains("keep"))).toEqual([true, false, false, false]);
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
    // On the row and among the details.
    expect(screen.getAllByText("1969")).toHaveLength(2);
    expect(screen.getAllByText(t("tagHealth.value.notSet"))).toHaveLength(2);
    expect(screen.getByText(t("tagHealth.help.inconsistentYear"))).toBeTruthy();
    expect(mocks.api.localTagsIndexed).toHaveBeenCalledWith(["local:a", "local:b", "local:c"]);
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
    const edit = t("tagHealth.action.editTags");

    // Behind the fix, in the row's menu.
    await fromMenu(rowOf("Fixable Year"), edit);
    expect(tagEditor.open).toHaveBeenLastCalledWith(["local:a", "local:b"], { prefill: { year: { set: "1969" } } });
    // Each file has its own number: nothing single to prefill.
    await fromMenu(rowOf("Revolver"), edit);
    expect(tagEditor.open).toHaveBeenLastCalledWith(["local:c"], { prefill: undefined });
    // No fix at all: the editor leads, and opens on the files as they are.
    await fireEvent.click(within(rowOf("Untitled one")).getByRole("button", { name: edit }));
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
    expect(await within(dialog).findByText(t("tagEditor.field.year"))).toBeTruthy();
    expect(await within(dialog).findByText("1969", { selector: "ins" })).toBeTruthy();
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
    await fromMenu(rowOf("Ignorable"), t("tagHealth.action.ignore"));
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
    await fromMenu(rowOf("Ignorable too"), t("tagHealth.action.ignore"));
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

  it("lists likely compilations as one row that is not counted, and opens them with a tick each", async () => {
    const hints = [hint("Greatest Hits", "Kansas", "k"), hint("Greatest Hits", "Aerosmith", "s"), hint("Smash Hits", "Hendrix", "h")];
    setup(report({ issues: [], hints }));
    expect(await screen.findByText(t("tagHealth.compilations.found", { count: 3 }))).toBeTruthy();
    // Nothing to fix, whatever the hints say.
    expect(screen.getByText(t("tagHealth.empty.clean"))).toBeTruthy();
    expect(screen.getByText("Greatest Hits · Kansas")).toBeTruthy();
    expect(screen.getByText("Smash Hits")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: t("tagHealth.compilations.open") }));
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.compilations.title") });
    expect(within(dialog).getAllByRole("checkbox")).toHaveLength(3);
  });

  it("ignores every hint of the row at once", async () => {
    setup(report({ issues: [], hints: [hint("Best Of A", "A", "a"), hint("Best Of B", "B", "b")] }));
    await screen.findByText("Best Of A");
    await fromMenu(rowOf("Best Of A"), t("tagHealth.action.ignore"));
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

  it("opens Tidy genres from the several-genres row, which has no Edit tags", async () => {
    const values = [
      { value: "Pop, Rock", count: 2, files: ["local:a", "local:b"] as TrackRef[], parts: [{ name: "Pop", keep: false }, { name: "Rock", keep: true }] },
    ];
    setup(report({ issues: [issue("several_genres", "", { subject: "genres", files: values[0].files, values })] }));
    const row = (await screen.findByText("Pop, Rock")).closest(".row") as HTMLElement;
    await fireEvent.click(within(row).getByRole("button", { name: t("detail.moreActions") }));
    expect(menu.open?.items.map((item) => item.id)).toEqual(["ignore"]);
    menu.close();
    await fireEvent.click(within(row).getByRole("button", { name: t("tagHealth.tidy.open") }));
    expect(await screen.findByRole("dialog", { name: t("tagHealth.tidy.title") })).toBeTruthy();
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
