import type { ActionReturn } from "svelte/action";

/// What a finger on a song can do besides the tap (RM2-D15, D23). The pages have one set of listeners for all
/// fingers (`Pager.svelte`); it finds the row it is on here.
export interface Song {
  /// It rested on the row: the row's menu.
  menu(): void;
  /// It pulls the row to the right, by `dx` so far.
  pull(dx: number): void;
  /// It let go. `through` when that was far or quick enough.
  drop(through: boolean): void;
}

const songs = new WeakMap<Element, Song>();

export function song(node: HTMLElement, what: Song): ActionReturn<Song> {
  node.dataset.song = "";
  songs.set(node, what);
  return {
    update: (next) => void songs.set(node, next),
    destroy: () => void songs.delete(node),
  };
}

/// The song under `start`, or null.
export function songAt(start: Element): Song | null {
  const row = start.closest("[data-song]");
  return row ? (songs.get(row) ?? null) : null;
}
