/// How far down the glass at a page's top reaches, and a little air.
const TOP_PX = 74;

/// While someone types, the list begins right under the page's top, however far it had been scrolled.
export function showStart(list: HTMLElement | null) {
  if (!list || window.scrollY <= 0) return;
  const { top } = list.getBoundingClientRect();
  if (top < TOP_PX) window.scrollTo(0, Math.max(0, window.scrollY + top - TOP_PX));
}