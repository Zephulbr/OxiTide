// Sliders for the light look, on the phone itself. `pc.mjs --tune` puts this into the page it serves, before the page's
// own script; the page knows nothing of it. It says the phone is set to light, whatever it is, lays a small panel over
// the page, and tells the PC where the sliders stand.
(() => {
  /// What can be moved: the name, its two ends, the least, the most, and where the page has it now.
  const SLIDERS = {
    glass: ["Glass", "clear", "milky", -0.2, 0.5, 0],
    room: ["The cover's colour behind the page", "strong", "pale", -0.16, 0.2, 0],
    glow: ["The cover's colour in the player", "none", "full", 0, 1.6, 1],
    keys: ["Keys", "glass", "white", 0, 1, 0.2],
    shadows: ["Shadows", "soft", "deep", 0.1, 2, 1.2],
  };
  /// Another name whenever the page's own numbers change: what a phone has kept was meant for the old ones.
  const KEEP = "phone-tune-2";
  const at = Object.fromEntries(Object.entries(SLIDERS).map(([name, slider]) => [name, slider[5]]));
  try {
    Object.assign(at, JSON.parse(localStorage.getItem(KEEP) ?? "{}"));
  } catch {
    // It starts from the page's own look.
  }

  /* ---- The phone says it is set to light ---- */

  let dark = false;
  const told = new Set();
  const ask = window.matchMedia.bind(window);
  window.matchMedia = (query) =>
    query === "(prefers-color-scheme: dark)"
      ? { get matches() { return dark; }, media: query, addEventListener: (_, fn) => told.add(fn), removeEventListener: (_, fn) => told.delete(fn) }
      : ask(query);

  /* ---- What the sliders do ---- */

  const part = (value) => Math.min(1, Math.max(0, value)).toFixed(3);
  const paper = (alpha) => `rgb(252 249 244 / ${part(alpha + at.glass)})`;
  const css = () => `
    :root[data-theme="light"] {
      --remote-glass: color-mix(in srgb, var(--accent) 6%, ${paper(0.2)});
      --remote-glass-bar: color-mix(in srgb, var(--accent) 8%, ${paper(0.14)});
      --remote-glass-thin: color-mix(in srgb, var(--accent) 5%, ${paper(0.08)});
      --scrim-top: rgb(246 241 234 / ${part(0.7 + at.room)});
      --scrim-bottom: rgb(246 241 234 / ${part(0.76 + at.room)});
      --surface-key: rgb(255 255 255 / ${part(at.keys)});
      --drop-depth: ${at.shadows};
    }
    [data-theme="light"] .pour.active { opacity: calc(var(--strength) * ${at.glow}) !important; }`;
  const sheet = document.createElement("style");
  const show = () => (sheet.textContent = css());

  let later = null;
  const tell = () => {
    clearTimeout(later);
    later = setTimeout(() => {
      localStorage.setItem(KEEP, JSON.stringify(at));
      fetch("/tuned", { method: "POST", body: JSON.stringify(at) }).catch(() => {});
    }, 400);
  };

  /* ---- The panel ---- */

  const LOOK = `
    #tune { position: fixed; left: 0; top: 34%; z-index: 99; font: 600 13px/1.3 system-ui; color: #2a211a; touch-action: pan-y; }
    #tune > button { padding: 14px 10px; border-radius: 0 12px 12px 0; background: #2a211a; color: #fff; writing-mode: vertical-rl; }
    #tune.open { left: 8px; right: 8px; top: 8px; padding: 10px 14px 12px; border-radius: 16px; background: #fffdf9; box-shadow: 0 8px 30px rgb(42 33 26 / 0.4); }
    #tune.open > button { display: none; }
    #tune:not(.open) > div { display: none; }
    #tune label { display: block; }
    #tune label span { display: flex; justify-content: space-between; align-items: baseline; gap: 8px; }
    #tune label i { font-style: normal; font-weight: 500; font-size: 11px; color: #54483d; }
    #tune input { display: block; width: 100%; height: 30px; margin: 0; accent-color: #1b5f34; }
    #tune nav { display: flex; gap: 8px; margin-top: 4px; }
    #tune nav button { flex: 1; min-height: 44px; border-radius: 10px; background: #ece4da; font-weight: 650; }`;

  addEventListener("DOMContentLoaded", () => {
    document.head.append(Object.assign(document.createElement("style"), { textContent: LOOK }), sheet);
    show();
    const box = Object.assign(document.createElement("div"), { id: "tune" });
    const inside = document.createElement("div");
    const key = (text, press) => Object.assign(document.createElement("button"), { textContent: text, onclick: press });
    const inputs = Object.entries(SLIDERS).map(([name, [title, low, high, min, max, normal]]) => {
      const input = Object.assign(document.createElement("input"), { type: "range", min, max, step: 0.01, value: at[name] });
      input.setAttribute("aria-label", title);
      input.oninput = () => {
        at[name] = Number(input.value);
        show();
        tell();
      };
      const label = document.createElement("label");
      const head = document.createElement("span");
      const end = (text) => Object.assign(document.createElement("i"), { textContent: text });
      head.append(end(low), title, end(high));
      label.append(head, input);
      inside.append(label);
      return () => {
        at[name] = normal;
        input.value = normal;
      };
    });
    const nav = document.createElement("nav");
    const room = key("See it dark", () => {
      dark = !dark;
      room.textContent = dark ? "See it light" : "See it dark";
      for (const fn of told) fn();
    });
    nav.append(
      key("Start again", () => {
        inputs.forEach((back) => back());
        show();
        tell();
      }),
      room,
      key("Hide", () => box.classList.remove("open")),
    );
    inside.append(nav);
    box.append(key("Look", () => box.classList.add("open")), inside);
    document.body.append(box);
  });
})();
