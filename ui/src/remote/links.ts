/// The address of this page (`#/album/1`) that a tap on a link asks for, or null when it is not ours to follow: the
/// link opens elsewhere, a key is held down, or its own handler answered already. Ask from a listener on the window.
/// Svelte's own `onclick` handlers run at the document, so nearer listeners would come before them.
export function linkIn(event: MouseEvent): string | null {
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return null;
  const link = event.target instanceof Element ? event.target.closest("a") : null;
  const href = link?.getAttribute("href");
  return href?.startsWith("#/") && !link?.target ? href : null;
}
