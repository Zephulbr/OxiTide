<script lang="ts">
  import { tick } from "svelte";
  import { choiceKey } from "../choiceKeys";
  import { t } from "../i18n.svelte";
  import { fieldOf, takesOther } from "../tagBench";
  import type { TagBench } from "../tagBench.svelte";
  import { jobErrorText } from "../tagFailure";
  import type { TagFix } from "../tagFix.svelte";
  import { FIELD_LABEL } from "../tagHealthIssues";
  import Icon from "./Icon.svelte";
  import Loading from "./Loading.svelte";
  import TagBenchList from "./TagBenchList.svelte";
  import TagGenreSplit from "./TagGenreSplit.svelte";

  /// What an open tag health row holds under its head: the picker (the values found, each with
  /// its number of files, so nothing has to be read twice), a field where there is nothing to
  /// pick, and the songs with what changes. The state is `createTagBench`; the button that
  /// writes sits in the row's head.
  let { bench, fix, onImage }: { bench: TagBench; fix: TagFix; /** Asks for a cover image. */ onImage: () => void } = $props();

  interface Tile {
    key: string;
    title: string;
    sub: string;
    on: boolean;
    choose: () => void;
  }

  const id = $props.id();
  const saving = $derived(fix.writing);
  const issue = $derived(bench.issue);
  const choice = $derived(bench.choice);
  const field = $derived(issue ? fieldOf(issue.kind) : null);
  const label = $derived(field ? t(FIELD_LABEL[field]) : "");
  const typing = $derived(bench.mode === "type" || (bench.mode === "pick" && choice.other));

  let group = $state<HTMLElement | null>(null);
  let input = $state<HTMLInputElement | null>(null);

  const tiles = $derived.by((): Tile[] => {
    if (bench.mode === "cover") {
      const file: Tile = {
        key: "file",
        title: t("tagHealth.cover.choose"),
        sub: t("tagHealth.cover.computer"),
        on: choice.cover === "file" && choice.picked !== null,
        choose: onImage,
      };
      if (!issue?.fix) return choice.picked ? [file] : [];
      const count = issue.fix.edits.length;
      const folder: Tile = {
        key: "folder",
        title: t("tagHealth.cover.folder"),
        sub: t("tagHealth.fileCount", { count }),
        on: choice.cover === "folder",
        choose: () => bench.pickFolder(),
      };
      return [folder, file];
    }
    const found = bench.options.map((option, index): Tile => ({
      key: `value-${index}`,
      title: option.value,
      sub: t("tagHealth.fileCount", { count: option.count }),
      on: !choice.other && choice.pick === option.value,
      choose: () => bench.pick(option.value),
    }));
    if (bench.mode !== "pick" || !issue || !takesOther(issue)) return found;
    return [
      ...found,
      { key: "other", title: t("tagHealth.bench.other"), sub: t("tagHealth.bench.typeIt"), on: choice.other, choose: other },
    ];
  });
  const chosen = $derived(tiles.findIndex((tile) => tile.on));
  const stop = $derived(chosen < 0 ? 0 : chosen);

  /// One line for the rows whose list does not explain itself.
  const help = $derived(
    bench.mode === "locked"
      ? t("tagHealth.help.notReliable")
      : bench.mode === "genres"
        ? t("tagHealth.help.severalGenres")
        : bench.mode === "albums"
          ? t("tagHealth.compilations.intro")
          : "",
  );

  async function other() {
    bench.pickOther();
    await tick();
    input?.focus();
  }

  async function onKeydown(event: KeyboardEvent) {
    const next = choiceKey(event.key, focusedTile(event), tiles.length);
    if (next === null || saving) return;
    event.preventDefault();
    event.stopPropagation();
    // The arrows only move between tiles that open something (a file dialog, a field); the
    // values are chosen as they are reached, like every choice control.
    if (tiles[next]?.key.startsWith("value-") || tiles[next]?.key === "folder") tiles[next].choose();
    await tick();
    group?.querySelectorAll<HTMLElement>("[role=radio]")[next]?.focus();
  }

  function focusedTile(event: KeyboardEvent): number {
    const all = [...(group?.querySelectorAll("[role=radio]") ?? [])];
    return Math.max(0, all.indexOf(event.target as Element));
  }
