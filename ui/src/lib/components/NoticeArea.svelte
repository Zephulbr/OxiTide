<script lang="ts">
  import { untrack } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { api, SOURCE_CHANGED_EVENT, type NoticesDto, type SourceInfo, type SourceState } from "../api";
  import { cast, type Cast } from "../cast.svelte";
  import { formatStamp } from "../clock.svelte";
  import { errorMessage } from "../errors";
  import { i18n, t } from "../i18n.svelte";
  import {
    formatMigrationDate,
    joinFileNames,
    migrationNotice,
    migrationView,
    type MigrationNotice,
  } from "../migrationNotice.svelte";
  import { noticeDismissals as sessionDismissals } from "../noticeDismissals.svelte";
  import { noticeViews, type NoticeView } from "../notices";
  import CastReattachBanner from "./CastReattachBanner.svelte";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";
  import TidalSignInForm from "./TidalSignInForm.svelte";
  /// The notices at the top of the window (V2-D31, V2-D36): fetched at the start and when a
  /// source's state changes, one quiet row each, dismissible. The release build's first-run
  /// notice (M7-D7) comes first, asked for once per start.
  let {
    tidalSignedIn,
    onSignedIn,
    onOpenBackups,
    dismissals = sessionDismissals,
    migration = migrationNotice,
    casting = cast,
  }: {
    tidalSignedIn: boolean;
    onSignedIn: () => void;
    /// The library notice's button: Settings → Storage, at the library's backups (T30).
    onOpenBackups: () => void;
    dismissals?: { readonly ids: ReadonlySet<NoticeView["id"]>; dismiss(id: NoticeView["id"]): void };
    migration?: Pick<MigrationNotice, "notice" | "start" | "dismiss">;
    /// The reattach offer of a cast left playing (TC-D11).
    casting?: Pick<Cast, "offer" | "reattach">;
  } = $props();

  let notices = $state<NoticesDto | null>(null);
  let signInOpen = $state(false);
  let actionError = $state("");

  const views = $derived(notices ? noticeViews(notices, dismissals.ids, formatWhen) : []);
  const migrationShown = $derived(
    migration.notice
      ? migrationView(
          migration.notice,
          (since) => formatMigrationDate(i18n.locale, since),
          (files) => joinFileNames(i18n.locale, files),
        )
      : null,
  );

  // Once per start: the store ignores a second call, so a remount does not ask again.
  $effect(() => {
    untrack(() => migration.start());
  });

  function dismissMigration() {
    actionError = "";
    migration.dismiss().catch((e) => {
      actionError = errorMessage(e);
    });
  }

  // A change can arrive several times in a second (a scan reports progress), so one
  // fetch runs at a time and a change during it is answered by one more fetch.
  let inFlight: Promise<void> | null = null;
  let queued = false;
  function refresh() {
    if (inFlight) {
      queued = true;
      return;
    }
    inFlight = (async () => {
      do {
        queued = false;
        try {
          notices = await api.getNotices();
        } catch {
          // The area keeps what it showed; the next change asks again.
        }
      } while (queued);
    })().finally(() => {
      inFlight = null;
    });
  }

  $effect(() => {
    void tidalSignedIn;
    untrack(() => refresh());
  });

  // Only a change of state can change a notice; a scan's progress reports (several a
  // second) keep the state and are not asked about.
  const lastState = new Map<string, SourceState>();
  $effect(() => {
    const unlisten = listen<SourceInfo>(SOURCE_CHANGED_EVENT, (event) => {
      const { key, state } = event.payload;
      if (lastState.get(key) === state) return;
      lastState.set(key, state);
      refresh();
    });
    return () => {
      unlisten.then((off) => off());
    };
  });

  // A sign-in from anywhere closes the sign-in dialog this area may have opened.
  $effect(() => {
    if (tidalSignedIn) signInOpen = false;
  });

  function formatWhen(rfc3339: string): string {
    const date = new Date(rfc3339);
    if (Number.isNaN(date.getTime())) return rfc3339;
    return formatStamp(i18n.locale, date);
  }

  function dismiss(view: NoticeView) {
    dismissals.dismiss(view.id);
    if (!view.persistent) return;
    api.libraryDismissWarning().catch((e) => {
      actionError = errorMessage(e);
    });
  }

  async function disableTidal() {
    actionError = "";
    try {
      await api.setSourceEnabled("tidal", false);
    } catch (e) {
      actionError = errorMessage(e);
    }
  }
