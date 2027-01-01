// Two headless browsers with one set of commands, for check.mjs: Chromium over the DevTools protocol and Firefox over
// WebDriver BiDi. No package is needed. Each run gets a throwaway profile, and fingers are real touch input, so the
// browser scrolls by itself as on a phone.

import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";

const { env } = process;
const PLACES = {
  chromium: [
    env.PHONE_CHROMIUM,
    ...[env.ProgramFiles, env["ProgramFiles(x86)"], env.LOCALAPPDATA].filter(Boolean).flatMap((dir) => [
      path.join(dir, "Google/Chrome/Application/chrome.exe"),
      path.join(dir, "Microsoft/Edge/Application/msedge.exe"),
      path.join(dir, "BraveSoftware/Brave-Browser/Application/brave.exe"),
    ]),
    "/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser",
  ],
  firefox: [
    env.PHONE_FIREFOX,
    ...[env.ProgramFiles, env.LOCALAPPDATA].filter(Boolean).map((dir) => path.join(dir, "Mozilla Firefox/firefox.exe")),
    "/usr/bin/firefox",
  ],
};

/// Where the browser is, or null. `PHONE_CHROMIUM` and `PHONE_FIREFOX` name another one.
export const find = (name) => PLACES[name].find((file) => file && existsSync(file)) ?? null;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/// The keys a check presses: what Chromium calls them and their number, and WebDriver's character.
const KEYS = {
  Tab: [9, "\uE004"], Enter: [13, "\uE007"], Escape: [27, "\uE00C"], Shift: [16, "\uE008"],
  ArrowLeft: [37, "\uE012"], ArrowUp: [38, "\uE013"], ArrowRight: [39, "\uE014"], ArrowDown: [40, "\uE015"],
};

/// A line to the browser: numbered requests, their answers, and events. When the browser dies, whatever still waits for
/// an answer fails, and so does whatever is asked after it.
async function connect(url, onEvent) {
  const ws = new WebSocket(url);
  await new Promise((resolve, reject) => {
    ws.onopen = resolve;
    ws.onerror = () => reject(new Error(`no answer at ${url}`));
  });
  let id = 0;
  const waiting = new Map();
  ws.onmessage = (message) => {
    const data = JSON.parse(message.data);
    const asked = waiting.get(data.id);
    if (!asked) return onEvent(data);
    waiting.delete(data.id);
    if (data.error) asked.reject(new Error(`${asked.method}: ${data.message ?? data.error.message ?? data.error}`));
    else asked.resolve(data.result);
  };
  ws.onclose = () => {
    for (const asked of waiting.values()) asked.reject(new Error(`${asked.method}: the browser is gone`));
    waiting.clear();
  };
  return {
    send: (method, params = {}) =>
      new Promise((resolve, reject) => {
        if (ws.readyState !== WebSocket.OPEN) return reject(new Error(`${method}: the browser is gone`));
        waiting.set((id += 1), { resolve, reject, method });
        ws.send(JSON.stringify({ id, method, params }));
      }),
    close: () => ws.close(),
  };
}

async function gone(child, profile) {
  await Promise.race([new Promise((resolve) => child.once("exit", resolve)), sleep(4000)]);
  if (child.exitCode === null) child.kill();
  await sleep(300);
  await rm(profile, { recursive: true, force: true, maxRetries: 8, retryDelay: 250 }).catch(() => {});
}

