<script lang="ts">
  /// A stand-in for the track table in page tests: it lists the rows it was given
  /// (with their availability) and exposes the callbacks a page hands the table,
  /// so a test can press "play", "remove" or "drop" without a drag in jsdom.
  let {
    view,
    onPlay,
    onEndReached,
    playlistActions,
  }: {
    view: { items: { title: string; available: boolean }[] };
    onPlay?: (index: number) => void;
    onEndReached?: () => void;
    playlistActions?: {
      onRemove(index: number): void;
      onRemoveMany?(indices: number[]): void;
      onDrop?(from: number, to: number): void;
      onDropMany?(from: number[], slot: number): void;
      busy: boolean;
      disabled: boolean;
    };
  } = $props();
</script>

<ul data-busy={playlistActions?.busy} data-disabled={playlistActions?.disabled}>
  {#each view.items as row, i (i)}
    <li data-testid="row" data-available={row.available}>
      {row.title}
      <button onclick={() => onPlay?.(i)}>play {row.title}</button>
      <button onclick={() => playlistActions?.onRemove(i)}>remove {row.title}</button>
    </li>
  {/each}
</ul>
<button onclick={() => onEndReached?.()}>end</button>
<button onclick={() => playlistActions?.onDrop?.(0, 2)}>drop one</button>
<button onclick={() => playlistActions?.onDropMany?.([0, 1], 4)}>drop many</button>
<button onclick={() => playlistActions?.onRemoveMany?.([0, 2])}>remove many</button>
