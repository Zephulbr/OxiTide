<script lang="ts">
  import { api } from "../api";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import Loading from "./Loading.svelte";
  import KeyringNotice from "./KeyringNotice.svelte";
  import { t } from "../i18n.svelte";
  /// The sign-in controls: the browser button, the paste-back fallback and the error
  /// line. The full-screen login, the inline sign-in and onboarding all show this one form.
  let {
    onLogin,
    authError = "",
  }: { onLogin: () => void; authError?: string } = $props();
  let url = $state("");
  let redirect = $state("");
  let error = $state("");
  let busy = $state(false);
  let waiting = $state(false);
  let showFallback = $state(false);
  // A preview build registers no `tidal://` scheme (V2-D4): the browser's redirect cannot
  // come back, so it signs in by paste-back only. Until the answer comes, the browser
  // button shows, as in a release build.
  let deepLink = $state(true);

  $effect(() => {
    Promise.resolve()
      .then(() => api.authDeepLinkAvailable())
      .then((available) => (deepLink = available !== false))
      .catch(() => {});
  });

  // A deep-link failure arrives while we are still "waiting": drop back to the
  // idle screen so the message and the retry button are both reachable.
  $effect(() => {
    if (authError) waiting = false;
  });

  async function begin(mode: "deep" | "paste") {
    error = "";
    busy = true;
    try {
      const prompt = await api.authBegin(mode);
      url = prompt.url;
      waiting = mode === "deep";
      await openUrl(url);
    } catch (e) {
      error = String(e);
      waiting = false;
    } finally {
      busy = false;
    }
  }

  function reset() {
    waiting = false;
    error = "";
  }

  async function complete() {
    error = "";
    busy = true;
    try {
      await api.authComplete(redirect);
      onLogin();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="signin">
  <KeyringNotice />

  {#if deepLink}
    {#if waiting}
      <div class="waiting">
        <Loading label={t("login.waiting")} />
        <button class="secondary" onclick={reset} disabled={busy}>{t("common.cancel")}</button>
      </div>
    {:else}
      <button class="primary" onclick={() => begin("deep")} disabled={busy}>
        {t("login.button")}
      </button>
    {/if}

    <button
      class="link"
      onclick={() => (showFallback = !showFallback)}
      aria-expanded={showFallback}
    >
      {t("login.fallbackToggle")}
    </button>
  {/if}

  {#if showFallback || !deepLink}
    <div class="fallback" class:only={!deepLink}>
      <button class="secondary" onclick={() => begin("paste")} disabled={busy}>
        {t("login.pasteBack")}
      </button>
      {#if url && !waiting}
        <p class="muted">
          {t("login.pasteHint")}
        </p>
      {/if}
      <input placeholder={t("login.pastePlaceholder")} aria-label={t("login.pastePlaceholder")} bind:value={redirect} />
      <button class="secondary" onclick={complete} disabled={busy || !redirect}>
        {t("login.complete")}
      </button>
    </div>
  {/if}

  {#if error || authError}<p class="error">{error || authError}</p>{/if}
</div>

<style>
  .signin {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  .waiting {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .primary {
    padding: 12px 18px;
    border-radius: var(--radius-control);
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
    font-size: 15px;
  }
  .primary:not(:disabled):hover {
    filter: brightness(1.06);
  }
  .secondary {
    padding: 10px 14px;
    border-radius: var(--radius-control);
    background: var(--surface-2);
    border: 1px solid var(--line);
    color: var(--text);
  }
  .secondary:not(:disabled):hover {
    background: var(--surface-3);
  }
  .link {
    align-self: center;
    padding: 4px;
    color: var(--text-muted);
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .link:hover {
    color: var(--text);
  }
  .fallback {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  /* Paste-back is the only way in (a preview build): no toggle above it to divide from. */
  .fallback.only {
    padding-top: 0;
    border-top: none;
  }
  .fallback p {
    margin: 0;
    line-height: 1.5;
  }
  input {
    width: 100%;
    padding: 10px 12px;
    border-radius: var(--radius-control);
    background: var(--surface-2);
    border: 1px solid var(--line);
    color: var(--text);
  }
  .error {
    margin: 0;
    color: var(--danger);
  }
</style>