async function chromium(dir, { width, height, light, still, contrast, lang = "en-US" }) {
  const profile = await mkdtemp(path.join(dir, "chromium-"));
  const child = spawn(
    find("chromium"),
    [
      "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--disable-extensions",
      "--no-default-browser-check", "--disable-background-networking", "--disable-component-update", "--disable-sync",
      "--disable-default-apps", "--mute-audio", "--hide-scrollbars", `--accept-lang=${lang}`, "about:blank",
    ],
    { stdio: "ignore" },
  );
  const file = path.join(profile, "DevToolsActivePort");
  for (let i = 0; !existsSync(file) && i < 150; i += 1) await sleep(100);
  await sleep(150);
  const [port] = (await readFile(file, "utf8")).split("\n");
  const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const log = [];
  const line = await connect(targets.find((target) => target.type === "page").webSocketDebuggerUrl, ({ method, params }) => {
    if (method === "Runtime.exceptionThrown") {
      log.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    } else if (method === "Runtime.consoleAPICalled" && ["error", "warning"].includes(params.type)) {
      log.push(params.args.map((arg) => arg.value ?? arg.description).join(" "));
    } else if (method === "Log.entryAdded" && ["error", "warning"].includes(params.entry.level)) {
      log.push(`${params.entry.text} ${params.entry.url ?? ""}`);
    }
  });
  await Promise.all([line.send("Page.enable"), line.send("Runtime.enable"), line.send("Log.enable")]);
  await line.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
  await line.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
  await line.send("Emulation.setEmulatedMedia", {
    features: [
      { name: "prefers-color-scheme", value: light ? "light" : "dark" },
      { name: "prefers-reduced-motion", value: still ? "reduce" : "no-preference" },
      { name: "forced-colors", value: contrast ? "active" : "none" },
    ],
  });
  const finger = (type, at) => line.send("Input.dispatchTouchEvent", { type, touchPoints: at ? [{ x: at[0], y: at[1] }] : [] });
  return {
    log,
    /// Scrolls the page by `by` px with a finger at `at`.
    scroll(at, by, ms) {
      return this.drag(at, [at[0], at[1] - by], ms, 40);
    },
    goto: async (url) => {
      await line.send("Page.navigate", { url });
    },
    eval: async (code) => {
      const answer = await line.send("Runtime.evaluate", { expression: code, awaitPromise: true, returnByValue: true });
      if (answer.exceptionDetails) throw new Error(answer.exceptionDetails.exception?.description ?? answer.exceptionDetails.text);
      return answer.result.value;
    },
    shot: async (to) => {
      const { data } = await line.send("Page.captureScreenshot", { format: "png" });
      await writeFile(to, Buffer.from(data, "base64"));
    },
    /// A finger goes down at `from`, moves to `to` in `ms`, rests for `rest`, and lifts. It does not wait for the
    /// page on its way: a finger that a slow frame slows down is no longer quick.
    drag: async (from, to, ms, rest = 0) => {
      await finger("touchStart", from);
      const steps = Math.max(2, Math.round(ms / 16));
      const began = performance.now();
      const moves = [];
      for (let i = 1; i <= steps; i += 1) {
        const late = began + (i * ms) / steps - performance.now();
        if (late > 0) await sleep(late);
        moves.push(finger("touchMove", [0, 1].map((axis) => from[axis] + ((to[axis] - from[axis]) * i) / steps)));
      }
      if (rest) await sleep(rest);
      await Promise.all([...moves, finger("touchEnd")]);
    },
    tap: async (at) => {
      await finger("touchStart", at);
      await sleep(40);
      await finger("touchEnd");
    },
    /// Presses a key of `KEYS`, with Shift held if `back`.
    key: async (key, back = false) => {
      const press = { key, code: key, windowsVirtualKeyCode: KEYS[key][0], modifiers: back ? 8 : 0, ...(key === "Enter" ? { text: "\r" } : {}) };
      await line.send("Input.dispatchKeyEvent", { type: "keyDown", ...press });
      await line.send("Input.dispatchKeyEvent", { type: "keyUp", ...press, text: undefined });
    },
    close: async () => {
      await line.send("Browser.close").catch(() => {});
      line.close();
      await gone(child, profile);
    },
  };
}

