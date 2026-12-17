import { DRAG_THRESHOLD } from "./queueDrag";
import { dragBounds, sortShift, sortTarget, type SlotBox } from "./sortGeometry";

/// A pointer reorder for a short list of rows that may differ in height (the sidebar's arrange
/// mode). Its rows are the list's direct `[data-slot]` children; a press on one turns into a
/// drag past the threshold, the others slide to open its slot, and the release reports the
/// move. Esc cancels. It moves sidebar rows, not content, so it is not a `dragDrop` gesture.
export interface Sortable {
  /// The row being dragged and where it would land, or null.
  readonly dragging: { from: number; to: number } | null;
  /// True for two frames after a drop: rows snap into the new order without gliding.
  readonly settling: boolean;
  press(event: PointerEvent, index: number): void;
  /// The row's offset while a drag runs.
  transform(index: number): string | undefined;
  /// Whether the press just released turned into a drag, so its click is ignored.
  readonly dragged: boolean;
  cancel(): void;
}

export function createSortable(options: {
  list: () => HTMLElement | null;
  onMove: (from: number, to: number) => void;
  /// The indexes the row at `index` may land on, first and last; the whole list by default.
  range?: (index: number) => readonly [number, number];
}): Sortable {
  let held: { index: number; x: number; y: number; boxes: SlotBox[]; min: number; max: number } | null = null;
  let drag = $state<{ from: number; to: number; dy: number } | null>(null);
  let settling = $state(false);
  let dragged = false;

  function listen(on: boolean) {
    if (on) {
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", end);
      window.addEventListener("keydown", onKey, true);
    } else {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", end);
      window.removeEventListener("keydown", onKey, true);
    }
  }

  function press(event: PointerEvent, index: number) {
    if (event.button !== 0 || event.pointerType === "touch" || held) return;
    const list = options.list();
    if (!list) return;
    const slots = [...list.querySelectorAll<HTMLElement>(":scope > [data-slot]")];
    const boxes = slots.map((slot) => {
      const rect = slot.getBoundingClientRect();
      return { top: rect.top, height: rect.height };
    });
    if (!boxes[index]) return;
    const [lo, hi] = options.range?.(index) ?? [0, boxes.length - 1];
    const { min, max } = dragBounds(boxes, index, lo, hi);
    held = { index, x: event.clientX, y: event.clientY, boxes, min, max };
    dragged = false;
    listen(true);
  }

  function onMove(event: PointerEvent) {
    const press = held;
    if (!press) return;
    if (!drag) {
      if (Math.hypot(event.clientX - press.x, event.clientY - press.y) < DRAG_THRESHOLD) return;
      drag = { from: press.index, to: press.index, dy: 0 };
    }
    const dy = Math.max(press.min, Math.min(press.max, event.clientY - press.y));
    drag = { from: drag.from, to: sortTarget(press.boxes, drag.from, dy), dy };
  }

  function markDragged() {
    dragged = true;
    // The click that follows this release is ignored; a later one is not.
    setTimeout(() => (dragged = false));
  }

  function onUp() {
    const done = drag;
    end();
    if (!done) return;
    markDragged();
    if (done.from === done.to) return;
    // Rows hold their shifted transforms; snap (no glide) into the new order.
    settling = true;
    requestAnimationFrame(() => requestAnimationFrame(() => (settling = false)));
    options.onMove(done.from, done.to);
  }

  function onKey(event: KeyboardEvent) {
    if (event.key !== "Escape" || !drag) return;
    event.preventDefault();
    event.stopPropagation();
    end();
    markDragged();
  }

  function end() {
    listen(false);
    held = null;
    drag = null;
  }

  return {
    get dragging() {
      return drag && { from: drag.from, to: drag.to };
    },
    get settling() {
      return settling;
    },
    get dragged() {
      return dragged;
    },
    press,
    transform(index) {
      if (!drag || !held) return undefined;
      if (index === drag.from) return `translateY(${drag.dy}px)`;
      const shift = sortShift(held.boxes, index, drag.from, drag.to);
      return shift === 0 ? undefined : `translateY(${shift}px)`;
    },
    cancel: end,
  };
}
