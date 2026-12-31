// How evenly the phone page scrolls. `pc.mjs --measure` adds this to the page it serves; the page itself knows nothing
// of it. It scrolls Home up and down by itself, with one part of the page switched off at a time, and sends the PC how
// the frames came. A finger that rests on the screen keeps the phone awake and as quick as it is while scrolling.
(async () => {
  /// What is switched off, as CSS. "as it is" runs first and last.
  const PARTS = {
    "as it is": "",
    "no room": ".backdrop { display: none !important; }",
    "no glass": ".glass { -webkit-backdrop-filter: none !important; backdrop-filter: none !important; }",
    "a plain bar": ".pour { display: none !important; } .edge path { filter: none !important; } .glass, .small .face { box-shadow: none !important; }",
    "no tabs, no player": ".dock { display: none !important; }",
    "page only": ".dock, .backdrop { display: none !important; }",
  };
  const CYCLE_MS = 2400;
  const PASSES = 3;
  const FAR = 1800;

  const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
  const room = () => document.documentElement.scrollHeight - window.innerHeight;
  const ready = () => document.querySelector("main .sheet.top .section-title") && document.querySelector(".small .cover") && room() > 1000;
  while (!ready()) await sleep(200);

  const css = document.head.appendChild(document.createElement("style"));
  const cloth = document.body.appendChild(document.createElement("div"));
  cloth.style.cssText = "position:fixed;inset:0;z-index:99;touch-action:none";
  const note = cloth.appendChild(document.createElement("p"));
  note.style.cssText =
    "position:absolute;left:16px;right:16px;top:40%;margin:0;padding:14px;border-radius:12px;background:#17120e;color:#f2ece6;font-weight:600;text-align:center";
  note.textContent = "Put a finger on the screen and leave it there for a minute. The page scrolls by itself.";
  await new Promise((start) => {
    cloth.addEventListener("pointerdown", start, { once: true });
    window.startMeasuring = start;
  });
  note.style.top = "12px";

  const sorted = (list) => [...list].sort((a, b) => a - b);
  const at = (list, part) => sorted(list)[Math.min(list.length - 1, Math.floor(list.length * part))] ?? 0;

  /// One run: the time between frames, and how long the page's own work in each took.
  async function run() {
    const far = Math.min(FAR, room());
    const gaps = [];
    const work = [];
    const line = new MessageChannel();
    let began = 0;
    line.port1.onmessage = () => work.push(performance.now() - began);
    await new Promise((done) => {
      let first = 0;
      let last = 0;
      const step = (now) => {
        began = performance.now();
        first ||= now;
        if (last) gaps.push(now - last);
        last = now;
        const t = now - first;
        window.scrollTo(0, (far * (1 - Math.cos((2 * Math.PI * t) / CYCLE_MS))) / 2);
        // Comes after this frame's style, layout and paint.
        line.port2.postMessage(0);
        if (t < CYCLE_MS) requestAnimationFrame(step);
        else done();
      };
      requestAnimationFrame(step);
    });
    return { gaps: gaps.slice(3), work: work.slice(3) };
  }

  const found = Object.fromEntries(Object.keys(PARTS).map((name) => [name, { gaps: [], work: [] }]));
  const names = Object.keys(PARTS);
  // There and back, so that a phone that gets warm does not count against the last ones.
  const order = Array.from({ length: PASSES }, (_, i) => (i % 2 ? [...names].reverse() : names)).flat();
  for (const [i, name] of order.entries()) {
    note.textContent = `${i + 1} of ${order.length}`;
    css.textContent = PARTS[name];
    window.scrollTo(0, 0);
    await sleep(350);
    const { gaps, work } = await run();
    found[name].gaps.push(...gaps);
    found[name].work.push(...work);
  }
  css.textContent = "";
  window.scrollTo(0, 0);

  const frame = Math.min(...Object.values(found).map(({ gaps }) => at(gaps, 0.5)));
  const parts = Object.entries(found).map(([name, { gaps, work }]) => ({
    name,
    frames: gaps.length,
    perSecond: Math.round((1000 * gaps.length) / gaps.reduce((sum, gap) => sum + gap, 0)),
    /// Frames that missed at least one turn of the screen.
    late: Math.round((1000 * gaps.filter((gap) => gap > frame * 1.5).length) / gaps.length) / 10,
    worst: Math.round(at(gaps, 0.99)),
    work: Math.round(10 * at(work, 0.5)) / 10,
    workMost: Math.round(10 * at(work, 0.95)) / 10,
  }));
  await fetch("/measured", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ agent: navigator.userAgent, screen: [innerWidth, innerHeight, devicePixelRatio], frame: Math.round(frame * 10) / 10, parts }),
  });
  note.textContent = "Done, thank you. The result is on the PC.";
  window.measured = true;
  cloth.style.pointerEvents = "none";
})();
