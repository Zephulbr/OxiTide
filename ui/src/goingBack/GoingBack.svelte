<script lang="ts">
  // The going-back dialog (1.2.1, spec BK-D1, mock v5): OxiTide 2.0 converted
  // this data, so 1.x asks before it starts. Put back the 1.x copy (or start
  // fresh without one), or quit. No close button and no Escape: the window's
  // own close quits too. Both choices set 2.0's data aside whole first.
  import { onMount, tick } from "svelte";
  import { api, type GoingBack, type GoingBackChoice } from "../lib/api";
  import { i18n, t, tSplit, type MessageKey } from "../lib/i18n.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import Button from "../lib/components/settings/Button.svelte";
  import Notice from "../lib/components/settings/Notice.svelte";

  let info = $state<GoingBack | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let loadFailed = $state(false);
  let actions = $state<HTMLDivElement | null>(null);

  onMount(() => {
    api
      .getGoingBack()
      .then(async (found) => {
        info = found;
        error = found.error;
        await tick();
        actions?.querySelector<HTMLButtonElement>("button.primary")?.focus();
      })
      .catch(() => (loadFailed = true));
  });

  const choice = $derived<GoingBackChoice>(
    info?.resume ?? (info?.has_backup ? "put_back" : "start_fresh"),
  );

  function longDate(at: string | null): string | null {
    if (!at) return null;
    const date = new Date(at);
    if (Number.isNaN(date.getTime())) return null;
    return new Intl.DateTimeFormat(i18n.locale, { dateStyle: "long" }).format(date);
  }

  const convertedOn = $derived(longDate(info?.converted_at ?? null));
  const copiedOn = $derived(longDate(info?.backup_at ?? null));

  const title = $derived(
    info?.resume ? t("goingBack.titleResume") : info?.fresh ? t("goingBack.titleFresh") : t("goingBack.title"),
  );

  /// The opening sentence; `date` is set when it has a date to show bold.
  const lead = $derived.by((): { key: MessageKey; date: string | null } => {
    if (info?.resume) {
      return { key: info.resume === "put_back" ? "goingBack.leadResume" : "goingBack.leadResumeFresh", date: null };
    }
    if (!convertedOn) return { key: "goingBack.leadUndated", date: null };
    return { key: info?.fresh ? "goingBack.leadFresh" : "goingBack.lead", date: convertedOn };
  });

  async function go() {
    if (busy) return;
    busy = true;
    error = null;
    try {
      // The app restarts into 1.x once this resolves.
      await api.goingBackApply(choice);
    } catch (e) {
      error = String(e);
      busy = false;
    }
  }

  function quit() {
    void api.goingBackQuit().catch(() => {});
  }
</script>

{#snippet dated(key: MessageKey, date: string)}
  {@const [before, after] = tSplit(key, "date", { date })}{before}<b>{date}</b>{after}
{/snippet}

<main class="gate" aria-labelledby="going-back-title">
  <header>
    <span class="chip" aria-hidden="true"><Icon name="history" size={16} /></span>
    <h1 id="going-back-title">{info || loadFailed ? title : ""}</h1>
  </header>

  {#if info}
    <div class="body">
      <p>
        {#if lead.date}{@render dated(lead.key, lead.date)}{:else}{t(lead.key)}{/if}
      </p>
      {#if !info.resume}
        {#if info.has_backup}
          <p>{t("goingBack.copyFound")}</p>
          <ul class="steps">
            <li>
              <Icon name="rotate-ccw" size={14} />
              <span>
                {#if copiedOn}{@render dated("goingBack.restores", copiedOn)}{:else}{t("goingBack.restoresUndated")}{/if}
              </span>
            </li>
            <li><Icon name="layers" size={14} /><span>{t("goingBack.setAside")}</span></li>
          </ul>
        {:else}
          {#if !info.fresh}<p>{t("goingBack.noCopy")}</p>{/if}
          <ul class="steps">
            <li><Icon name="sparkles" size={14} /><span>{t("goingBack.startsFresh")}</span></li>
            <li><Icon name="layers" size={14} /><span>{t("goingBack.setAside")}</span></li>
          </ul>
          <Notice>{t("goingBack.tidalStays")}</Notice>
        {/if}
      {/if}
      {#if error}
        <Notice kind="warning">
          {t("goingBack.failed")}
          <code class="detail">{error}</code>
        </Notice>
      {/if}
    </div>
  {:else if loadFailed}
    <div class="body"><Notice kind="warning">{t("goingBack.failed")}</Notice></div>
  {/if}

  <footer>
    {#if busy}
      <p class="status" role="status">
        {choice === "put_back" ? t("goingBack.puttingBack") : t("goingBack.settingAside")}
      </p>
    {/if}
    <div class="actions" bind:this={actions}>
      <Button disabled={busy} onclick={quit}>{t("goingBack.quit")}</Button>
      {#if info}
        <Button
          variant="primary"
          icon={error ? "rotate-cw" : choice === "put_back" ? "rotate-ccw" : undefined}
          disabled={busy}
          onclick={() => void go()}
        >
          {error ? t("common.retry") : choice === "put_back" ? t("goingBack.putBack") : t("goingBack.startFresh")}
        </Button>
      {/if}
    </div>
  </footer>
</main>

<style>
  :global(html),
  :global(body) {
    height: 100%;
  }
  :global(body) {
    margin: 0;
    overflow: hidden;
  }
  :global(#going-back) {
    height: 100%;
  }
  .gate {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: color-mix(in srgb, var(--accent) 8%, var(--surface-float));
    color: var(--text);
  }
  header {
    display: flex;
    flex: none;
    align-items: center;
    gap: 12px;
    padding: 20px 22px 12px;
  }
  .chip {
    display: grid;
    flex: none;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
  }
  h1 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 20px;
    font-weight: var(--display-weight);
    letter-spacing: var(--display-tracking);
  }
  .body {
    flex: 1 1 auto;
    min-height: 0;
    padding: 0 22px 8px;
    overflow: auto;
    font-size: 14px;
    line-height: 1.55;
    scrollbar-width: thin;
  }
  .body p {
    margin: 0 0 12px;
  }
  .steps {
    display: grid;
    gap: 10px;
    margin: 4px 0 16px;
    padding: 0;
    list-style: none;
  }
  .steps li {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    color: color-mix(in srgb, var(--text) 88%, var(--text-muted));
  }
  .steps li :global(svg) {
    flex: none;
    margin-top: 4px;
    color: var(--accent);
  }
  .detail {
    display: block;
    margin-top: 6px;
    color: var(--text-muted);
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  footer {
    flex: none;
    padding: 12px 22px 16px;
    border-top: 1px solid var(--line);
  }
  .status {
    margin: 0 0 10px;
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
