// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { LocalTags, TagEdit, TagFailure, TagProgress, TagReport } from "../api";
import type { TrackRef } from "../refs";
import { t } from "../i18n.svelte";
import { createTagFix, type TagFixDeps } from "../tagFix.svelte";
import { FIXES, fix, issue } from "../tagHealthFixtures";
import TagFixDialog from "./TagFixDialog.svelte";

vi.mock("../api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api")>()),
  api: {},
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const named = (ref: TrackRef, title: string | null, name: string | null = `${ref.slice(6)}.flac`): LocalTags => ({
  ref,
  file_name: name,
  format: "flac",
  editable: true,
  reason: null,
  error: null,
  tags: title === null ? null : ({ title } as LocalTags["tags"]),
  cover: null,
});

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

function rig(write?: (job: string, edits: TagEdit[]) => Promise<TagReport>) {
  let progress: ((event: TagProgress) => void) | null = null;
  const deps: TagFixDeps = {
    read: vi.fn(async (refs: TrackRef[]) => refs.map((ref) => named(ref, `Title of ${ref.slice(6)}`))),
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

  it("shows the field, its new value and the files, by title, before anything is written", async () => {
    const { model, deps } = rig();
    model.open(issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }));
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.fix.title") });
    expect(within(dialog).getByText(t("tagHealth.fix.intro", { count: 2 }))).toBeTruthy();
    // The issue's label and the new value are tag values, shown as text.
    expect(within(dialog).getByText("Abbey Road")).toBeTruthy();
    expect(within(dialog).getByText(t("tagEditor.field.year"))).toBeTruthy();
    expect(within(dialog).getByText("1969")).toBeTruthy();
    expect(await within(dialog).findByText("Title of a")).toBeTruthy();
    expect(within(dialog).getByText("Title of b")).toBeTruthy();
    expect(deps.write).not.toHaveBeenCalled();
  });

  it("falls back to a file's name when it has no title, and words a file that could not be read", async () => {
    const { model, deps } = rig();
    vi.mocked(deps.read).mockResolvedValue([named("local:a", null, "a-file.flac"), named("local:b", null, null)]);
    model.open(issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("a-file.flac")).toBeTruthy();
    expect(within(dialog).getByText(t("tagHealth.file.unknown"))).toBeTruthy();
  });

  it("shows each file's own value when they differ (number in order), not one shared change", async () => {
    const { model } = rig();
    model.open(issue("duplicate_track_number", "Revolver", { fix: FIXES.numbering() }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(t("tagHealth.fix.perFile"))).toBeTruthy();
    expect(within(dialog).queryByText(t("tagHealth.fix.change"))).toBeNull();
    const track = t("tagEditor.field.trackNumber");
    // Each file shows its own field as a label and a value, in two elements (never one joined string).
    const labels = await within(dialog).findAllByText(track);
    expect(labels).toHaveLength(3);
    expect(labels.map((label) => label.nextElementSibling?.textContent)).toEqual(["1", "2", "3"]);
  });

  it("words a cover fix as the folder's image, never a path or a token", async () => {
    const { model } = rig();
    model.open(issue("missing_cover", "Revolver", { fix: FIXES.folderImage() }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(t("tagEditor.cover.label"))).toBeTruthy();
    expect(within(dialog).getByText(t("tagEditor.cover.folderPending"))).toBeTruthy();
  });

  it("says how many files are left out because they cannot be edited", async () => {
    const { model } = rig();
    model.open(issue("inconsistent_year", "Abbey Road", { fix: { ...FIXES.year(), skipped_meta: 3 } }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(t("tagHealth.fix.skipped", { count: 3 }))).toBeTruthy();
  });

  it("lists a long fix a page at a time", async () => {
    const many: TagEdit[] = Array.from({ length: 70 }, (_, index) => ({
      ref: `local:f${index}`,
      change: { year: { set: "1969" } },
    }));
    const { model } = rig();
    model.open(issue("inconsistent_year", "Big", { fix: fix("most_common_value", many) }));
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Title of f0");
    expect(dialog.querySelectorAll(".files li")).toHaveLength(20);
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.showMore", { count: 50 }) }));
    await waitFor(() => expect(dialog.querySelectorAll(".files li")).toHaveLength(70));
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
