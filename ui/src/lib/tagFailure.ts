import type { TagFailure } from "./api";
import { t } from "./i18n.svelte";

/// The words for a tag job's outcome, shared by everything that runs one: the tag editor
/// (V2-D39) and the tag health fix dialog (V2-D40). The backend's own messages are English
/// only and never shown; each code has its text here. No tag value is ever part of one.

/// Why a value was refused (`invalid` with a `reason` identifier, or a cover refusal).
export function invalidText(reason: string | null): string {
  switch (reason) {
    case "date_format":
      return t("tagEditor.invalid.year");
    case "number_range":
      return t("tagEditor.invalid.number");
    case "number_above_total":
      return t("tagEditor.invalid.aboveTotal");
    case "total_without_number":
      return t("tagEditor.invalid.totalNeedsNumber");
    case "separator":
      return t("tagEditor.invalid.separator");
    case "no_folder_image":
      return t("tagEditor.invalid.noFolderImage");
    case "cover_expired":
      return t("tagEditor.fail.coverExpired");
    case "cover_empty":
    case "cover_too_large":
    case "cover_not_that_format":
    case "cover_unreadable":
      return t("tagEditor.invalid.cover");
    default:
      return t("tagEditor.invalid.value");
  }
}

/// The text of one file's failure, from its code.
export function failureText(failure: TagFailure): string {
  switch (failure.code) {
    case "in_use":
      return t("tagEditor.fail.inUse");
    case "read_only":
      return t("tagEditor.fail.readOnly");
    case "no_space":
      return t("tagEditor.fail.noSpace");
    case "not_reliable":
      return t("tagEditor.reason.metaKey");
    case "unsupported":
      return t("tagEditor.reason.unsupported");
    case "verify_failed":
      return t("tagEditor.fail.verifyFailed");
    case "gone":
      return t("localInfo.fileGone");
    case "drive_away":
      return t("localInfo.driveAway");
    case "original_missing":
      return t("tagEditor.fail.originalMissing");
    case "stale":
      return t("tagEditor.fail.stale");
    case "busy":
      return t("tagEditor.fail.busy");
    case "not_found":
      return t("tagEditor.read.notFound");
    case "unreadable":
      return t("tagEditor.read.unreadable");
    case "invalid":
      return invalidText(failure.reason);
    default:
      return t("tagEditor.fail.other");
  }
}

/// The text of a refused job (`"<code>: <message>"`'s code): `busy` and an expired cover are
/// words; anything else is shown as the code or message that came.
export function jobErrorText(code: string): string {
  switch (code) {
    case "busy":
      return t("tagEditor.fail.busy");
    case "cover_expired":
      return t("tagEditor.fail.coverExpired");
    default:
      return code;
  }
}
