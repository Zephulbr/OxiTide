import { clamp } from "./dock";

/// How large the phone shows texts, against what the page asks for. Android has a text size of its own, up to twice the
/// usual one, and Firefox follows it. Rows and bars that are as high as their texts grow with this: `times` here, and in
/// CSS `--large`, which is 0 at the usual size and 1 at twice that.
class TextSize {
  times = $state(1);

  /// 100 px, as they come out.
  look() {
    const probe = document.createElement("i");
    probe.className = "text-probe";
    probe.textContent = "x";
    document.body.append(probe);
    const px = probe.offsetHeight;
    probe.remove();
    // No layout (a test), or a smaller text: nothing has to make room.
    this.times = px ? Math.round(clamp(px, 100, 220)) / 100 : 1;
    document.documentElement.style.setProperty("--large", (this.times - 1).toFixed(2));
  }
}

export const textSize = new TextSize();

/// The room that the widest of these words needs: they are cut off where they have less.
export const widest = (words: Iterable<Element> | undefined) => Math.max(0, ...[...(words ?? [])].map((word) => word.scrollWidth));
