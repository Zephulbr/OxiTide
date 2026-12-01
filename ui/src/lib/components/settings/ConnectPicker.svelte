<script lang="ts">
  import { untrack } from "svelte";
  import { cast } from "../../cast.svelte";
  import { connectInput, connectModel, connectRowDetail } from "../../connectSection";
  import { errorMessage } from "../../errors";
  import { t } from "../../i18n.svelte";
  import type { Player } from "../../player.svelte";
  import { settingsJump, TIDAL_SIGN_IN_ROW } from "../../settingsJump.svelte";
  import type { Toasts } from "../../toasts.svelte";
  import Icon from "../Icon.svelte";
  import Button from "./Button.svelte";

  /// Settings → Playback → Output → TIDAL Connect (spec §5.8): the devices to cast to,
  /// under the PC's own. While it is on screen the PC browses for them (TC-D8).
  let { player, toasts }: { player: Player; toasts: Pick<Toasts, "show"> } = $props();

  const model = $derived(connectModel(connectInput(cast, player.state)));
  const browses = $derived(cast.showDevices === true);

  $effect(() => {
    untrack(() => {
      if (cast.settings === null) void cast.loadSettings().catch(() => {});
    });
  });

  $effect(() => {
    if (!browses) return;
    return untrack(() => cast.openDiscovery());
  });

  function turnOn() {
    cast.saveSettings({ show_devices: true }).catch((e) => toasts.show(errorMessage(e), { severity: "error" }));
  }
</script>

{#if model?.kind === "off"}
  <div class="off">
    <span>{t("cast.offLine")}</span>
    <Button icon="cast" onclick={turnOn}>{t("cast.turnOn")}</Button>
  </div>
{:else if model}
  <div class="connect">
    {#if model.rows.length > 0}
      <ul>
        {#each model.rows as row (row.device.id)}
          {@const detail = connectRowDetail(row)}
          {@const current = row.state === "casting" || row.state === "reconnecting" || row.state === "stopping"}
          <li class:current>
            {#if current}
              <div class="row">
                <span class="icon"><Icon name="speaker" size={16} /></span>
                <span class="text">
                  <span class="name">{row.device.name}</span>
                  <span class="sub">{detail}</span>
                </span>
                {#if row.state === "casting"}
                  <span class="check" aria-hidden="true"><Icon name="check" size={16} /></span>
                {/if}
                <Button
                  icon="square"
                  disabled={row.state === "stopping"}
                  aria-label={t("cast.stopCasting", { device: row.device.name })}
                  onclick={() => cast.stop(row.device.name)}
                >{t("cast.stop")}</Button>
              </div>
            {:else}
              <button
                type="button"
                class="row pick"
                disabled={row.state !== "ready"}
                onclick={() => cast.castTo(row.device)}
              >
                <span class="icon"><Icon name="speaker" size={16} /></span>
                <span class="text">
                  <span class="name">{row.device.name}</span>
                  {#if detail}<span class="sub">{detail}</span>{/if}
                </span>
              </button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {#if model.signIn}
      <!-- Signed out (T68): TIDAL's sign-in form, on the Sources tab of this page. -->
      <Button icon="log-in" onclick={() => settingsJump.request(TIDAL_SIGN_IN_ROW)}>{t("cast.reason.signedOut")}</Button>
    {/if}
    {#if model.empty !== null}<p class="line" role="status">{model.empty}</p>{/if}
    {#if model.searchAgain}
      <Button icon="refresh-cw" onclick={() => cast.searchAgain()}>{t("cast.searchAgain")}</Button>
    {/if}
    {#if model.firewall}<p class="line">{t("settings.connectDevices.firewall")}</p>{/if}
  </div>
{/if}

<style>
  .off {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 16px;
    width: 100%;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.5;
  }
  .connect {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    width: 100%;
  }
  /* The known-device list's recipe (ConnectSettings). */
  ul {
    width: 100%;
    margin: 0;
    padding: 0;
    overflow: hidden;
    list-style: none;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  li.current {
    background: color-mix(in srgb, var(--accent) 7%, transparent);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 48px;
    padding: 6px 12px;
  }
  .pick {
    color: inherit;
    text-align: left;
    background: none;
  }
  .pick:hover:not(:disabled) {
    background: var(--surface-2);
  }
  .pick:disabled {
    cursor: default;
  }
  .pick:disabled .icon,
  .pick:disabled .name {
    opacity: 0.5;
  }
  .icon,
  .check {
    display: inline-grid;
    flex: none;
    color: var(--text-muted);
  }
  .current .icon,
  .check {
    color: var(--accent);
  }
  .text {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    overflow-wrap: anywhere;
    font-weight: 600;
  }
  .sub {
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .line {
    margin: 0;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.5;
  }
  @media (forced-colors: active) {
    li.current {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
</style>
