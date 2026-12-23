<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, type BackupChoice, type BackupOrigin, type RestorePlanDto } from "../../api";
  import {
    choiceOf,
    dayText,
    isOld,
    missingPlaylists,
    partRows,
    rollbackItems,
    rollbackSentences,
    whenText,
    type PartKey,
  } from "../../backups";
  import { errorMessage } from "../../errors";
  import { t } from "../../i18n.svelte";
  import { libraryErrorMessage } from "../../localLibrary";
  import type { Toasts } from "../../toasts.svelte";
  import DialogFooter from "../DialogFooter.svelte";
  import Icon, { type IconName } from "../Icon.svelte";
  import Loading from "../Loading.svelte";
  import Modal from "../Modal.svelte";
  import OxitidePlaylistCover from "../OxitidePlaylistCover.svelte";
  import Button from "./Button.svelte";
  import Notice from "./Notice.svelte";

  /// Restoring a backup, or bringing in 1.x data (BK-D7 to BK-D12), in one dialog with three
  /// steps: *undo* for a set taken before a playlist was deleted, the *list* with one tick per
  /// part, and *all*, the confirmation of *Put everything back*, which ignores the ticks. What
  /// each line says is worked out by the backend against the data as it is now.
  let {
    origin,
    createdAt,
    list = false,
    library = false,
    toasts,
    onclose,
    ondone,
  }: {
    origin: BackupOrigin;
    createdAt: string | null;
    /// Opens on the list even for a set that could undo a deletion.
    list?: boolean;
    /// *Playlists and favorites* starts ticked (the caller asked for them).
    library?: boolean;
    toasts: Toasts;
    onclose: () => void;
    /// Something was brought back while the app runs.
    ondone: () => void;
  } = $props();

  /// One dialog is about one backup. Its caller lets go of that as it closes, so it is read
  /// once here, not through the props.
  const from = untrack(() => ({ ...origin }));
  const madeAt = untrack(() => createdAt);

  let plan = $state.raw<RestorePlanDto | null>(null);
  let loadError = $state("");
  let step = $state<"undo" | "list" | "all">("list");
  let ticks = $state.raw<ReadonlySet<PartKey>>(new Set());
  let picked = $state.raw<ReadonlySet<string>>(new Set());
  let moreOpen = $state(false);
  let busy = $state(false);
  let error = $state("");
  let body = $state<HTMLDivElement | null>(null);

  const old = isOld(from);
  const day = $derived(dayText(madeAt));
  const rows = $derived(plan === null ? [] : partRows(plan, old));
  const missing = $derived(plan === null ? [] : missingPlaylists(plan));
  const nothing = $derived(rows.every((row) => !row.offered));
  const restarts = $derived(rows.some((row) => row.restarts && ticks.has(row.key)));
  /// *Playlists and favorites* with every playlist unticked and no favorite to bring back.
  const empty = $derived.by(() => {
    if (ticks.size === 0) return true;
    const favorites = plan?.library.state === "differs" && plan.library.favorites > 0;
    return ticks.size === 1 && ticks.has("library") && picked.size === 0 && !favorites;
  });
  const title = $derived.by(() => {
    if (step === "undo" && plan?.subject) return t("backups.undo.title", { name: plan.subject.name });
    if (step === "all") return t("backups.all.confirmTitle", { day });
    return old ? t("backups.bringIn.title") : t("backups.restore.title", { when: whenText(madeAt) });
  });
  const chip = $derived<IconName>(step === "all" ? "alert-triangle" : old ? "folder-input" : "rotate-ccw");

  async function load() {
    try {
      const answer = await api.libraryRestorePlan(from);
      plan = answer;
      loadError = "";
      picked = new Set(missingPlaylists(answer).map((playlist) => playlist.id));
      if (library && answer.library.state === "differs") ticks = new Set(["library"]);
      if (!list && answer.subject && answer.subject.place !== "here") step = "undo";
    } catch (e) {
      loadError = libraryErrorMessage(errorMessage(e));
    }
  }
  $effect(() => {
    untrack(() => void load());
  });

  /// The control that was pressed goes with its step, so the focus moves to the new step's text.
  async function go(next: typeof step) {
    step = next;
    error = "";
    await tick();
    body?.focus();
  }

  function toggle(key: PartKey) {
    const next = new Set(ticks);
    if (!next.delete(key)) next.add(key);
    ticks = next;
  }

  function pick(id: string) {
    const next = new Set(picked);
    if (!next.delete(id)) next.add(id);
    picked = next;
  }

  /// Escape and a click outside do not close it while it works.
  function close() {
    if (!busy) onclose();
  }

  async function run(work: () => Promise<void>, done: string) {
    busy = true;
    error = "";
    try {
      // With a restart among it, this does not answer.
      await work();
      toasts.show(done, { severity: "success" });
      ondone();
      onclose();
    } catch (e) {
      error = libraryErrorMessage(errorMessage(e));
    } finally {
      busy = false;
    }
  }

  function restore() {
    const choice = choiceOf(ticks, picked);
    void run(() => api.libraryRestoreParts(from, choice), t("backups.restore.done"));
  }

  function undo() {
    const subject = plan?.subject;
    if (!subject) return;
    const only: BackupChoice = {
      playlists: [subject.id],
      favorites: false,
      history: false,
      queue: false,
      settings: false,
      sources: false,
    };
    void run(
      () => api.libraryRestoreParts(from, only),
      t("backups.undo.done", { name: subject.name }),
    );
  }

  const askId = $props.id();
