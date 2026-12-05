<script lang="ts">
  import type { LocalTags } from "../api";
  import { formatSize as formatBytes } from "../localFormat";
  import { t } from "../i18n.svelte";
  import { failureText, jobErrorText } from "../tagFailure";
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
  <Modal {title} wide onclose={() => editor.close()}>
    <div class="editor">
      {#if phase === "reading"}
        <p class="status muted">{t("tagEditor.reading")}</p>
      {:else if editor.readError !== ""}
        <div class="scroll">
          <p class="status error" role="alert">{editor.readError}</p>
        </div>
        <footer class="footer">
          <div class="actions">
            <button type="button" class="secondary" onclick={() => editor.close()}>{t("common.close")}</button>
          </div>
        </footer>
      {:else if phase === "report"}
        <div class="scroll">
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
                      class="quiet"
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
        </div>
        <footer class="footer">
          <div class="actions">
            {#if retryable}
              <button type="button" class="secondary" onclick={() => void editor.retry()}>
                <Icon name="refresh-cw" size={14} />{t("tagEditor.retryFailed")}
              </button>
            {/if}
            <button type="button" class="primary" onclick={() => editor.close()}>{t("common.close")}</button>
          </div>
        </footer>
      {:else}
        <form
          class="form"
          onsubmit={(event) => {
            event.preventDefault();
            void editor.save();
          }}
        >
          <div class="scroll">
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
                <button type="button" class="quiet" onclick={() => void editor.pickCover()}>
                  <Icon name="image" size={14} />{t("tagEditor.cover.replace")}
                </button>
                <button type="button" class="quiet" onclick={() => editor.useFolderCover()}>
                  <Icon name="folder" size={14} />{t("tagEditor.cover.useFolder")}
                </button>
                <button type="button" class="quiet" onclick={() => editor.removeCover()}>
                  <Icon name="trash-2" size={14} />{t("tagEditor.cover.remove")}
                </button>
                {#if cover.kind !== "untouched"}
                  <button type="button" class="quiet" onclick={() => editor.keepCover()}>
                    <Icon name="undo-2" size={14} />{t("common.undo")}
                  </button>
                {/if}
              </div>
            </div>

            <div class="fields">
              {#if single}
                <label class="field wide" class:touched={editor.touched.title}>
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
                <div class="field wide" class:touched={editor.touched[key]} class:invalid={editor.errors[key]}>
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
              <label class="check wide" class:touched={editor.touched.compilation}>
                <input
                  type="checkbox"
                  checked={values.compilation}
                  indeterminate={mixed("compilation")}
                  onchange={(event) => editor.setCompilation(event.currentTarget.checked)}
                />
                <span>{t("tagEditor.field.compilation")}</span>
              </label>
              <label class="field wide" class:touched={editor.touched.comment}>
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
          </div>

          <footer class="footer">
            <div class="state">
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
            </div>
            <div class="actions">
              <button type="button" class="secondary" onclick={() => editor.close()} disabled={saving}>{t("common.cancel")}</button>
              <button type="submit" class="primary" disabled={!editor.canSave}>{t("common.save")}</button>
            </div>
          </footer>
        </form>
      {/if}
    </div>
  </Modal>
{/if}

<style>
  /* The panel is the wide shared modal: the header and the footer stay put, the form
     scrolls between them, and nothing is ever wider than the panel. */
  .editor,
  .form {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .scroll {
    flex: 1 1 auto;
    min-height: 0;
    margin-right: -8px;
    padding-right: 8px;
    overflow-x: hidden;
    overflow-y: auto;
    container-type: inline-size;
  }
  .body {
    display: grid;
    grid-template-columns: 168px minmax(0, 1fr);
    gap: 24px;
    min-width: 0;
    margin: 0;
    padding: 2px 2px 4px;
    border: 0;
  }

  /* Cover column. */
  .cover-panel {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .art {
    display: grid;
    place-items: center;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text-muted);
  }
  .art img,
  .art :global(img) {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .cover-actions {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-top: 2px;
  }
  .quiet {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 5px 8px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 13px;
    text-align: left;
    transition:
      background var(--dur-state) var(--ease-enter),
      color var(--dur-state) var(--ease-enter);
  }
  .quiet:hover:not(:disabled) {
    background: var(--surface-2);
    color: var(--text);
  }
  .cover-actions .quiet {
    width: 100%;
  }

  /* Fields: two columns, the long ones across both. */
  .fields {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    align-content: start;
    gap: 14px 16px;
    min-width: 0;
  }
  .wide {
    grid-column: 1 / -1;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .label {
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 500;
  }
  .field.touched .label {
    color: var(--accent);
  }
  input:not([type="checkbox"]),
  textarea,
  .chips {
    width: 100%;
    min-width: 0;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    color: var(--text);
    font: inherit;
    font-size: 14px;
    transition: border-color var(--dur-state) var(--ease-enter);
  }
  input:not([type="checkbox"]),
  textarea {
    padding: 8px 10px;
  }
  input:not([type="checkbox"]):hover,
  textarea:hover,
  .chips:hover {
    border-color: color-mix(in srgb, var(--text) 24%, var(--line));
  }
  input:not([type="checkbox"]):focus-visible,
  textarea:focus-visible,
  .chips:focus-within {
    border-color: var(--accent);
    outline: 1px solid var(--accent);
    outline-offset: -1px;
  }
  input::placeholder,
  textarea::placeholder {
    color: color-mix(in srgb, var(--text-muted) 75%, transparent);
  }
  textarea {
    min-height: 68px;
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
    gap: 6px;
    min-height: 38px;
    padding: 4px 6px;
  }
  .chips input,
  .chips input:hover,
  .chips input:focus-visible {
    flex: 1 1 120px;
    width: auto;
    padding: 4px;
    border: 0;
    outline: none;
    background: transparent;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    max-width: 100%;
    padding: 3px 3px 3px 10px;
    border-radius: 999px;
    background: var(--surface-3);
    font-size: 13px;
    line-height: 18px;
  }
  .chip button {
    display: grid;
    flex: none;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    color: var(--text-muted);
  }
  .chip button:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .numbers {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .numbers input {
    flex: 1 1 0;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
  .of {
    flex: none;
    color: var(--text-muted);
    font-size: 12px;
  }
  .helper {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    align-self: flex-start;
    padding: 2px 0;
    color: var(--text-muted);
    font-size: 12px;
  }
  .helper:hover,
  .helper[aria-pressed="true"] {
    color: var(--accent);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 2px 0;
    cursor: pointer;
  }
  .check input {
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
  }
  .check.touched span {
    color: var(--accent);
  }

  /* Notes and lists. */
  .cover-note,
  .warn,
  .status,
  .problem {
    margin: 0;
    font-size: 12px;
    line-height: 1.4;
  }
  .warn {
    color: var(--text);
  }
  .files {
    margin-top: 16px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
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
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

  /* Footer: what the job is doing on the left, the buttons on the right. */
  .footer {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px 16px;
    margin-top: 16px;
    padding-top: 14px;
    border-top: 1px solid var(--line);
  }
  .state {
    flex: 1 1 200px;
    min-width: 0;
  }
  .state:empty {
    display: none;
  }
  .actions {
    display: flex;
    gap: 8px;
    margin-left: auto;
  }
  .actions button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 8px 18px;
    border-radius: var(--radius-control);
    font-weight: 600;
  }
  .secondary {
    border: 1px solid var(--line);
    background: var(--surface-2);
    color: var(--text-muted);
  }
  .secondary:hover:not(:disabled) {
    color: var(--text);
  }
  .primary {
    border: 1px solid transparent;
    background: var(--accent);
    color: var(--on-accent);
  }
  .primary:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 86%, var(--text));
  }
  .actions button:disabled {
    cursor: default;
    opacity: 0.5;
  }

  /* Narrower panels: the cover beside its buttons above the fields, then one column. */
  @container (max-width: 600px) {
    .body {
      grid-template-columns: minmax(0, 1fr);
      gap: 16px;
    }
    .cover-panel {
      display: grid;
      grid-template-columns: 112px minmax(0, 1fr);
      gap: 4px 14px;
      align-items: start;
    }
    .cover-panel > .label {
      grid-column: 1 / -1;
    }
    .art {
      grid-row: span 4;
    }
  }
  @container (max-width: 420px) {
    .fields {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>

