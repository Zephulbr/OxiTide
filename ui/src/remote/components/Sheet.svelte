<script lang="ts">
  import { untrack } from "svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import { useFrame, useRemote } from "../context";
  import { adrift, focusOn, holder, ringed } from "../focus";
  import { t } from "../i18n.svelte";
  import RemoteSettings from "./RemoteSettings.svelte";

  const { actions } = useRemote();
  const { nav } = useFrame();
  let panel = $state<HTMLDivElement | null>(null);
  let input = $state<HTMLInputElement | null>(null);
  /// The name that is being typed.
  let name = $state("");
  $effect.pre(() => {
    name = actions.sheet?.name?.value ?? "";
  });

  /// What had the focus before the first of them. One sheet may follow another, and what lies under them can have it
  /// again only once the last is off the list of what is open.
  let from: { node: HTMLElement | null; ring: boolean } | null = null;
  $effect(() => {
    const up = actions.sheet !== null || nav.has("sheet");
    untrack(() => {
      if (up) return void (from ??= { node: holder(), ring: ringed() });
      if (from && adrift()) focusOn(from.node, from.ring);
      from = null;
    });
  });
  $effect(() => {
    if (!actions.sheet) return;
    if (input) {
      input.focus();
      input.select();
      return;
    }
    // What is still loading can't have it: the sheet itself has it then, and the next Tab goes to what is there.
    const first = panel?.querySelector("button");
    focusOn(first?.disabled ? panel : first, ringed());
  });

  /// Where the keyboard lies over the page instead of making it smaller (iOS), the sheet goes up with it.
  $effect(() => {
    const seen = window.visualViewport;
    if (!input || !panel || !seen) return;
    const box = panel;
    const lift = () => (box.style.bottom = `${Math.max(0, window.innerHeight - seen.height - seen.offsetTop).toFixed(0)}px`);
    seen.addEventListener("resize", lift);
    seen.addEventListener("scroll", lift);
    return () => {
      seen.removeEventListener("resize", lift);
      seen.removeEventListener("scroll", lift);
      box.style.bottom = "";
    };
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const field = actions.sheet?.name;
    if (!field || name.trim() === "") return;
    void actions.runSheet({ run: () => field.run(name.trim()) });
  }
</script>

{#if actions.sheet}
  {@const sheet = actions.sheet}
  <div class="scrim" role="presentation" onclick={() => (actions.sheet = null)}></div>
  <div class="sheet" role="dialog" aria-modal="true" aria-label={sheet.title} tabindex="-1" bind:this={panel}>
    <header>
      <strong class="lines">{sheet.title}</strong>
      {#if sheet.subtitle}<span class="muted ellipsis">{sheet.subtitle}</span>{/if}
    </header>
    {#if sheet.settings}<RemoteSettings />{/if}
    {#if sheet.text}<p class="text">{sheet.text}</p>{/if}
    {#if sheet.name}
      <form onsubmit={submit}>
        <input
          class="well"
          bind:this={input}
          bind:value={name}
          aria-label={sheet.name.label}
          placeholder={sheet.name.label}
          maxlength={sheet.name.max}
          enterkeyhint="done"
          autocomplete="off"
        />
        <button class="key primary" disabled={name.trim() === ""}>{t("common.save")}</button>
      </form>
    {/if}
    <ul>
      {#each sheet.items as item, i (i)}
        {#if item.group}<li class="group muted">{item.group}</li>{/if}
        <li>
          <button
            disabled={item.disabled}
            class:chosen={item.chosen}
            aria-pressed={item.chosen}
            onclick={() => actions.runSheet(item)}
          >
            {#if item.icon}<Icon name={item.icon} size={20} />{:else if item.icon === null}<span class="none"></span>{/if}
            <span class="two">
              <span class="lines">{item.label}</span>
              {#if item.detail}<span class="muted ellipsis">{item.detail}</span>{/if}
            </span>
            {#if item.chosen}<Icon name="check" size={20} />{/if}
          </button>
        </li>
      {/each}
    </ul>
    <button class="cancel" onclick={() => (actions.sheet = null)}>{sheet.settings ? t("common.done") : t("common.cancel")}</button>
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: var(--remote-dim);
  }
  .sheet {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 41;
    max-height: 75vh;
    overflow-y: auto;
    padding: 12px var(--remote-gutter) calc(12px + env(safe-area-inset-bottom));
    border-radius: var(--radius-sheet) var(--radius-sheet) 0 0;
    border-top: 1px solid var(--line);
    background: var(--surface-float);
    backdrop-filter: blur(var(--overlay-blur));
    -webkit-backdrop-filter: blur(var(--overlay-blur));
    animation: rise var(--dur-view) var(--ease-enter);
  }
  .sheet:focus-visible {
    outline: none;
    border-radius: var(--radius-sheet) var(--radius-sheet) 0 0;
  }
  @keyframes rise {
    from {
      transform: translateY(24px);
      opacity: 0;
    }
  }
  header {
    display: flex;
    flex-direction: column;
    padding: 4px 4px 10px;
    border-bottom: 1px solid var(--line);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 4px 0;
  }
  li button {
    display: flex;
    align-items: center;
    gap: 14px;
    width: 100%;
    min-height: 48px;
    padding: 3px 4px;
    text-align: left;
  }
  li .chosen {
    color: var(--accent);
    font-weight: 600;
  }
  li :global(svg) {
    flex: none;
  }
  .group {
    padding: 12px 4px 2px;
    font-size: 13px;
    font-weight: 650;
  }
  /* Up to two: what a key does has to be readable in every language. */
  .lines {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
    line-height: 1.3;
  }
  .none {
    flex: none;
    width: 20px;
  }
  li button:disabled {
    opacity: 0.55;
  }
  .text {
    margin: 12px 4px 4px;
    line-height: 1.45;
  }
  form {
    display: flex;
    gap: 10px;
    padding: 14px 0 10px;
  }
  input {
    flex: 1;
    min-width: 0;
    height: 48px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-control);
    font-size: 16px;
  }
  form .key {
    flex: none;
    padding: 0 20px;
    border-radius: var(--radius-control);
    font-weight: 650;
  }
  .two {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    font-size: 15px;
  }
  .two .muted {
    font-size: 12px;
  }
  .cancel {
    width: 100%;
    min-height: 48px;
    border-radius: var(--radius-control);
    background: var(--surface-2);
    font-weight: 600;
  }
</style>
