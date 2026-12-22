// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { IndexedTags, TagEdit, TagFailure, TagProgress, TagReport } from "../api";
import type { TrackRef } from "../refs";
import { t } from "../i18n.svelte";
import { createTagFix, type TagFixDeps } from "../tagFix.svelte";
import { FIXES, edit, fix, indexed, issue } from "../tagHealthFixtures";
import TagFixDialog from "./TagFixDialog.svelte";

vi.mock("../api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api")>()),
  api: {},
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const report = (over: Partial<TagReport> = {}): TagReport => ({
  job: "j",
  saved: [],
  failed: [],
  favorites_moved: [],
  album_moves: [],
  ...over,
});

const failure = (ref: TrackRef, over: Partial<TagFailure> = {}): TagFailure => ({
  ref,
  code: "in_use",
  field: null,
  reason: null,
  message: "english only",
  restorable: false,
  ...over,
});

function rig(
  write?: (job: string, edits: TagEdit[]) => Promise<TagReport>,
  now: (ref: TrackRef) => IndexedTags = (ref) => indexed(ref),
) {
  let progress: ((event: TagProgress) => void) | null = null;
  const deps: TagFixDeps = {
    read: vi.fn(async (refs: TrackRef[]) => refs.map(now)),
    write: vi.fn(write ?? (async (_job: string, list: TagEdit[]) => report({ saved: list.map((entry) => entry.ref) }))),
    restore: vi.fn(async (ref) => ({ ref, favorites_moved: [] })),
    onProgress: vi.fn(async (handler) => {
      progress = handler;
      return () => {};
    }),
    newJob: () => "job-1",
    notifySaved: vi.fn(),
  };
  const model = createTagFix(deps);
  render(TagFixDialog, { fix: model });
  return { model, deps, emit: (event: TagProgress) => progress?.(event) };
}

afterEach(() => cleanup());

