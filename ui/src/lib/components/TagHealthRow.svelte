<script lang="ts">
  import type { Snippet } from "svelte";
  import type { ArtRef } from "../refs";
  import { t } from "../i18n.svelte";
  import { menu, type MenuItem } from "../menu.svelte";
  import { jobErrorText } from "../tagFailure";
  import type { RowChange } from "../tagHealthIssues";
  import type { RowJob } from "../tagJobs.svelte";
  import Icon from "./Icon.svelte";
  import TagThumb from "./TagThumb.svelte";
  import ValueChange from "./ValueChange.svelte";

  /// One row of the tag health page (V2-D40). Closed, it shows what it is about and the change
  /// itself (old value, new value, how many files). Open, its head names the problem, with the
  /// one button that writes and a menu, and the rest of it is the answer (`TagBench`). A right
  /// click opens the menu either way. Titles and values are tag values: text only.
  let {
    title,
    sub = "",
    problem = title,
    about = "",
    help = "",
    art,
    change = null,
    count = "",
    job = null,
    open = false,
    onToggle,
    menuItems,
    action,
    detail,
  }: {
    title: string;
    /// What kind of thing it is, in small print under the title.
    sub?: string;
    /// The open row's title and small print: the problem, and what it is about.
    problem?: string;
    about?: string;
    /// The problem in a sentence, as the open title's tooltip.
    help?: string;
    art: readonly ArtRef[];
    /// The change, at a glance; `null` for none.
    change?: RowChange | null;
    count?: string;
    /// What its job is doing, in place of the change: how far it is, or that it is done.
    job?: RowJob | null;
    open?: boolean;
    onToggle: () => void;
    menuItems: () => MenuItem[];
    action?: Snippet;
    detail: Snippet;
  } = $props();

  const status = $derived.by((): string => {
    switch (job?.state) {
      case "waiting":
        return t("tagHealth.bench.queued");
      case "saving":
        return job.scanning
          ? t("tagEditor.waiting")
          : t("tagEditor.saving", { done: Math.min(job.done + 1, job.total), total: job.total });
      case "saved":
        return t("tagEditor.report.allSaved", { count: job.count });
      case "refused":
        return jobErrorText(job.code);
      default:
        return "";
    }
  });

  function openMenu(event: MouseEvent) {
    const button = event.currentTarget as HTMLElement;
    const rect = button.getBoundingClientRect();
    menu.show(rect.right, rect.bottom + 4, menuItems(), button, { align: "end" });
  }

  function onContextMenu(event: MouseEvent) {
    event.preventDefault();
    menu.show(event.clientX, event.clientY, menuItems(), event.currentTarget as HTMLElement);
  }
</script>

<div class="row" class:open>
  <div class="head">
    <button type="button" class="row-main" aria-expanded={open} onclick={onToggle} oncontextmenu={onContextMenu}>
      <TagThumb {art} size={open ? 58 : 44} />
      <span class="text">
        <span class="label" title={open && help ? help : undefined}>{open ? problem : title}</span>
        {#if open ? about : sub}<span class="sub">{open ? about : sub}</span>{/if}
      </span>
      {#if !open}
        {#if job}
          <span class="job" class:refused={job.state === "refused"}>
            {#if job.state === "saved"}<span class="dot"><Icon name="check" size={13} /></span>{/if}<span class="tnum">{status}</span>
          </span>
        {:else}
          {#if change}<span class="change"><ValueChange from={change.from} more={change.more} to={change.to} /></span>{/if}
          {#if count}<span class="count tnum">{count}</span>{/if}
        {/if}
      {/if}
      <span class="fold"><Icon name={open ? "chevron-up" : "chevron-down"} size={16} /></span>
    </button>
    {#if open}
      <div class="actions">
        {@render action?.()}
        <button
          type="button"
          class="dots"
          aria-label={t("detail.moreActions")}
          title={t("detail.moreActions")}
          aria-haspopup="menu"
          onclick={openMenu}
        >
          <Icon name="ellipsis" size={16} />
        </button>
      </div>
    {/if}
  </div>
  {#if job?.state === "saving" && !open}
    <span class="bar" style:--done={job.total > 0 ? job.done / job.total : 0}></span>
  {/if}
  {#if open}{@render detail()}{/if}
</div>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  /* The open one is a card of its own, so its songs do not run into the next row. */
  .row.open {
    margin: 8px;
    overflow: hidden;
    border: 1px solid color-mix(in srgb, var(--accent) 38%, transparent);
    border-radius: var(--radius-control);
    background: var(--surface-1);
  }
  .open .head {
    padding-right: 12px;
  }
  .row-main {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: 13px;
    min-width: 0;
    padding: 9px 14px;
    color: var(--text);
    font: inherit;
    text-align: left;
  }
  .open .row-main {
    padding-block: 13px 12px;
  }
  .row-main:hover {
    background: var(--surface-2);
  }
  .open .row-main:hover {
    background: none;
  }
  /* The panel clips an outline drawn outside its rows. */
  .row-main:focus-visible {
    outline-offset: -2px;
  }
  .text {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .open .text {
    flex: 0 1 auto;
  }
  .label,
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .label {
    font-weight: 600;
  }
  .open .label {
    font-size: 16px;
    letter-spacing: -0.01em;
  }
  .sub {
    color: var(--text-muted);
    font-size: 12px;
  }
  .change {
    flex: 0 1 auto;
    min-width: 0;
  }
  .count {
    flex: none;
    min-width: 58px;
    color: var(--text-muted);
    font-size: 12.5px;
    text-align: right;
  }
  .fold {
    display: inline-flex;
    flex: none;
    color: var(--text-muted);
    opacity: 0.7;
  }
  .row-main:hover .fold {
    opacity: 1;
  }
  .job {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 9px;
    font-size: 13px;
  }
  .job.refused {
    color: var(--danger);
  }
  /* How far the row's job is, along its lower edge. */
  .row {
    position: relative;
  }
  .bar {
    position: absolute;
    right: 0;
    bottom: 0;
    left: 0;
    height: 2px;
    background: linear-gradient(var(--accent), var(--accent)) no-repeat 0 0 / calc(var(--done) * 100%) 100%;
    transition: background-size var(--dur-view) linear;
  }
  .dot {
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--on-accent);
  }
  .actions {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    margin-left: auto;
  }
  .dots {
    display: grid;
    place-items: center;
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
  }
  .dots:hover {
    background: var(--surface-3);
    color: var(--text);
  }
  /* Narrow column: the change drops under the title, the button under the head. */
  @container (max-width: 620px) {
    .row:not(.open) .row-main {
      display: grid;
      grid-template-columns: 44px minmax(0, 1fr) auto;
      gap: 5px 13px;
    }
    .change,
    .job {
      grid-column: 2;
      grid-row: 2;
    }
    .count {
      display: none;
    }
    .fold {
      grid-column: 3;
      grid-row: 1;
    }
    .open .head {
      flex-wrap: wrap;
      padding: 0 0 10px;
    }
    .actions {
      margin-left: 14px;
    }
  }
</style>
