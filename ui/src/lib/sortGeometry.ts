/// Pure geometry for reordering a list whose rows may differ in height (the sidebar's arrange
/// mode: a source row with its pages open is taller than the others). Boxes are each row's
/// top and height, in list order, measured when the press starts.

export interface SlotBox {
  top: number;
  height: number;
}

/// How far the row at `from` may travel: from the list's first top to its last bottom.
export function dragBounds(boxes: readonly SlotBox[], from: number): { min: number; max: number } {
  if (boxes.length === 0) return { min: 0, max: 0 };
  const own = boxes[from];
  const last = boxes[boxes.length - 1];
  return { min: boxes[0].top - own.top, max: last.top + last.height - (own.top + own.height) };
}

/// The index the row at `from` lands on when moved by `dy`: the number of other rows whose
/// middle sits above its own middle.
export function sortTarget(boxes: readonly SlotBox[], from: number, dy: number): number {
  const own = boxes[from];
  if (!own) return 0;
  const middle = own.top + own.height / 2 + dy;
  let to = 0;
  boxes.forEach((box, i) => {
    if (i !== from && box.top + box.height / 2 < middle) to += 1;
  });
  return to;
}

/// How far (px) a resting row moves while the row at `from` is dragged to `to`: the rows in
/// between slide by the dragged row's pitch (its height plus the list's gap) to open its slot.
export function sortShift(boxes: readonly SlotBox[], index: number, from: number, to: number): number {
  const own = boxes[from];
  if (!own || index === from) return 0;
  const gap = boxes.length > 1 ? Math.max(0, boxes[1].top - boxes[0].top - boxes[0].height) : 0;
  const pitch = own.height + gap;
  if (from < to && index > from && index <= to) return -pitch;
  if (to < from && index >= to && index < from) return pitch;
  return 0;
}
