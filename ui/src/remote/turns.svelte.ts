/// Two pictures that take turns, so that one fades into the next. The next one is loaded first, and the latest
/// call wins. `ready` gets each one just before it is shown (one that did not load has no size). Call from a component.
export class Turns {
  layers = $state<[string, string]>(["", ""]);
  active = $state<0 | 1>(0);
  private token = 0;

  constructor(url: () => string, ready?: (picture: HTMLImageElement, layer: 0 | 1) => void) {
    $effect(() => {
      const next = url();
      if (next === this.layers[this.active]) {
        this.token += 1;
        return;
      }
      const mine = (this.token += 1);
      const apply = (picture?: HTMLImageElement) => {
        if (mine !== this.token) return;
        const other = this.active === 0 ? 1 : 0;
        if (picture) ready?.(picture, other);
        this.layers[other] = next;
        this.active = other;
      };
      if (!next) {
        apply();
        return;
      }
      const img = new Image();
      img.onload = () => apply(img);
      img.onerror = () => apply(img);
      img.src = next;
      return () => {
        img.onload = null;
        img.onerror = null;
      };
    });
  }
}
