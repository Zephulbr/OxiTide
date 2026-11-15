/// The signal a Local list pages on: `onEnd` runs when the element after its
/// last row scrolls into view (a margin of 320px loads ahead of the reader).
export interface EndReached {
  onEnd: () => void;
  /// Changes when the list grows. The observer is re-armed on each change: an
  /// element that is still in view after a page lands fires again at once.
  key: unknown;
}

export function endReached(node: HTMLElement, options: EndReached) {
  let current = options;
  if (typeof IntersectionObserver === "undefined") {
    return {
      update(next: EndReached) {
        current = next;
      },
      destroy() {},
    };
  }
  const observer = new IntersectionObserver(
    (entries) => {
      if (entries.some((entry) => entry.isIntersecting)) current.onEnd();
    },
    { rootMargin: "320px 0px" },
  );
  observer.observe(node);
  return {
    update(next: EndReached) {
      current = next;
      observer.unobserve(node);
      observer.observe(node);
    },
    destroy() {
      observer.disconnect();
    },
  };
}
