<script lang="ts">
  import type { LocalTags, TagFailure } from "../api";
  import { formatSize as formatBytes } from "../localFormat";
  import { t } from "../i18n.svelte";
  import { COVER_WARN_BYTES, tagEditor, type FieldKey } from "../tagEditor.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";

  /// The tag editor (V2-D39), mounted once in App; anything opens it through `tagEditor.open`.
  /// The store holds the state and the rules; this file is the form, the progress and the report.
  const editor = tagEditor;

  const phase = $derived(editor.phase);
  const saving = $derived(phase === "saving");
  const values = $derived(editor.values);
  const editable = $derived(editor.editable);
  const single = $derived(editor.single);
  const cover = $derived(editor.cover);

  const title = $derived(editor.kind === "album" ? t("tagEditor.titleAlbum") : t("tagEditor.title"));

  /// The cover the files have now: a file's own preview when they all share one.
  const currentCover = $derived.by(() => {
    const covers = editable.map((file) => file.cover);
    if (covers.length === 0) return { kind: "none" as const };
    const first = covers[0];
    if (covers.some((other) => (other?.art ?? null) !== (first?.art ?? null))) return { kind: "mixed" as const };
    return first ? { kind: "one" as const, cover: first } : { kind: "none" as const };
  });

  function mixed(key: FieldKey): boolean {
    const field = editor.shared[key];
    return field.mixed && !editor.touched[key];
  }

  function placeholder(key: FieldKey): string {
    return mixed(key) ? t("tagEditor.multiple") : "";
  }

  function onText(key: "title" | "album" | "albumArtist" | "year" | "composer" | "comment", event: Event) {
    editor.setText(key, (event.currentTarget as HTMLInputElement | HTMLTextAreaElement).value);
  }

  function onNumber(key: "trackNumber" | "trackTotal" | "discNumber" | "discTotal", event: Event) {
    editor.setText(key, (event.currentTarget as HTMLInputElement).value);
  }

  // The names being typed into the two chip fields.
  let drafts = $state<{ artists: string; genres: string }>({ artists: "", genres: "" });

  function commitName(key: "artists" | "genres") {
    const name = drafts[key].trim().replace(/;+/g, " ").trim();
    drafts[key] = "";
    if (name === "") return;
    const base = mixed(key) ? [] : values[key];
    if (base.some((known) => known.toLocaleLowerCase() === name.toLocaleLowerCase())) return;
    editor.setList(key, [...base, name]);
  }

  function onChipKey(key: "artists" | "genres", event: KeyboardEvent) {
    if (event.key === "Enter" || event.key === ",") {
      event.preventDefault();
      commitName(key);
    } else if (event.key === "Backspace" && drafts[key] === "" && !mixed(key) && values[key].length > 0) {
      editor.setList(key, values[key].slice(0, -1));
    }
  }

  function removeName(key: "artists" | "genres", name: string) {
    editor.setList(key, values[key].filter((known) => known !== name));
  }

  /// The failure's text, from its code (the backend's message is English only).
  function failureText(failure: TagFailure): string {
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

  function invalidText(reason: string | null): string {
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

  function jobErrorText(code: string): string {
    switch (code) {
      case "busy":
        return t("tagEditor.fail.busy");
      case "cover_expired":
        return t("tagEditor.fail.coverExpired");
      default:
        return code;
    }
  }

  function readText(file: LocalTags): string {
    switch (file.error) {
      case "drive_away":
        return t("localInfo.driveAway");
      case "file_gone":
        return t("localInfo.fileGone");
      case "unreadable":
        return t("tagEditor.read.unreadable");
      case "unavailable":
        return t("local.error.opening");
      default:
        return t("tagEditor.read.notFound");
    }
  }

  function reasonText(file: LocalTags): string {
    if (file.error) return readText(file);
    return file.reason === "meta_key" ? t("tagEditor.reason.metaKey") : t("tagEditor.reason.unsupported");
  }

  function nameOf(ref: string): string {
    return editor.files.find((file) => file.ref === ref)?.file_name ?? ref;
  }

  function restoreText(code: string): string {
    return code === "original_exists" ? t("tagEditor.restoreExists") : t("tagEditor.restoreFailed");
  }

  function mime(name: string): string {
    return name === "image/png" ? "PNG" : "JPEG";
  }

  const savedCount = $derived(editor.saved.length);
  const failedCount = $derived(editor.failed.length);
  const retryable = $derived(editor.failed.some((failure) => !failure.restorable));
  const progress = $derived(editor.progress);
</script>

{#if phase !== "closed"}
  <Modal {title} onclose={() => editor.close()}>
    <div class="editor">
      {#if phase === "reading"}
        <p class="status muted">{t("tagEditor.reading")}</p>
      {:else if editor.readError !== ""}
        <p class="status error" role="alert">{editor.readError}</p>
        <p class="actions"><button type="button" onclick={() => editor.close()}>{t("common.close")}</button></p>
      {:else if phase === "report"}
        <p class="summary" role="status">
          {#if failedCount === 0}
            {t("tagEditor.report.allSaved", { count: savedCount })}
          {:else}
            {t("tagEditor.report.summary", { saved: savedCount, failed: failedCount })}
          {/if}
        </p>
        {#if editor.jobError !== ""}
          <p class="status error" role="alert">{jobErrorText(editor.jobError)}</p>
        {/if}
        {#if failedCount > 0}
          <ul class="failures">
            {#each editor.failed as failure (failure.ref)}
              <li>
                <span class="file">{nameOf(failure.ref)}</span>
                <span class="why">{failureText(failure)}</span>
                {#if failure.restorable}
                  <button
                    type="button"
                    onclick={() => void editor.restore(failure.ref)}
                    disabled={editor.restoring !== ""}
                    aria-busy={editor.restoring === failure.ref}
                  >
                    <Icon name="undo-2" size={14} />{t("tagEditor.restore")}
                  </button>
                  {#if editor.restoreErrors[failure.ref]}
                    <span class="why error" role="alert">{restoreText(editor.restoreErrors[failure.ref])}</span>
                  {/if}
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
        <p class="actions">
          {#if retryable}
            <button type="button" onclick={() => void editor.retry()}>
              <Icon name="refresh-cw" size={14} />{t("tagEditor.retryFailed")}
            </button>
          {/if}
          <button type="button" onclick={() => editor.close()}>{t("common.close")}</button>
        </p>
      {:else}
        <form
          onsubmit={(event) => {
            event.preventDefault();
            void editor.save();
          }}
        >
          <fieldset disabled={saving} class="body">
            <div class="cover-panel">
              <span class="label">{t("tagEditor.cover.label")}</span>
              <div class="art">
                {#if cover.kind === "picked"}
                  {#if cover.picked.preview}
                    <img src={cover.picked.preview} alt={t("tagEditor.cover.newAlt")} />
                  {:else}
                    <Icon name="image" size={28} />
                  {/if}
                {:else if cover.kind === "remove" || cover.kind === "folder"}
                  <Icon name="image" size={28} />
                {:else if currentCover.kind === "one"}
                  {#if currentCover.cover.preview}
                    <img src={currentCover.cover.preview} alt={t("tagEditor.cover.currentAlt")} />
                  {:else}
                    <Cover uuid={currentCover.cover.art} size={160} radius={0} alt={t("tagEditor.cover.currentAlt")} />
                  {/if}
                {:else}
                  <Icon name="image" size={28} />
                {/if}
              </div>
              <p class="cover-note muted">
                {#if cover.kind === "picked"}
                  {t("tagEditor.cover.picked", { type: mime(cover.picked.mime), size: formatBytes(cover.picked.size) })}
                {:else if cover.kind === "folder"}
                  {t("tagEditor.cover.folderPending")}
                {:else if cover.kind === "remove"}
                  {t("tagEditor.cover.removing")}
                {:else if currentCover.kind === "mixed"}
                  {t("tagEditor.cover.mixed")}
                {:else if currentCover.kind === "one"}
                  {t("tagEditor.cover.current", { size: formatBytes(currentCover.cover.size) })}
                {:else}
                  {t("tagEditor.cover.none")}
                {/if}
              </p>
              {#if cover.kind === "picked" && cover.picked.size > COVER_WARN_BYTES}
                <p class="warn" role="status">{t("tagEditor.cover.large")}</p>
              {/if}
              {#if editor.coverError !== ""}
                <p class="warn error" role="alert">{editor.coverError}</p>
              {/if}
              <div class="cover-actions">
                <button type="button" onclick={() => void editor.pickCover()}>
                  <Icon name="image" size={14} />{t("tagEditor.cover.replace")}
                </button>
                <button type="button" onclick={() => editor.useFolderCover()}>
                  <Icon name="folder" size={14} />{t("tagEditor.cover.useFolder")}
                </button>
                <button type="button" onclick={() => editor.removeCover()}>
                  <Icon name="trash-2" size={14} />{t("tagEditor.cover.remove")}
                </button>
                {#if cover.kind !== "untouched"}
                  <button type="button" onclick={() => editor.keepCover()}>
                    <Icon name="undo-2" size={14} />{t("common.undo")}
                  </button>
                {/if}
              </div>
            </div>

            <div class="fields">
              {#if single}
                <label class="field" class:touched={editor.touched.title}>
                  <span class="label">{t("table.column.title")}</span>
                  <input
                    value={values.title}
                    oninput={(event) => onText("title", event)}
                    autocomplete="off"
                    spellcheck="false"
                  />
                </label>
              {/if}

              {#each ["artists", "genres"] as const as key (key)}
                <div class="field" class:touched={editor.touched[key]} class:invalid={editor.errors[key]}>
                  <span class="label" id={`tag-${key}`}>{key === "artists" ? t("info.artists") : t("tagEditor.field.genres")}</span>
                  <div class="chips" aria-labelledby={`tag-${key}`}>
                    {#if !mixed(key)}
                      {#each values[key] as name (name)}
                        <span class="chip">
                          {name}
                          <button
                            type="button"
                            aria-label={t("tagEditor.removeName", { name })}
                            onclick={() => removeName(key, name)}
                          ><Icon name="x" size={12} /></button>
                        </span>
                      {/each}
                    {/if}
                    <input
                      bind:value={drafts[key]}
                      onkeydown={(event) => onChipKey(key, event)}
                      onblur={() => commitName(key)}
                      placeholder={mixed(key) ? t("tagEditor.multiple") : t("tagEditor.addName")}
                      aria-labelledby={`tag-${key}`}
                      autocomplete="off"
                      spellcheck="false"
                    />
                  </div>
                  {#if editor.errors[key]}<span class="problem" role="alert">{t(editor.errors[key])}</span>{/if}
                </div>
              {/each}

              <label class="field" class:touched={editor.touched.album}>
                <span class="label">{t("table.column.album")}</span>
                <input
                  value={values.album}
                  oninput={(event) => onText("album", event)}
                  placeholder={placeholder("album")}
                  autocomplete="off"
                  spellcheck="false"
                />
              </label>
              <label class="field" class:touched={editor.touched.albumArtist}>
                <span class="label">{t("tagEditor.field.albumArtist")}</span>
                <input
                  value={values.albumArtist}
                  oninput={(event) => onText("albumArtist", event)}
                  placeholder={placeholder("albumArtist")}
                  autocomplete="off"
                  spellcheck="false"
                />
              </label>

              <div class="pair">
                {#each [["trackNumber", "trackTotal", "tagEditor.field.trackNumber"], ["discNumber", "discTotal", "tagEditor.field.discNumber"]] as const as [number, total, label] (number)}
                  <div class="field" class:touched={editor.touched[number] || editor.touched[total] || (number === "trackNumber" && editor.numbering)}>
                    <span class="label" id={`tag-${number}`}>{t(label)}</span>
                    <div class="numbers">
                      <input
                        inputmode="numeric"
                        aria-labelledby={`tag-${number}`}
                        value={number === "trackNumber" && editor.numbering ? "" : values[number]}
                        oninput={(event) => onNumber(number, event)}
                        placeholder={number === "trackNumber" && editor.numbering
                          ? t("tagEditor.numbered")
                          : placeholder(number)}
                        class:invalid={editor.errors[number]}
                      />
                      <span class="of">{t("tagEditor.of")}</span>
                      <input
                        inputmode="numeric"
                        aria-label={t("tagEditor.of")}
                        value={number === "trackNumber" && editor.numbering ? "" : values[total]}
                        oninput={(event) => onNumber(total, event)}
                        placeholder={number === "trackNumber" && editor.numbering ? "" : placeholder(total)}
                        class:invalid={editor.errors[total]}
                      />
                    </div>
                    {#if editor.errors[number]}<span class="problem" role="alert">{t(editor.errors[number])}</span>{/if}
                    {#if editor.errors[total]}<span class="problem" role="alert">{t(editor.errors[total])}</span>{/if}
                    {#if number === "trackNumber" && editor.files.length > 1}
                      <button
                        type="button"
                        class="helper"
                        aria-pressed={editor.numbering}
                        onclick={() => editor.setNumbering(!editor.numbering)}
                      >
                        <Icon name="list-music" size={14} />{t("tagEditor.numberInOrder")}
                      </button>
                    {/if}
                  </div>
                {/each}
              </div>

              <label class="field" class:touched={editor.touched.year} class:invalid={editor.errors.year}>
                <span class="label">{t("tagEditor.field.year")}</span>
                <input
                  value={values.year}
                  oninput={(event) => onText("year", event)}
                  placeholder={placeholder("year") || "2019-05-01"}
                  autocomplete="off"
                />
                {#if editor.errors.year}<span class="problem" role="alert">{t(editor.errors.year)}</span>{/if}
              </label>
              <label class="field" class:touched={editor.touched.composer}>
                <span class="label">{t("tagEditor.field.composer")}</span>
                <input
                  value={values.composer}
                  oninput={(event) => onText("composer", event)}
                  placeholder={placeholder("composer")}
                  autocomplete="off"
                  spellcheck="false"
                />
              </label>
              <label class="check" class:touched={editor.touched.compilation}>
                <input
                  type="checkbox"
                  checked={values.compilation}
                  indeterminate={mixed("compilation")}
                  onchange={(event) => editor.setCompilation(event.currentTarget.checked)}
                />
                <span>{t("tagEditor.field.compilation")}</span>
              </label>
              <label class="field" class:touched={editor.touched.comment}>
                <span class="label">{t("tagEditor.field.comment")}</span>
                <textarea
                  rows="3"
                  value={values.comment}
                  oninput={(event) => onText("comment", event)}
                  placeholder={placeholder("comment")}
                ></textarea>
              </label>
            </div>
          </fieldset>

          {#if editor.files.length > 1 || editor.files.some((file) => !file.editable)}
            <details class="files" open={editor.files.some((file) => !file.editable)}>
              <summary>{t("tagEditor.files", { count: editor.files.length })}</summary>
              <ul>
                {#each editor.files as file (file.ref)}
                  <li class:off={!file.editable}>
                    <span class="file">{file.file_name ?? file.ref}</span>
                    {#if !file.editable}<span class="why">{reasonText(file)}</span>{/if}
                  </li>
                {/each}
              </ul>
            </details>
          {/if}

          {#if saving && progress}
            <p class="status" role="status" aria-live="polite">
              {progress.waiting
                ? t("tagEditor.waiting")
                : t("tagEditor.saving", { done: Math.min(progress.done + 1, progress.total), total: progress.total })}
            </p>
          {:else if editor.jobError !== ""}
            <p class="status error" role="alert">{jobErrorText(editor.jobError)}</p>
          {:else if editable.length === 0}
            <p class="status muted">{t("tagEditor.nothingEditable")}</p>
          {/if}

          <p class="actions">
            <button type="button" onclick={() => editor.close()} disabled={saving}>{t("common.cancel")}</button>
            <button type="submit" disabled={!editor.canSave}>{t("common.save")}</button>
          </p>
        </form>
      {/if}
    </div>
  </Modal>
{/if}

<style>
  .editor {
    width: min(720px, 86vw);
  }
  .body {
    display: grid;
    grid-template-columns: 180px minmax(0, 1fr);
    gap: 16px;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  @media (max-width: 620px) {
    .body {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .cover-panel,
  .fields {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  .art {
    display: grid;
    place-items: center;
    width: 160px;
    height: 160px;
    overflow: hidden;
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text-muted);
  }
  .art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .cover-note,
  .warn,
  .status,
  .problem {
    margin: 0;
    font-size: 12px;
  }
  .warn {
    color: var(--text);
  }
  .cover-actions {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
  }
  .cover-actions button,
  .helper,
  .failures button,
  .actions button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .field {
    display: grid;
    gap: 4px;
    min-width: 0;
  }
  .label {
    color: var(--text-muted);
    font-size: 12px;
  }
  .field.touched .label {
    color: var(--accent);
  }
  input:not([type="checkbox"]),
  textarea {
    width: 100%;
    min-width: 0;
    padding: 7px 8px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text);
    font: inherit;
  }
  textarea {
    resize: vertical;
  }
  input.invalid,
  .field.invalid input,
  .field.invalid .chips {
    border-color: var(--danger);
  }
  .problem,
  .error {
    color: var(--danger);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    padding: 4px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
  }
  .chips input {
    flex: 1 1 120px;
    width: auto;
    padding: 3px 4px;
    border: 0;
    background: transparent;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 4px 2px 8px;
    border-radius: 999px;
    background: var(--surface-3);
    font-size: 13px;
  }
  .chip button {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    color: var(--text-muted);
  }
  .chip button:hover {
    color: var(--text);
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }
  .numbers {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .of {
    color: var(--text-muted);
    font-size: 12px;
  }
  .helper {
    justify-self: start;
    padding: 2px 0;
    color: var(--text-muted);
    font-size: 12px;
  }
  .helper[aria-pressed="true"] {
    color: var(--accent);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .check.touched span {
    color: var(--accent);
  }
  .files {
    margin-top: 12px;
    font-size: 13px;
  }
  .files summary {
    cursor: pointer;
    color: var(--text-muted);
  }
  .files ul,
  .failures {
    max-height: 160px;
    margin: 6px 0 0;
    padding: 0;
    overflow: auto;
    list-style: none;
  }
  .files li,
  .failures li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 10px;
    padding: 3px 0;
  }
  .file {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }
  .off .file {
    color: var(--text-muted);
  }
  .why {
    color: var(--text-muted);
    font-size: 12px;
  }
  .summary {
    margin: 0 0 8px;
    font-weight: 600;
  }
  .status {
    margin-top: 10px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin: 12px 0 0;
  }
</style>
