<script lang="ts">
  import { tick } from "svelte";
  import { api, type Config, type RemovedSourceDto } from "../../api";
  import { t } from "../../i18n.svelte";
  import { sources, type SourceEntry } from "../../sources.svelte";
  import { canTurnOff, movedKeys } from "../../sourceSettings";
  import type { Toasts } from "../../toasts.svelte";
  import Loading from "../Loading.svelte";
  import LocalSourceBody from "./LocalSourceBody.svelte";
  import SourceCard from "./SourceCard.svelte";
  import TidalSourceBody from "./TidalSourceBody.svelte";

  /// Settings → Sources (V2-D38): one card per source, in `[sources]` order. The panel makes
  /// every change to the sources (on/off, the default, order, removal) and then re-reads what
  /// the backend may have moved: the source list, and the config's default and order.
  let {
    config,
    tidalSignedIn,
    toasts,
    onConfig,
    onError,
    onLogout,
    onSignedIn,
    onTidalRemoved,
    onOpenTagHealth,
  }: {
    /// Opens the tag health page from Local's card.
    onOpenTagHealth?: () => void;
    config: Config;
    /// TIDAL holds a session (the window's gate).
    tidalSignedIn: boolean;
    toasts: Toasts;
    onConfig: (next: Config) => void;
    onError: (failure: unknown) => void;
    /// TIDAL's Log out: the full sign-out, and the window's view after it.
    onLogout: () => void;
    /// TIDAL signed in from the card's form (the window's sign-in housekeeping).
    onSignedIn: () => void;
    /// TIDAL was removed: the window's view after a sign-out, without a second sign-out.
    onTidalRemoved: () => void;
  } = $props();

  const list = $derived(sources.list);

  /// The backend may have moved the default when a source went off, so the sources of the
  /// config are read again. Only `sources` is taken from the answer: an edit made elsewhere
  /// while this one was in flight keeps its place.
  async function reloadConfig() {
    try {
      const fresh = await api.getConfig();
      onConfig({ ...config, sources: fresh.sources });
    } catch (e) {
      onError(e);
    }
  }

  async function setEnabled(entry: SourceEntry, on: boolean) {
    try {
      sources.apply(await api.setSourceEnabled(entry.key, on));
      await reloadConfig();
    } catch (e) {
      onError(e);
    }
  }

  async function makeDefault(entry: SourceEntry) {
    try {
      sources.apply(await api.setDefaultSource(entry.key));
      onConfig({ ...config, sources: { ...config.sources, default: entry.key } });
    } catch (e) {
      onError(e);
    }
  }

  /// Moves a card one place. The focus goes back to the same arrow once the cards have moved
  /// (a focused node that is moved loses focus), so the keyboard can keep going.
  async function move(entry: SourceEntry, delta: -1 | 1) {
    const keys = movedKeys(
      list.map((source) => source.key),
      entry.key,
      delta,
    );
    if (keys === null) return;
    try {
      sources.apply(await api.setSourceOrder(keys));
      onConfig({ ...config, sources: { ...config.sources, order: keys } });
      await tick();
      document.querySelector<HTMLElement>(`[data-move="${entry.key}:${delta < 0 ? "up" : "down"}"]`)?.focus({
        preventScroll: true,
      });
    } catch (e) {
      onError(e);
    }
  }

  function removedMessage(entry: SourceEntry, done: RemovedSourceDto): string {
    const name = entry.kind === "local" ? t("source.local") : entry.name;
    if (done.set === null) return t("sources.remove.doneKept", { name });
    return t("sources.remove.doneDeleted", {
      name,
      favorites: done.favorites,
      entries: done.playlist_entries,
      set: done.set,
    });
  }

  async function remove(entry: SourceEntry, alsoDeleteData: boolean) {
    try {
      const done = await api.removeSource(entry.key, alsoDeleteData);
      sources.apply(await api.getSources());
      await reloadConfig();
      if (entry.kind === "tidal") onTidalRemoved();
      toasts.show(removedMessage(entry, done), { severity: "success" });
    } catch (e) {
      onError(e);
    }
  }
</script>

<div class="cols">
  {#each list as entry, index (entry.key)}
    <div class="col" data-source-card={entry.key}>
      <SourceCard
        {entry}
        isDefault={config.sources.default === entry.key}
        turnOffAllowed={canTurnOff(list, entry.key)}
        canMoveUp={index > 0}
        canMoveDown={index < list.length - 1}
        onToggle={(on) => setEnabled(entry, on)}
        onDefault={() => makeDefault(entry)}
        onMove={(delta) => move(entry, delta)}
        onRemove={(alsoDeleteData) => remove(entry, alsoDeleteData)}
      >
        {#snippet body()}
          {#if entry.kind === "tidal"}
            <TidalSourceBody {entry} {tidalSignedIn} {config} {onConfig} {onError} {onLogout} {onSignedIn} />
          {:else if entry.kind === "local"}
            <LocalSourceBody {entry} {config} {onConfig} {onError} {toasts} {onOpenTagHealth} />
          {/if}
        {/snippet}
      </SourceCard>
    </div>
  {:else}
    <Loading />
  {/each}
</div>

<style>
  /* Each card is a column of its own, so the cards sit side by side where they fit and stack
     below that (the page's `.cols` rule). */
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(520px, 100%), 1fr));
    gap: 20px;
    align-items: start;
    margin-bottom: 20px;
  }
  .col {
    min-width: 0;
  }
</style>