</script>

{#if !bench.loaded}
  <div class="pad"><Loading /></div>
{:else}
  {#if tiles.length > 0}
    <!-- svelte-ignore a11y_interactive_supports_focus -->
    <div class="tiles" role="radiogroup" aria-label={label} bind:this={group} onkeydown={onKeydown}>
      {#each tiles as tile, index (tile.key)}
        <button
          type="button"
          class="tile"
          role="radio"
          aria-checked={tile.on}
          tabindex={index === stop ? 0 : -1}
          disabled={saving}
          onclick={tile.choose}
        >
          <span class="dot">{#if tile.on}<Icon name="check" size={13} />{/if}</span>
          <span class="tile-text">
            <span class="tile-title" title={tile.title}>{tile.title}</span>
            <span class="tile-sub tnum">{tile.sub}</span>
          </span>
        </button>
      {/each}
    </div>
  {/if}
  {#if typing}
    <div class="field">
      <label for={`${id}-field`}>{label}</label>
      <input
        id={`${id}-field`}
        bind:this={input}
        value={choice.typed}
        inputmode={field === "year" || field === "discTotal" || field === "trackTotal" ? "numeric" : undefined}
        disabled={saving}
        oninput={(event) => bench.type(event.currentTarget.value)}
      />
    </div>
  {/if}
  {#if help}<p class="help">{help}</p>{/if}
  {#if fix.jobError !== "" && !fix.shown}
    <p class="help error" role="alert">{jobErrorText(fix.jobError)}</p>
  {/if}
  {#if bench.mode === "genres"}
    <TagGenreSplit {bench} disabled={saving} />
  {:else}
    <TagBenchList {bench} disabled={saving} />
  {/if}
{/if}

<style>
  .pad {
    padding: 4px 14px 14px;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(200px, 100%), 1fr));
    gap: 8px;
    padding: 0 14px 13px;
  }
  /* A value to keep: big enough to find at once, its files under it. */
  .tile {
    display: flex;
    align-items: center;
    gap: 11px;
    min-width: 0;
    padding: 9px 13px;
    border-radius: var(--radius-control);
    background: var(--surface-1);
    box-shadow: inset 0 0 0 1px var(--line);
    color: var(--text);
    font: inherit;
    text-align: left;
    transition:
      background var(--dur-state) var(--ease-enter),
      box-shadow var(--dur-state) var(--ease-enter);
  }
  .tile:hover:not(:disabled) {
    background: var(--surface-2);
  }
  .tile[aria-checked="true"] {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }
  .dot {
    display: grid;
    place-items: center;
    flex: none;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.5px color-mix(in srgb, var(--text) 35%, transparent);
  }
  .tile[aria-checked="true"] .dot {
    background: var(--accent);
    box-shadow: none;
    color: var(--on-accent);
  }
  .tile-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .tile-title {
    overflow: hidden;
    font-size: 14.5px;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tile-sub {
    color: var(--text-muted);
    font-size: 12px;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 14px 13px;
    padding: 0 13px;
    border-radius: var(--radius-control);
    background: var(--surface-sunken);
    box-shadow: inset 0 0 0 1.5px color-mix(in srgb, var(--accent) 60%, transparent);
  }
  .field:focus-within {
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .field label {
    flex: none;
    color: var(--text-muted);
    font-size: 13px;
  }
  .field input {
    flex: 1 1 auto;
    min-width: 0;
    padding: 9px 0;
    border: 0;
    outline: 0;
    background: none;
    box-shadow: none;
    color: var(--text);
    font: inherit;
    font-size: 15px;
    font-weight: 600;
  }
  .help {
    margin: 0;
    padding: 0 14px 12px;
    color: var(--text-muted);
    font-size: 13px;
  }
  .error {
    color: var(--danger);
  }
  @media (forced-colors: active) {
    .tile {
      border: 1px solid ButtonText;
    }
    .tile[aria-checked="true"] {
      border-color: Highlight;
    }
    .field {
      border: 1px solid ButtonText;
    }
  }
</style>
