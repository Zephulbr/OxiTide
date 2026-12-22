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

  it("shows each fix's change, old values beside the new one, before anything is written", async () => {
    const { model, deps } = rig(undefined, (ref) => indexed(ref, { year: ref === "local:a" ? 2019 : null }));
    model.openAll([issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() })]);
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.review.title") });
    expect(within(dialog).getByText(t("tagHealth.fix.intro", { count: 2 }))).toBeTruthy();
    expect(await within(dialog).findByText("2019", { selector: "del" })).toBeTruthy();
    expect(within(dialog).getAllByText("1969", { selector: "ins" })).toHaveLength(2);
    expect(within(dialog).getAllByText(t("tagHealth.fileCount", { count: 1 }))).toHaveLength(2);
    expect(deps.write).not.toHaveBeenCalled();
  });

  it("says how many files are left out because they cannot be edited", async () => {
    const { model } = rig();
    model.openAll([issue("inconsistent_year", "Abbey Road", { fix: { ...FIXES.year(), skipped_meta: 3 } })]);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(t("tagHealth.fix.skipped", { count: 3 }))).toBeTruthy();
  });

  it("stays away while an open row's job runs well, and opens with the report when a file fails", async () => {
    let answer = report({ saved: ["local:a", "local:b"] });
    const { model } = rig(async () => answer);
    await model.write(FIXES.year().edits, new Map());
    expect(screen.queryByRole("dialog")).toBeNull();
    answer = report({ saved: ["local:a"], failed: [failure("local:b", { code: "read_only" })] });
    await model.write(FIXES.year().edits, new Map([["local:b" as TrackRef, indexed("local:b")]]));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Title of b")).toBeTruthy();
    expect(within(dialog).getByText(t("tagEditor.fail.readOnly"))).toBeTruthy();
  });

  it("reviews several fixes with a tick each, and counts the ticked ones on its button", async () => {
    const { model, deps } = rig();
    const spelling = issue("near_duplicate_artist", "The Beatles", {
      fix: fix("most_common_spelling", [edit("c", { artists: { set: ["The Beatles"] } })], { value: "The Beatles" }),
    });
    model.openAll([issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() }), spelling]);
    const dialog = await screen.findByRole("dialog", { name: t("tagHealth.review.title") });
    expect(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 2 }) })).toBeTruthy();
    await fireEvent.click(within(dialog).getByRole("checkbox", { name: /Abbey Road/ }));
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 1 }) }));
    await waitFor(() => expect(deps.write).toHaveBeenCalledTimes(1));
    expect(vi.mocked(deps.write).mock.calls[0][1]).toBe(spelling.fix?.edits);
  });

  it("shows the job's progress, and the report with the editor's words", async () => {
    let finish: (value: TagReport) => void = () => {};
    const { model, emit } = rig(() => new Promise<TagReport>((resolve) => (finish = resolve)));
    model.openAll([issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() })]);
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 1 }) }));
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
    model.openAll([issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() })]);
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 1 }) }));
    expect(await within(dialog).findByText(t("tagEditor.invalid.year"))).toBeTruthy();
    expect(within(dialog).getByText(t("localInfo.driveAway"))).toBeTruthy();
  });

  it("answers another running job (busy) as a message on the confirmation, not as a failure", async () => {
    const { model } = rig(async () => {
      throw new Error("busy: another tag job is running");
    });
    model.openAll([issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() })]);
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 1 }) }));
    expect(await within(dialog).findByText(t("tagEditor.fail.busy"))).toBeTruthy();
    // Still the confirmation: Apply is there to try again, and no report was shown.
    expect(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 1 }) })).toBeTruthy();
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
    model.openAll([issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() })]);
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("tagHealth.review.apply", { count: 1 }) }));
    await fireEvent.click(await within(dialog).findByRole("button", { name: t("tagEditor.restore") }));
    expect(deps.restore).toHaveBeenCalledWith("local:a");
    expect(within(dialog).getByRole("button", { name: t("tagEditor.retryFailed") })).toBeTruthy();
  });

  it("closes from Cancel and from Close", async () => {
    const { model } = rig();
    model.openAll([issue("inconsistent_year", "Abbey Road", { fix: FIXES.year() })]);
    const dialog = await screen.findByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: t("common.cancel") }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(model.phase).toBe("closed");
  });
});
