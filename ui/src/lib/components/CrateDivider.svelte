<script lang="ts">
  /// A crate divider over one letter's artists in name order (TIDAL's Artists page, Local's
  /// Artists page): a tab with the letter standing up from a rule, and the count beside it.
  let { letter, count, arrive = false }: { letter: string; count: number; arrive?: boolean } = $props();
</script>

<h3 class="divider" class:arrive>
  <span class="tab">{letter}</span>
  <span class="muted n tnum">{count}</span>
</h3>

<style>
  .divider {
    display: flex;
    align-items: flex-end;
    gap: 10px;
    margin: 36px 0 0;
    border-bottom: 1px solid var(--line);
  }
  .divider:first-of-type {
    margin-top: 8px;
  }
  .tab {
    min-width: 40px;
    margin-bottom: -1px;
    padding: 6px 12px 5px;
    border: 1px solid var(--line);
    border-bottom-color: transparent;
    border-radius: var(--radius-control) var(--radius-control) 0 0;
    background: linear-gradient(var(--surface-3), var(--surface-1));
    font-family: var(--font-display);
    font-size: 18px;
    font-weight: var(--display-weight);
    letter-spacing: var(--display-tracking);
    text-align: center;
  }
  .n {
    padding-bottom: 7px;
    font-size: 12px;
    font-weight: 500;
  }
</style>