</script>

{#if migrationShown || views.length > 0 || actionError || casting.offer !== null}
  <section class="notices">
    <!-- A device left playing comes first: it is playing now. -->
    {#if casting.offer !== null}
      <CastReattachBanner device={casting.offer} onanswer={(reconnect) => void casting.reattach(reconnect)} />
    {/if}
    {#if migrationShown}
      {@const view = migrationShown}
      <div class="notice {view.tone}" role={view.tone === "warning" ? "alert" : "status"}>
        <Icon name={view.tone === "warning" ? "alert-triangle" : "info"} size={16} />
        <div class="body">
          <p>{t(view.key, view.params)}</p>
          {#if view.folder}
            <p>{t("notices.migrationCopy")}</p>
            <code class="path">{view.folder}</code>
          {/if}
          {#if view.skipped}
            <p>{t("notices.migrationSkipped", { files: view.skipped })}</p>
          {/if}
        </div>
        <button class="dismiss" aria-label={t("notices.dismiss")} onclick={dismissMigration}>
          <Icon name="x" size={14} />
        </button>
      </div>
    {/if}
    {#each views as view (view.id)}
      <div class="notice {view.tone}" role={view.tone === "warning" ? "alert" : "status"}>
        <Icon name={view.tone === "warning" ? "alert-triangle" : "info"} size={16} />
        <div class="body">
          <p>{t(view.key, view.params)}</p>
          {#if view.settings || view.tidal}
            <p class="actions">
              {#if view.settings}
                <button class="link" onclick={onOpenBackups}>{t("notices.openBackups")}</button>
              {/if}
              {#if view.tidal}
                <button class="link" onclick={() => (signInOpen = true)}>{t("notices.signIn")}</button>
                <button class="link" onclick={disableTidal}>{t("notices.disableTidal")}</button>
              {/if}
            </p>
          {/if}
        </div>
        <button class="dismiss" aria-label={t("notices.dismiss")} onclick={() => dismiss(view)}>
          <Icon name="x" size={14} />
        </button>
      </div>
    {/each}
    {#if actionError}<p class="error" role="alert">{actionError}</p>{/if}
  </section>
{/if}

{#if signInOpen}
  <Modal title={t("login.title")} onclose={() => (signInOpen = false)}>
    <TidalSignInForm
      onLogin={() => {
        signInOpen = false;
        onSignedIn();
      }}
    />
  </Modal>
{/if}

<style>
  /* Above the page and under dialogs (Modal is z-index 10). Out of the page's flow, so a
     notice never moves a fill page's height; it sits in the frame above the titles. */
  .notices {
    position: fixed;
    top: calc(var(--titlebar-h, 0px) + 12px);
    left: 50%;
    z-index: 6;
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: min(560px, calc(100vw - 32px));
    transform: translateX(-50%);
  }
  .notice {
    --tone: var(--text-muted);
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 10px 10px 12px;
    border: 1px solid color-mix(in srgb, var(--tone) 40%, transparent);
    border-radius: var(--radius-control);
    background: var(--surface-2);
    box-shadow: var(--shadow-panel);
    color: var(--text);
    font-size: 13px;
    line-height: 1.5;
  }
  .notice.info {
    --tone: var(--accent);
  }
  .notice.warning {
    --tone: var(--warning);
  }
  .notice > :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--tone);
  }
  .body {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .body p {
    margin: 0;
  }
  /* The first-run notice's backup folder: selectable, as Settings shows the cache folder.
     There is no command to open a folder, so the path is the way to find it. */
  .path {
    display: block;
    padding: 6px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--surface-1);
    color: var(--text-muted);
    font-size: 12.5px;
    overflow-wrap: anywhere;
    user-select: all;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
  }
  .link {
    padding: 0;
    color: var(--accent);
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .dismiss {
    flex: none;
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
  }
  .dismiss:hover {
    color: var(--text);
    background: var(--surface-3);
  }
  .error {
    margin: 0;
    color: var(--danger);
    font-size: 13px;
  }
</style>
