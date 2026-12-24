<script lang="ts">
  import { untrack } from "svelte";
  import { fly } from "svelte/transition";
  import { listen } from "@tauri-apps/api/event";
  import { api, SOURCE_CHANGED_EVENT, type NoticesDto, type SourceInfo, type SourceState } from "../api";
  import { appearance } from "../appearance.svelte";
  import { cast, type Cast } from "../cast.svelte";
  import { formatStamp } from "../clock.svelte";
  import { dialogs } from "../dialogs.svelte";
  import { errorMessage } from "../errors";
  import { i18n, t } from "../i18n.svelte";
  import {
    formatMigrationDate,
    joinFileNames,
    MIGRATION_NOTICE_MS,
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
  /// notice (M7-D7) comes first, asked for once per start; with good news it goes away by itself.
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
    /// "Open backups": Settings → Storage, at Backups (T30). The 1.x copy is listed below them.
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

  // The notice's time counts only while it can be read: not under a dialog (Welcome opens over
  // it at this same start), not in a hidden window, and not while it is pointed at or focused.
  let timeLeft = MIGRATION_NOTICE_MS;
  let pointed = $state(false);
  let focused = $state(false);
  let hidden = $state(document.hidden);
  const counting = $derived(
    migrationShown !== null && migrationShown.leaves && !pointed && !focused && !hidden && dialogs.count === 0,
  );
  $effect(() => {
    if (!counting) return;
    const from = performance.now();
    // Nobody asked for this dismissal, so a refusal is not reported: the next start shows it again.
    const timer = setTimeout(() => void migration.dismiss().catch(() => {}), timeLeft);
    return () => {
      clearTimeout(timer);
      timeLeft -= performance.now() - from;
    };
  });

  function openCopy(leaves: boolean) {
    onOpenBackups();
    // It has done its job; bad news stays until it is closed.
    if (leaves) dismissMigration();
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

<svelte:document onvisibilitychange={() => (hidden = document.hidden)} />

<!-- Always here (empty, it takes no room), so the last notice can fade out. -->
<section class="notices">
  <!-- A device left playing comes first: it is playing now. -->
  {#if casting.offer !== null}
    <CastReattachBanner device={casting.offer} onanswer={(reconnect) => void casting.reattach(reconnect)} />
  {/if}
  {#if migrationShown}
    {@const view = migrationShown}
    <div
      class="notice {view.tone}"
      role={view.tone === "warning" ? "alert" : "status"}
      onpointerenter={() => (pointed = true)}
      onpointerleave={() => (pointed = false)}
      onfocusin={() => (focused = true)}
      onfocusout={() => (focused = false)}
      out:fly={{ y: -8, duration: appearance.reducedMotion ? 0 : 240 }}
    >
      <Icon name={view.tone === "warning" ? "alert-triangle" : "info"} size={16} />
      <div class="body">
        <p>{t(view.key, view.params)}</p>
        {#if view.skipped}
          <p>{t("notices.migrationSkipped", { files: view.skipped })}</p>
        {/if}
        {#if view.copy}
          <p class="actions">
            <button class="link" onclick={() => openCopy(view.leaves)}>{t("notices.openBackups")}</button>
          </p>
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
  /* The toasts' glass (ToastHost): the page behind is blurred, and the tone is the icon's alone. */
  .notice {
    --tone: var(--text-muted);
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 10px 10px 12px;
    border: 1px solid transparent;
    border-radius: var(--radius-control);
    background:
      linear-gradient(var(--surface-3), var(--surface-3)) padding-box,
      var(--edge-lit) border-box;
    backdrop-filter: blur(var(--glass-blur)) var(--glass-frost,);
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
    background: color-mix(in srgb, var(--text) 10%, transparent);
  }
  .error {
    margin: 0;
    color: var(--danger);
    font-size: 13px;
  }
</style>