async function firefox(dir, { width, height, light, still, lang = "en-US" }) {
  const profile = await mkdtemp(path.join(dir, "firefox-"));
  const prefs = {
    "browser.shell.checkDefaultBrowser": false,
    "datareporting.policy.dataSubmissionEnabled": false,
    "toolkit.telemetry.enabled": false,
    "app.update.enabled": false,
    "browser.startup.homepage_override.mstone": "ignore",
    "intl.accept_languages": `${lang}, en`,
    "dom.w3c_touch_events.enabled": 1,
    // Its fingers go the way a real one goes, so it scrolls with them, and begins to as soon as on a phone.
    "remote.events.async.touch.enabled": true,
    "apz.touch_start_tolerance": "0.06",
    "apz.touch_move_tolerance": "0.03",
    "layout.css.prefers-color-scheme.content-override": light ? 1 : 0,
    "ui.prefersReducedMotion": still ? 1 : 0,
  };
  const lines = Object.entries(prefs).map(([name, value]) => `user_pref(${JSON.stringify(name)}, ${JSON.stringify(value)});`);
  await writeFile(path.join(profile, "user.js"), lines.join("\n"));
  const child = spawn(
    find("firefox"),
    ["--headless", "--no-remote", "--new-instance", "--profile", profile, "--remote-debugging-port", "0"],
    // What lies outside its window gets no touch.
    { stdio: ["ignore", "pipe", "pipe"], env: { ...env, MOZ_HEADLESS_WIDTH: "1000", MOZ_HEADLESS_HEIGHT: "1200" } },
  );
  const endpoint = await new Promise((resolve, reject) => {
    let said = "";
    const timer = setTimeout(() => reject(new Error(`Firefox did not start: ${said}`)), 30_000);
    const read = (part) => {
      said += part;
      const found = said.match(/WebDriver BiDi listening on (ws:\/\/\S+)/);
      if (!found) return;
      clearTimeout(timer);
      resolve(found[1]);
    };
    child.stderr.on("data", read);
    child.stdout.on("data", read);
  });
  const log = [];
  const line = await connect(`${endpoint}/session`, ({ method, params }) => {
    if (method === "log.entryAdded" && ["error", "warn"].includes(params.level)) log.push(params.text);
  });
  await line.send("session.new", { capabilities: {} });
  await line.send("session.subscribe", { events: ["log.entryAdded"] });
  const { context } = await line.send("browsingContext.create", { type: "tab" });
  await line.send("browsingContext.setViewport", { context, viewport: { width, height }, devicePixelRatio: 2 });
  const finger = (actions) =>
    line.send("input.performActions", {
      context,
      actions: [{ type: "pointer", id: "finger", parameters: { pointerType: "touch" }, actions }],
    });
  const move = ([x, y], duration = 0) => ({ type: "pointerMove", x: Math.round(x), y: Math.round(y), duration });
  const down = { type: "pointerDown", button: 0 };
  const up = { type: "pointerUp", button: 0 };
  return {
    log,
    goto: (url) => line.send("browsingContext.navigate", { context, url, wait: "complete" }),
    eval: async (code) => {
      const answer = await line.send("script.evaluate", {
        expression: `(async () => JSON.stringify((await (${code})) ?? null))()`,
        target: { context },
        awaitPromise: true,
      });
      if (answer.type === "exception") throw new Error(answer.exceptionDetails.text);
      return JSON.parse(answer.result.value);
    },
    shot: async (to) => {
      const { data } = await line.send("browsingContext.captureScreenshot", { context });
      await writeFile(to, Buffer.from(data, "base64"));
    },
    scroll(at, by, ms) {
      return this.drag(at, [at[0], at[1] - by], ms, 40);
    },
    drag: (from, to, ms, rest = 0) =>
      finger([move(from), down, move(to, ms), ...(rest ? [{ type: "pause", duration: rest }] : []), up]),
    tap: (at) => finger([move(at), down, { type: "pause", duration: 40 }, up]),
    key: (key, back = false) => {
      const press = [{ type: "keyDown", value: KEYS[key][1] }, { type: "keyUp", value: KEYS[key][1] }];
      const shift = (type) => ({ type, value: KEYS.Shift[1] });
      const actions = back ? [shift("keyDown"), ...press, shift("keyUp")] : press;
      return line.send("input.performActions", { context, actions: [{ type: "key", id: "keys", actions }] });
    },
    close: async () => {
      await line.send("browser.close").catch(() => {});
      line.close();
      await gone(child, profile);
    },
  };
}

/// Opens `name` ("chromium" or "firefox") as a phone of `width` × `height`. `light` and `still` are the phone's own
/// settings for a light theme and for less motion; `contrast` is a contrast theme (Chromium only), `lang` its language.
export const launch = (name, dir, screen) => ({ chromium, firefox })[name](dir, screen);
