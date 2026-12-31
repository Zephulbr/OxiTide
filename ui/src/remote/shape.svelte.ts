/// How the playing cover is drawn (RM2-D17): as on the PC, unless this phone has a shape of its own.
export type Shape = "disc" | "sleeve";
export type ShapeChoice = "pc" | Shape;

const KEY = "oxi.coverShape";

function kept(): ShapeChoice {
  try {
    const found = localStorage.getItem(KEY);
    return found === "disc" || found === "sleeve" ? found : "pc";
  } catch {
    return "pc";
  }
}

class CoverShape {
  choice = $state<ShapeChoice>(kept());

  choose(choice: ShapeChoice) {
    this.choice = choice;
    try {
      localStorage.setItem(KEY, choice);
    } catch {
      // It holds until the page is loaded again.
    }
  }

  /// The shape to draw. A PC that does not say draws a record.
  of(pc: Shape | undefined): Shape {
    return this.choice === "pc" ? (pc ?? "disc") : this.choice;
  }
}

export const coverShape = new CoverShape();