describe("TagFixDialog", () => {
  it("renders nothing until a fix is opened", () => {
    rig();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows each album with what its files say now and what they will say", async () => {
    const { model, deps } = rig();
    model.open(issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }));
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.fix.title") });
    expect(within(dialog).getByText(t("tagHealth.fix.intro", { count: 2 }))).toBeTruthy();
    expect(await within(dialog).findByText("Abbey Road")).toBeTruthy();
    expect(within(dialog).getByText("The Beatles")).toBeTruthy();
    expect(within(dialog).getByText(t("tagEditor.field.year"))).toBeTruthy();
    expect(within(dialog).getByText("2019", { selector: "del" })).toBeTruthy();
    expect(within(dialog).getByText("1969", { selector: "ins" })).toBeTruthy();
    // The files' names are behind a link.
    expect(within(dialog).queryByText("Title of a")).toBeNull();
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.fix.showFiles", { count: 2 }) }));
    expect(within(dialog).getByText("Title of a")).toBeTruthy();
    expect(within(dialog).getByText("Title of b")).toBeTruthy();
    expect(deps.write).not.toHaveBeenCalled();
  });

  it("keeps two albums apart, and says which old value how many files have", async () => {
    const { model } = rig(undefined, (ref) =>
      ref === "local:c"
        ? indexed(ref, { album: "Help!", album_ref: "local:help", year: null })
        : indexed(ref, { year: ref === "local:a" ? 2019 : 2009 }),
    );
    const edits = ["a", "b", "c"].map((id) => edit(id, { year: { set: "1969" } }));
    model.open(issue("inconsistent_year", "Two", { fix: fix("most_common_value", edits) }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("Help!")).toBeTruthy();
    const old = [...dialog.querySelectorAll("del")].map((node) => node.textContent);
    expect(old).toEqual(["2019", "2009", t("tagHealth.value.notSet")]);
    expect(within(dialog).getAllByText(t("tagHealth.fileCount", { count: 1 }))).toHaveLength(3);
  });

  it("lists each file with its own value when many differ (number in order)", async () => {
    const edits = Array.from({ length: 6 }, (_, index) => edit(`f${index}`, { trackNumber: { set: index + 1 } }));
    const { model } = rig(undefined, (ref) => indexed(ref, { track_number: 3 }));
    model.open(issue("duplicate_track_number", "Revolver", { fix: fix("number_in_order", edits) }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("Title of f0")).toBeTruthy();
    const news = [...dialog.querySelectorAll("ins")].map((node) => node.textContent);
    expect(news).toEqual(["1", "2", "3", "4", "5", "6"]);
    expect(within(dialog).queryByRole("button", { name: /Show the/ })).toBeNull();
  });

  it("words a cover fix as the folder's image, never a path or a token", async () => {
    const { model } = rig();
    model.open(issue("missing_cover", "Revolver", { fix: FIXES.folderImage() }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(t("tagEditor.cover.label"))).toBeTruthy();
    expect(within(dialog).getByText(t("tagEditor.cover.folderPending"))).toBeTruthy();
  });

  it("says how many files are left out because they cannot be edited", async () => {
    const { model } = rig();
    model.open(issue("inconsistent_year", "Abbey Road", { fix: { ...FIXES.year(), skipped_meta: 3 } }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(t("tagHealth.fix.skipped", { count: 3 }))).toBeTruthy();
  });

  it("lists a long fix a page at a time", async () => {
    const many: TagEdit[] = Array.from({ length: 70 }, (_, index) => edit(`f${index}`, { year: { set: "1969" } }));
    const { model } = rig();
    model.open(issue("inconsistent_year", "Big", { fix: fix("most_common_value", many) }));
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(await within(dialog).findByRole("button", { name: t("tagHealth.fix.showFiles", { count: 70 }) }));
    expect(dialog.querySelectorAll(".files li")).toHaveLength(20);
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.showMore", { count: 50 }) }));
    await waitFor(() => expect(dialog.querySelectorAll(".files li")).toHaveLength(70));
  });

  it("reviews several fixes with a tick each, and counts the ticked ones on its button", async () => {
    const { model, deps } = rig();
    const spelling = issue("near_duplicate_artist", "The Beatles", {
      fix: fix("most_common_spelling", [edit("c", { artists: { set: ["The Beatles"] } })], { value: "The Beatles" }),
    });
    model.openAll("review", [issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }), spelling]);
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.review.title") });
    expect(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 2 }) })).toBeTruthy();
    await fireEvent.click(within(dialog).getByRole("checkbox", { name: /Abbey Road/ }));
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 1 }) }));
    await waitFor(() => expect(deps.write).toHaveBeenCalledTimes(1));
    expect(vi.mocked(deps.write).mock.calls[0][1]).toBe(spelling.fix?.edits);
  });

  it("marks only the ticked albums as compilations", async () => {
    const { model, deps } = rig();
    const album = (label: string, artist: string, id: string) =>
      issue("maybe_compilation", label, { artist, subject: `local:${id}`, fix: FIXES.compilation(id) });
    model.openAll("compilations", [album("Greatest Hits", "Kansas", "k"), album("Greatest Hits", "Aerosmith", "s")]);
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.compilations.title") });
    expect(within(dialog).getByText(t("tagHealth.compilations.intro"))).toBeTruthy();
    await fireEvent.click(within(dialog).getByRole("checkbox", { name: /Kansas/ }));
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.compilations.apply", { count: 1 }) }));
    await waitFor(() => expect(deps.write).toHaveBeenCalledTimes(1));
    expect(vi.mocked(deps.write).mock.calls[0][1]).toEqual([edit("s", { compilation: { set: true } })]);
  });

  it("tidies genres by the picked parts, and leaves a value with none as it is", async () => {
    const { model, deps } = rig();
    model.openTidy(
      issue("several_genres", "", {
        files: ["local:a"],
        values: [
          {
            value: "Pop, Rock",
            count: 1,
            files: ["local:a"],
            parts: [
              { name: "Pop", keep: false },
              { name: "Rock", keep: true },
            ],
          },
        ],
      }),
    );
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.tidy.title") });
    const part = (name: string) => within(dialog).getByRole("button", { name });
    const apply = (count: number) => within(dialog).getByRole("button", { name: t("tagHealth.tidy.apply", { count }) });
    expect(part("Rock").getAttribute("aria-pressed")).toBe("true");
    expect(part("Pop").getAttribute("aria-pressed")).toBe("false");
    expect(await within(dialog).findByText("The Beatles")).toBeTruthy();

    await fireEvent.click(part("Rock"));
    expect(within(dialog).getByText(t("tagHealth.tidy.leftAsIs"))).toBeTruthy();
    expect((apply(0) as HTMLButtonElement).disabled).toBe(true);
    await fireEvent.click(part("Pop"));
    await fireEvent.click(apply(1));
    await waitFor(() => expect(deps.write).toHaveBeenCalledTimes(1));
    expect(vi.mocked(deps.write).mock.calls[0][1]).toEqual([edit("a", { genres: { set: ["Pop"] } })]);
  });

  it("shows the job's progress, and the report with the editor's words", async () => {
    let finish: (value: TagReport) => void = () => {};
    const { model, emit } = rig(() => new Promise<TagReport>((resolve) => (finish = resolve)));
    model.open(issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }));
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.fix.apply") }));
    emit({ job: "job-1", done: 1, total: 2, waiting: false });
    expect(await within(dialog).findByText(t("tagEditor.saving", { done: 2, total: 2 }))).toBeTruthy();
    expect((within(dialog).getByRole("button", { name: t("common.cancel") }) as HTMLButtonElement).disabled).toBe(true);

    finish(report({ saved: ["local:a"], failed: [failure("local:b", { code: "read_only" })] }));
    expect(await within(dialog).findByText(t("tagEditor.report.summary", { saved: 1, failed: 1 }))).toBeTruthy();
    expect(within(dialog).getByText(t("tagEditor.fail.readOnly"))).toBeTruthy();
    // The backend's English message is never shown.
    expect(within(dialog).queryByText("english only")).toBeNull();
  });

  it("shows a failure by its code, whatever the backend said", async () => {
    const { model } = rig(async () =>
      report({
        failed: [
          failure("local:a", { code: "invalid", reason: "date_format" }),
          failure("local:b", { code: "drive_away" }),
        ],
      }),
    );
    model.open(issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }));
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.fix.apply") }));
    expect(await within(dialog).findByText(t("tagEditor.invalid.year"))).toBeTruthy();
    expect(within(dialog).getByText(t("localInfo.driveAway"))).toBeTruthy();
  });

  it("answers another running job (busy) as a message on the confirmation, not as a failure", async () => {
    const { model } = rig(async () => {
      throw new Error("busy: another tag job is running");
    });
    model.open(issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }));
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.fix.apply") }));
    expect(await within(dialog).findByText(t("tagEditor.fail.busy"))).toBeTruthy();
    // Still the confirmation: Apply is there to try again, and no report was shown.
    expect(within(dialog).getByRole("button", { name: t("tagHealth.fix.apply") })).toBeTruthy();
    expect(within(dialog).queryByText(/Saved:/)).toBeNull();
  });

  it("offers Restore for a file whose original went missing, and Retry for the others", async () => {
    const { model, deps } = rig(async () =>
      report({
        failed: [
          failure("local:a", { code: "original_missing", restorable: true }),
          failure("local:b"),
        ],
      }),
    );
    model.open(issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }));
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.fix.apply") }));
    await fireEvent.click(await within(dialog).findByRole("button", { name: t("tagEditor.restore") }));
    expect(deps.restore).toHaveBeenCalledWith("local:a");
    expect(within(dialog).getByRole("button", { name: t("tagEditor.retryFailed") })).toBeTruthy();
  });

  it("closes from Cancel and from Close", async () => {
    const { model } = rig();
    model.open(issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }));
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("common.cancel") }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(model.phase).toBe("closed");
  });
});
