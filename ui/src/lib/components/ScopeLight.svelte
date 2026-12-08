<script lang="ts">
  import { ALL, type ScopeOption } from "../searchScope.svelte";

  /// The search scope's light behind a search field (atmosphere rule AR-11): a
  /// soft patch per source in its own colour, spread across the field on All;
  /// a picked source's patch glides to the centre and widens while the others
  /// fade. It moves only when the scope changes, and rises (brighter, a little
  /// larger) while the search field placed after it has focus. Place it inside a positioned
  /// wrapper the size of the field, in a stacking context (`isolation:
  /// isolate`) the field shares: it sits under everything there.
  let { options, value }: { options: ScopeOption[]; value: string } = $props();

  const lights = $derived(options.filter((option) => option.value !== ALL));
</script>

{#if lights.length > 0}
  <div class="scope-light" aria-hidden="true">
    {#each lights as light, i (light.value)}
      <i
        data-source-tone={light.tone}
        class:lit={light.value === value}
        class:out={value !== ALL && light.value !== value}
        style:--x={`${((i + 0.5) / lights.length) * 100}%`}
      ></i>
    {/each}
  </div>
{/if}

<style>
  /* Low at rest; it rises while the search field after it (in the same
     wrapper) has focus. */
  .scope-light {
    position: absolute;
    z-index: -1;
    inset: -18px -56px;
    pointer-events: none;
    filter: blur(30px);
    opacity: 0.6;
    transition:
      opacity calc(var(--dur-view) * 2) var(--ease-enter),
      transform calc(var(--dur-view) * 2) var(--ease-enter);
  }
  .scope-light:has(~ :global(* #search-input:focus)) {
    opacity: 1;
    transform: scale(1.12, 1.25);
  }
  i {
    position: absolute;
    top: 22%;
    bottom: 22%;
    left: calc(var(--x) - 30%);
    width: 60%;
    border-radius: 50%;
    background: color-mix(in srgb, var(--tone) 34%, transparent);
    transition:
      left calc(var(--dur-view) * 3) var(--ease-enter),
      transform calc(var(--dur-view) * 3) var(--ease-enter),
      opacity calc(var(--dur-view) * 2) var(--ease-enter);
  }
  .lit {
    left: 20%;
    transform: scaleX(1.25);
  }
  .out {
    opacity: 0;
  }
  /* Reduced motion: the light changes by fading, never by gliding. */
  @media (prefers-reduced-motion: reduce) {
    i,
    .scope-light {
      transition: opacity var(--dur-state) linear;
    }
    .scope-light:has(~ :global(* #search-input:focus)) {
      transform: none;
    }
  }
</style>
