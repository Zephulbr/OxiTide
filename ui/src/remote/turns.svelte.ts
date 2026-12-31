/// Two pictures that take turns, so that one fades into the next. The next one is loaded first, and the latest
/// call wins. Call from a component.
export class Turns {
  layers = $state<[string, string]>(["", ""]);
  active = $state<0 | 1>(0);
  private token = 0;

  constructor(url: () => string) {
    $effect(() => {
      const next = url();
      if (next === this.layers[this.active]) {
        this.token += 1;
        return;
      }
      const mine = (this.token += 1);
      const apply = () => {
        if (mine !== this.token) return;
        const other = this.active === 0 ? 1 : 0;
        this.layers[other] = next;
        this.active = other;
      };
      if (!next) {
        apply();
        return;
      }
      const img = new Image();
      img.onload = apply;
      img.onerror = apply;
      img.src = next;
      return () => {
        img.onload = null;
        img.onerror = null;
      };
    });
  }
}