</script>

<Modal {title} icon={chip} form width={560} onclose={close}>
  <div class="content" tabindex="-1" bind:this={body} aria-busy={busy}>
    {#if loadError}
      <Notice kind="warning">{loadError}</Notice>
    {:else if plan === null}
      <Loading />
    {:else if step === "undo" && plan.subject}
      {@const subject = plan.subject}
      <div class="one">
        <span class="cover"><OxitidePlaylistCover arts={subject.covers} size={160} radius={6} /></span>
        <div>
          <b>{subject.name}</b>
          <span>
            {subject.place === "deleted" && subject.deleted_at !== null
              ? t("backups.undo.deletedOn", { count: subject.count, when: whenText(subject.deleted_at) })
              : t("common.trackCount", { count: subject.count })}
          </span>
        </div>
      </div>
      <p>{subject.place === "deleted" ? t("backups.undo.fromDeleted") : t("backups.undo.text")}</p>
      <div class="else">
        <Button
          disabled={busy}
          onclick={() => {
            if (plan?.library.state === "differs") ticks = new Set(["library"]);
            void go("list");
          }}
        >
          {t("backups.undo.else")}<Icon name="chevron-down" size={15} />
        </Button>
      </div>
    {:else if step === "all" && plan.rollback}
      {@const items = rollbackItems(plan.rollback, day)}
      {#if items.goes.length > 0}
        <p id="{askId}-goes">{t("backups.all.goes")}</p>
        <ul class="list" aria-labelledby="{askId}-goes">
          {#each items.goes as item (item)}
            <li class="item"><span class="mark goes" aria-hidden="true"><Icon name="x" size={14} /></span><span>{item}</span></li>
          {/each}
        </ul>
      {/if}
      {#if items.returns.length > 0}
        <ul class="list" class:after={items.goes.length > 0}>
          {#each items.returns as item (item)}
            <li class="item"><span class="mark returns" aria-hidden="true"><Icon name="rotate-ccw" size={14} /></span><span>{item}</span></li>
          {/each}
        </ul>
      {/if}
      <p class="say"><span class="mark returns" aria-hidden="true"><Icon name="check" size={14} /></span>{t("backups.all.undo")}</p>
    {:else}
      <p id={askId}>{old ? t("backups.bringIn.ask") : t("backups.restore.ask")}</p>
      <div class="list" role="group" aria-labelledby={askId}>
        {#each rows as row (row.key)}
          {#if row.offered}
            <div class="item">
              <input
                type="checkbox"
                id="{askId}-{row.key}"
                aria-describedby="{askId}-{row.key}-text"
                checked={ticks.has(row.key)}
                disabled={busy}
                onchange={() => toggle(row.key)}
              />
              <div class="part">
                <label for="{askId}-{row.key}">
                  <b>{row.title}</b>
                  <span class="text" id="{askId}-{row.key}-text">{row.text}</span>
                </label>
                <!-- Which playlists, once there is a choice to make (BK-D8). -->
                {#if row.key === "library" && ticks.has("library") && missing.length > 1}
                  <div class="picks" role="group" aria-label={row.title}>
                    {#each missing as playlist (playlist.id)}
                      <label>
                        <input
                          type="checkbox"
                          checked={picked.has(playlist.id)}
                          disabled={busy}
                          onchange={() => pick(playlist.id)}
                        />
                        <span class="name">{playlist.name}</span>
                        <span class="text">{t("common.trackCount", { count: playlist.count })}</span>
                      </label>
                    {/each}
                  </div>
                {/if}
              </div>
            </div>
          {:else}
            <div class="item still">
              <span class="mark" aria-hidden="true"><Icon name="minus" size={12} /></span>
              <div class="part"><b>{row.title}</b><span class="text">{row.text}</span></div>
            </div>
          {/if}
        {/each}
      </div>
      {#if nothing && plan.rollback === null}
        <p class="say">
          <span class="mark returns" aria-hidden="true"><Icon name="check" size={14} /></span>
          {old ? t("backups.bringIn.nothing") : t("backups.restore.nothing")}
        </p>
      {/if}
      {#if plan.rollback !== null}
        {#if !moreOpen}
          <button class="link" disabled={busy} onclick={() => (moreOpen = true)}>
            <Icon name="chevron-down" size={14} />{t("backups.all.more")}
          </button>
        {:else}
          <div class="item rollback">
            <span class="mark goes" aria-hidden="true"><Icon name="alert-triangle" size={15} /></span>
            <div class="part">
              <b>{t("backups.all.title", { day })}</b>
              <span class="text">{rollbackSentences(plan.rollback, day).join(" ")}</span>
              <span><Button variant="danger" disabled={busy} onclick={() => void go("all")}>{t("backups.all.open")}</Button></span>
            </div>
          </div>
        {/if}
      {/if}
    {/if}
    {#if error}<Notice kind="warning">{error}</Notice>{/if}
  </div>

  <DialogFooter>
    {#snippet status()}
      <p role="status">
        {#if busy}
          {t("backups.restore.busy")}
        {:else if step === "all"}
          {t("backups.restore.restarts")}
        {:else if step === "list" && !empty}
          {t("backups.restore.backedUp")}{#if restarts}<br />{t("backups.restore.restarts")}{/if}
        {/if}
      </p>
    {/snippet}
    {#if step === "all"}
      <Button disabled={busy} onclick={() => void go("list")}>{t("common.cancel")}</Button>
      <Button
        variant="danger"
        icon="rotate-ccw"
        disabled={busy}
        onclick={() => void run(() => api.libraryRestore(from.name), t("backups.restore.done"))}
      >
        {t("backups.all.do")}
      </Button>
    {:else if step === "undo"}
      <Button disabled={busy} onclick={close}>{t("common.cancel")}</Button>
      <Button variant="primary" icon="rotate-ccw" disabled={busy} onclick={undo}>{t("backups.undo.do")}</Button>
    {:else if plan === null || nothing}
      <Button onclick={close}>{t("common.close")}</Button>
    {:else}
      <Button disabled={busy} onclick={close}>{t("common.cancel")}</Button>
      <Button variant="primary" disabled={busy || empty} onclick={restore}>
        {old ? t("backups.bringIn.do") : t("backups.restore.do")}
      </Button>
    {/if}
  </DialogFooter>
</Modal>

<style>
  .content {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    /* Room for the boxes' focus rings beside the scroll edge. */
    margin: 0 -4px;
    padding: 0 4px;
    outline: none;
  }
  p {
    margin: 0 0 8px;
    color: var(--text-muted);
    line-height: 1.5;
  }
  .list {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .item {
    display: flex;
    align-items: flex-start;
    gap: 11px;
    padding: 10px 2px;
    line-height: 1.45;
  }
  .item + .item,
  .list.after,
  .rollback {
    border-top: 1px solid var(--line);
  }
  .item > input {
    flex: none;
    width: 16px;
    height: 16px;
    margin: 2px 0 0;
  }
  input {
    accent-color: var(--accent);
  }
  .part {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .part > label {
    display: flex;
    flex-direction: column;
    gap: 1px;
    cursor: pointer;
  }
  b {
    font-weight: 600;
  }
  .text {
    color: var(--text-muted);
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }
  .still b {
    color: var(--text-muted);
    font-weight: 550;
  }
  .mark {
    display: grid;
    flex: none;
    place-items: center;
    width: 16px;
    height: 20px;
    color: var(--text-muted);
  }
  .mark.goes {
    color: var(--danger);
  }
  .mark.returns {
    color: var(--success);
  }
  .picks {
    display: grid;
    gap: 4px;
    margin: 8px 0 2px;
  }
  .picks label {
    display: flex;
    align-items: baseline;
    gap: 8px;
    font-size: 13px;
    cursor: pointer;
  }
  .picks input {
    flex: none;
    align-self: center;
    width: 14px;
    height: 14px;
    margin: 0;
  }
  .picks .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .picks .text {
    flex: none;
  }
  .rollback {
    margin-top: 4px;
  }
  .rollback .part {
    gap: 4px;
  }
  .rollback .part > span:last-child {
    margin-top: 4px;
  }
  .say {
    display: flex;
    gap: 11px;
    margin: 10px 0 4px;
    padding: 0 2px;
    color: var(--text);
    font-size: 13px;
  }
  .else {
    margin: 12px 0 4px;
  }
  .link {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin: 6px 0 2px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 13px;
  }
  .link:hover:not(:disabled) {
    color: var(--text);
  }
  .one {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 12px;
  }
  .one > div {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .one b {
    overflow-wrap: anywhere;
  }
  .one div > span {
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .cover {
    flex: none;
    width: 44px;
    height: 44px;
  }
</style>
