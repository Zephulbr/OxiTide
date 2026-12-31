/// Where the focus goes when something comes up or goes away (RM2-D31): into what came up, and back to what opened it.

let last = false;

/// Whether the focus shows itself, which it does once keys have moved it. While it is nowhere, between two places, what
/// it was before.
export function ringed(): boolean {
  const at = holder();
  if (at) last = at.matches(":focus-visible");
  return last;
}

/// What has it, or null.
export function holder(): HTMLElement | null {
  const at = document.activeElement;
  return at instanceof HTMLElement && at !== document.body ? at : null;
}

/// Nothing has it, or something that can no longer be used: the page may move it.
export function adrift(): boolean {
  const at = holder();
  return !at || at.closest("[inert]") !== null;
}

/// Moves it there, without scrolling, and with a ring only if it had one.
export function focusOn(node: HTMLElement | null | undefined, ring: boolean) {
  if (node?.isConnected) node.focus({ preventScroll: true, focusVisible: ring } as FocusOptions);
}
