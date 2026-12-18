<script lang="ts">
  // Release notes, newest first (update flow spec UF-D8/D9). The newest entry
  // is open, older ones show their summary on one line until clicked. Each
  // kind of change gets a centred heading between two rules, and its items
  // hang on a timeline of dots. Text comes from the notes as tokens and is
  // rendered as text; links and issue chips open in the browser.
  import { SvelteSet } from "svelte/reactivity";
  import { api, type ReleaseEntry } from "../api";
  import { t } from "../i18n.svelte";
  import { inlineTokens, issueUrl, SECTION_LABEL } from "../releaseNotes";
  import Icon from "./Icon.svelte";

  let {
    entries,
    tag = null,
    tagMuted = false,
  }: {
    entries: ReleaseEntry[];
    /// A label on the newest entry ("New", "This version", "Installed").
    tag?: string | null;
    tagMuted?: boolean;
  } = $props();

  /// Entries whose open state differs from the default (newest open).
  const toggled = new SvelteSet<string>();

  function toggle(version: string) {
    if (toggled.has(version)) toggled.delete(version);
    else toggled.add(version);
  }

  function open(event: MouseEvent, url: string) {
    event.preventDefault();
    void api.openExternal(url).catch(() => {});
  }
</script>

{#snippet inline(text: string)}{#each inlineTokens(text) as token, k (k)}{#if token.kind === "bold"}<strong>{token.text}</strong>{:else if token.kind === "code"}<code>{token.text}</code>{:else if token.kind === "link"}<a href={token.href} onclick={(e) => open(e, token.href)}>{token.text}</a>{:else}{token.text}{/if}{/each}{/snippet}

<div class="notes">
  {#each entries as entry, i (entry.version)}
    {@const isOpen = (i === 0) !== toggled.has(entry.version)}
    <article class="rel" class:open={isOpen}>
      <button class="rel-head" aria-expanded={isOpen} onclick={() => toggle(entry.version)}>
        <span class="ver">{entry.version}</span>
        {#if i === 0 && tag}<span class="tag" class:muted={tagMuted}>{tag}</span>{/if}
        <span class="chev"><Icon name="chevron-down" size={16} /></span>
      </button>
      <p class="summary">{@render inline(entry.summary)}</p>
      {#if isOpen}
        {#each entry.sections as section (section.kind)}
          <section class="kind {section.kind}">
            <h4>{t(SECTION_LABEL[section.kind])}</h4>
            <ul>
              {#each section.items as item, k (k)}
                <li>
                  {@render inline(item.text)}
                  {#each item.issues as issue (issue)}
                    <a
                      class="issue"
                      href={issueUrl(issue)}
                      title={t("updates.issue", { number: issue })}
                      onclick={(e) => open(e, issueUrl(issue))}
                    >#{issue}</a>
                  {/each}
                </li>
              {/each}
            </ul>
          </section>
        {/each}
      {/if}
    </article>
  {/each}
</div>

<style>
  .rel + .rel {
    border-top: 1px solid var(--line);
  }
  .rel-head {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 12px 0 6px;
    border-radius: 0;
    text-align: left;
  }
  .ver {
    font-size: 15px;
    font-weight: 750;
    letter-spacing: -0.01em;
  }
  .tag {
    padding: 2px 7px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--accent);
    font-size: 11px;
    font-weight: 700;
  }
  .tag.muted {
    background: var(--surface-3);
    color: var(--text-muted);
  }
  .chev {
    display: inline-grid;
    margin-left: auto;
    color: var(--text-muted);
    transition: transform var(--dur-state) var(--ease-enter);
  }
  .rel.open .chev {
    transform: rotate(180deg);
  }
  .summary {
    margin: 0 0 12px;
    line-height: 1.5;
  }
  .rel:not(.open) .summary {
    display: -webkit-box;
    overflow: hidden;
    color: var(--text-muted);
    font-size: 13px;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 1;
    line-clamp: 1;
  }
  /* A kind's name centred between two rules (owner sketch, UF-D9). */
  .kind {
    --tone: var(--accent);
    margin: 18px 0 14px;
  }
  .kind.improvements {
    --tone: var(--text);
  }
  .kind.fixes {
    --tone: var(--success);
  }
  h4 {
    display: flex;
    align-items: center;
    gap: 14px;
    margin: 0 0 14px;
    font-size: 14px;
    font-weight: 700;
    letter-spacing: -0.005em;
  }
  h4::before,
  h4::after {
    content: "";
    flex: 1;
    height: 1px;
    background: color-mix(in srgb, var(--text) 20%, transparent);
  }
  /* The timeline: a dot per item, short lines between dots with a gap at each. */
  ul {
    --gap: 14px;
    display: grid;
    gap: var(--gap);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    position: relative;
    padding-left: 22px;
    color: color-mix(in srgb, var(--text) 86%, var(--text-muted));
    font-size: 13.5px;
    line-height: 1.5;
  }
  li::before {
    content: "";
    position: absolute;
    top: calc(0.75em - 3.5px);
    left: 1px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--tone);
  }
  li:not(:last-child)::after {
    content: "";
    position: absolute;
    top: calc(0.75em + 3.5px + 5px);
    bottom: calc(-1 * var(--gap) - 0.75em + 3.5px + 5px);
    left: 3.5px;
    width: 2px;
    border-radius: 1px;
    background: color-mix(in srgb, var(--tone) 40%, transparent);
  }
  li :global(strong),
  .summary :global(strong) {
    color: var(--text);
    font-weight: 650;
  }
  li :global(code) {
    font-size: 0.92em;
  }
  li :global(a),
  .summary :global(a) {
    color: inherit;
    text-decoration: underline;
    text-decoration-color: color-mix(in srgb, currentColor 40%, transparent);
    text-underline-offset: 2px;
  }
  .issue {
    display: inline-block;
    margin-left: 4px;
    padding: 0 6px;
    border-radius: 6px;
    background: var(--surface-3);
    color: var(--text-muted) !important;
    font-size: 11.5px;
    font-weight: 650;
    text-decoration: none !important;
    vertical-align: 1px;
  }
  .issue:hover {
    color: var(--text) !important;
  }
  /* Contrast themes: the tones and fills step aside for the system colours. */
  @media (forced-colors: active) {
    li::before,
    li:not(:last-child)::after {
      background: CanvasText;
    }
    .tag,
    .issue {
      border: 1px solid CanvasText;
    }
  }
</style>
