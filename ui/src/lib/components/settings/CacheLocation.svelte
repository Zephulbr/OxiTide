<script lang="ts">
  import { tick } from "svelte";
  import { api, type CacheStatus } from "../../api";
  import { errorMessage } from "../../errors";
  import { t } from "../../i18n.svelte";
  import Button from "./Button.svelte";
  import Notice from "./Notice.svelte";

  /// Settings → Storage → Cache location (issue #24): the folder in use, and
  /// a field to move it. The backend checks the folder and saves it for the
  /// next start (the open cache keeps serving until then); before this the
  /// only way was editing config.toml by hand.
  let {
    status,
    onsaved,
  }: {
    status: CacheStatus;
    /// Re-read the cache status after a save.
    onsaved: () => void;
  } = $props();

  let editing = $state(false);
  let draft = $state("");
  let problem = $state("");
  let saving = $state(false);
  let field = $state<HTMLInputElement | null>(null);

  /// The backend's codes (`set_cache_dir`), worded; anything else (a failed
  /// config save) goes through the shared error copy.
  function describe(error: unknown): string {
    const code = String(error);
    if (code === "relative") return t("settings.cacheLocation.errorRelative");
    if (code === "unusable") return t("settings.cacheLocation.errorUnusable");
    return errorMessage(error);
  }

  async function edit() {
    draft = status.configured_dir || status.dir;
    problem = "";
    editing = true;
    await tick();
    field?.select();
  }

  function cancel() {
    editing = false;
    problem = "";
  }

  async function save(dir: string) {
    saving = true;
    problem = "";
    try {
      await api.setCacheDir(dir);
      editing = false;
      onsaved();
    } catch (e) {
      problem = describe(e);
    } finally {
      saving = false;
    }
  }

  /// The system folder picker; a chosen folder is saved (and checked) like a
  /// typed one. Cancelling changes nothing.
  async function browse() {
    problem = "";
    let dir: string | null;
    try {
      dir = await api.pickCacheDir();
    } catch (e) {
      problem = errorMessage(e);
      return;
    }
    if (dir !== null) await save(dir);
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (draft.trim() === "") {
      problem = t("settings.cacheLocation.errorEmpty");
      return;
    }
    void save(draft);
  }
</script>

{#if editing}
  <form class="edit" onsubmit={submit}>
    <input
      bind:this={field}
      class="search-input"
      spellcheck="false"
      autocomplete="off"
      aria-label={t("settings.cacheLocation.field")}
      aria-invalid={problem !== ""}
      placeholder={t("settings.cacheLocation.placeholder")}
      bind:value={draft}
      onkeydown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          cancel();
        }
      }}
    />
    <Button variant="primary" type="submit" disabled={saving}>{t("settings.apply")}</Button>
    <Button onclick={cancel} disabled={saving}>{t("common.cancel")}</Button>
  </form>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
{:else}
  <div class="current">
    <code class="path">{status.dir}</code>
    <Button icon="folder" onclick={() => void browse()} disabled={saving}>
      {t("settings.cacheLocation.browse")}
    </Button>
    <Button icon="pencil" onclick={edit}>{t("settings.cacheLocation.change")}</Button>
    {#if status.configured_dir}
      <Button icon="undo-2" onclick={() => void save("")} disabled={saving}>
        {t("settings.cacheLocation.useDefault")}
      </Button>
    {/if}
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
{/if}
{#if status.restart_pending}
  <div class="pending">
    <Notice>
      {status.configured_dir
        ? t("settings.cacheLocation.pending", { dir: status.configured_dir })
        : t("settings.cacheLocation.pendingDefault")}
    </Notice>
  </div>
{/if}

<style>
  .edit,
  .current {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .edit input {
    flex: 1 1 260px;
    min-width: 0;
    padding: 8px 12px;
    font-size: 13px;
  }
  .path {
    flex: 1 1 260px;
    min-width: 0;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-1);
    color: var(--text-muted);
    font-size: 12.5px;
    overflow-wrap: anywhere;
    user-select: all;
  }
  .problem {
    margin: 6px 0 0;
    color: var(--danger);
    font-size: 12.5px;
  }
  .pending {
    margin-top: 8px;
  }
</style>
