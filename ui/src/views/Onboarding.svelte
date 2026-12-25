<script lang="ts">
  import { untrack } from "svelte";
  import { api, type LocalRootDto, type SourceInfo } from "../lib/api";
  import { errorMessage } from "../lib/errors";
  import { t } from "../lib/i18n.svelte";
  import {
    canContinueChoice,
    enablementChanges,
    firstStep,
    nextStep,
    previousStep,
    SETUP_SOURCES,
    type SetupSource,
    type SetupStep,
  } from "../lib/onboarding";
  import LocalFolderList from "../lib/components/LocalFolderList.svelte";
  import TidalSignInForm from "../lib/components/TidalSignInForm.svelte";
  import Toggle from "../lib/components/settings/Toggle.svelte";
  import Icon from "../lib/components/Icon.svelte";
  /// First-run setup (V2-D37): choose the sources, one step per chosen source, then Done.
  /// Finishing writes `[ui] onboarded` (`finish_onboarding`) and hands over to the app.
  let {
    sources,
    tidalSignedIn,
    authError = "",
    onTidalSignedIn,
    onSources,
    onDone,
  }: {
    sources: readonly Pick<SourceInfo, "key" | "state">[];
    tidalSignedIn: boolean;
    authError?: string;
    onTidalSignedIn: () => void;
    onSources: (next: SourceInfo[]) => void;
    onDone: () => void;
  } = $props();

  // A source is on when the registry reports it enabled: the same rule the backend uses.
  function enabledIn(source: SetupSource): boolean {
    const info = sources.find((candidate) => candidate.key === source);
    return info !== undefined && info.state !== "disabled";
  }

  let chosen = $state<SetupSource[]>(untrack(() => SETUP_SOURCES.filter(enabledIn)));
  let step = $state<SetupStep>({ kind: "choose" });
  let localStarted = $state(false);
  let folders = $state<LocalRootDto[]>([]);
  let busy = $state(false);
  let error = $state("");
  let heading = $state<HTMLElement | null>(null);

  // Each step's heading takes the focus, so keyboard users land on the new step.
  $effect(() => {
    heading?.focus();
  });

  function nameOf(source: SetupSource): string {
    return source === "tidal" ? t("onboarding.tidalName") : t("onboarding.localName");
  }

  function describe(source: SetupSource): string {
    return source === "tidal" ? t("onboarding.tidalDesc") : t("onboarding.localDesc");
  }

  function setChosen(source: SetupSource, on: boolean) {
    chosen = on
      ? SETUP_SOURCES.filter((candidate) => candidate === source || chosen.includes(candidate))
      : chosen.filter((candidate) => candidate !== source);
  }

  function go(next: SetupStep) {
    error = "";
    step = next;
    if (next.kind === "source" && next.source === "local") void refreshFolders();
  }

  async function refreshFolders() {
    try {
      folders = await api.localRoots();
    } catch (e) {
      error = errorMessage(e);
    }
  }

  // Sources switch on before any switches off, so the last enabled one is never refused.
  async function continueFromChoose() {
    busy = true;
    error = "";
    try {
      const enabled = { tidal: enabledIn("tidal"), local: enabledIn("local") };
      for (const change of enablementChanges(chosen, enabled)) {
        onSources(await api.setSourceEnabled(change.source, change.enabled));
      }
      go(firstStep(chosen));
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  function advance() {
    go(nextStep({ chosen, done: { tidal: tidalSignedIn, local: localStarted } }, step));
  }

  function startLocal() {
    localStarted = true;
    advance();
  }

  async function addFolder() {
    busy = true;
    error = "";
    try {
      const added = await api.localAddFolder();
      if (added !== null) folders = await api.localRoots();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  async function finish() {
    busy = true;
    error = "";
    try {
      await api.finishOnboarding();
      onDone();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="onboarding">
  <section class="card lit">
    {#if step.kind === "choose"}
      <h1 tabindex="-1" bind:this={heading}>{t("onboarding.title")}</h1>
      <p class="intro">{t("onboarding.chooseIntro")}</p>
      <div class="choices">
        {#each SETUP_SOURCES as source (source)}
          <label class="choice" class:on={chosen.includes(source)}>
            <span class="copy">
              <strong>{nameOf(source)}</strong>
              <span class="muted">{describe(source)}</span>
            </span>
            <Toggle
              checked={chosen.includes(source)}
              label={nameOf(source)}
              onchange={(on) => setChosen(source, on)}
            />
          </label>
        {/each}
      </div>
      {#if !canContinueChoice(chosen)}<p class="muted">{t("onboarding.chooseNone")}</p>{/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <div class="actions">
        <span></span>
        <button class="primary" onclick={continueFromChoose} disabled={busy || !canContinueChoice(chosen)}>
          {t("onboarding.continue")}
        </button>
      </div>
    {:else if step.kind === "source" && step.source === "tidal"}
      <h1 tabindex="-1" bind:this={heading}>{t("login.title")}</h1>
      {#if tidalSignedIn}
        <p class="status" role="status">
          <Icon name="circle-check" size={16} />
          {t("onboarding.tidalSignedIn")}
        </p>
      {:else}
        <p class="intro">{t("login.intro")}</p>
        <TidalSignInForm onLogin={onTidalSignedIn} {authError} />
      {/if}
      <div class="actions">
        <button class="secondary" onclick={() => go(previousStep(chosen, step))}>{t("onboarding.back")}</button>
        {#if tidalSignedIn}
          <button class="primary" onclick={advance}>{t("onboarding.continue")}</button>
        {:else}
          <button class="secondary" onclick={advance}>{t("onboarding.skip")}</button>
        {/if}
      </div>
    {:else if step.kind === "source"}
      <h1 tabindex="-1" bind:this={heading}>{t("onboarding.localTitle")}</h1>
      <p class="intro">{t("onboarding.localIntro")}</p>
      <div class="folders-head">
        <button class="secondary" onclick={addFolder} disabled={busy}>{t("onboarding.addFolder")}</button>
      </div>
      <LocalFolderList roots={folders} />
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="secondary" onclick={() => go(previousStep(chosen, step))}>{t("onboarding.back")}</button>
        <span class="end">
          <button class="secondary" onclick={advance}>{t("onboarding.skip")}</button>
          <button class="primary" onclick={startLocal} disabled={busy || folders.length === 0}>
            {t("onboarding.start")}
          </button>
        </span>
      </div>
    {:else}
      <h1 tabindex="-1" bind:this={heading}>{t("onboarding.doneTitle")}</h1>
      <p class="intro">{t("onboarding.doneBody")}</p>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="secondary" onclick={() => go(previousStep(chosen, step))}>{t("onboarding.back")}</button>
        <button class="primary" onclick={finish} disabled={busy}>{t("common.done")}</button>
      </div>
    {/if}
  </section>
</div>

<style>
  /* Its own scroller, like the login: the folder list can outgrow a short window. */
  .onboarding {
    height: 100%;
    overflow-y: auto;
    display: grid;
    place-items: center;
    padding: 24px;
  }
  .card {
    width: min(560px, 100%);
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 28px;
    border-radius: var(--radius-card);
    box-shadow: 0 18px 48px rgb(var(--drop-ink) / calc(0.35 * var(--drop-depth)));
  }
  h1 {
    margin: 0;
    font-size: 26px;
  }
  h1:focus {
    outline: none;
  }
  .intro,
  .status {
    margin: 0;
    line-height: 1.5;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text);
  }
  .status :global(svg) {
    color: var(--success);
  }
  .choices {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  /* A card is one label: its text and its switch. The selected card takes the accent
     ring and wash, as the output device list's selected row does. */
  .choice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 14px 16px;
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    background: var(--surface-2);
    cursor: pointer;
  }
  .choice.on {
    border-color: color-mix(in srgb, var(--accent) 45%, transparent);
    background: color-mix(in srgb, var(--accent) 7%, var(--surface-2));
  }
  .copy {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .muted {
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.5;
  }
  .folders-head {
    display: flex;
  }
  .actions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .end {
    display: flex;
    gap: 10px;
  }
  .primary {
    padding: 10px 18px;
    border-radius: var(--radius-control);
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }
  .primary:not(:disabled):hover {
    filter: brightness(1.06);
  }
  .primary:disabled {
    opacity: 0.5;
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
  .error {
    margin: 0;
    color: var(--danger);
  }
</style>
