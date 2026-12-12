#!/usr/bin/env node
// Walks the UI's shape in headless Chrome against a running playground (#337, #338): the
// four top-level pages, every old address landing on its new one, a Warning raised on disk
// showing at the top of the Library without a reload and dismissed in one browser hiding in
// a second, and the search bar finding a held Title and the metadata source's, one click
// making a Want and a second click not another. `--shots <dir>` saves screenshots. Needs the
// playground's Library folder (`--library`) to raise the Warnings. Usage: playground/README.md.
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values: opts } = parseArgs({
  options: {
    url: { type: "string", default: "http://127.0.0.1:7979" },
    library: { type: "string" },
    shots: { type: "string" },
    email: { type: "string", default: "test@playground.invalid" },
    password: { type: "string", default: "playground" },
    chrome: { type: "string", default: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" },
    "debug-port": { type: "string", default: "9335" },
  },
});
if (!opts.library) throw new Error("--library: the playground Root's folder, where Warnings are raised");
const BASE = opts.url.replace(/\/$/, "");
const WITHIN_MS = 20_000;

const MOVED = [
  ["/disk", "/settings/disk"],
  ["/warnings", "/settings/warnings"],
  ["/profiles", "/settings/profiles"],
  ["/config", "/settings/config"],
  ["/account", "/settings/account"],
  ["/add", "/"],
];

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

class Cdp {
  constructor(ws) {
    this.ws = ws;
    this.next = 1;
    this.pending = new Map();
    ws.addEventListener("message", (message) => {
      const data = JSON.parse(message.data);
      if (!data.id || !this.pending.has(data.id)) return;
      const { resolve, reject } = this.pending.get(data.id);
      this.pending.delete(data.id);
      if (data.error) reject(new Error(`${data.error.message} (${data.error.code})`));
      else resolve(data.result);
    });
  }
  static async connect(url) {
    const ws = new WebSocket(url);
    await new Promise((resolve, reject) => {
      ws.addEventListener("open", resolve, { once: true });
      ws.addEventListener("error", reject, { once: true });
    });
    return new Cdp(ws);
  }
  send(method, params = {}, sessionId) {
    const id = this.next++;
    this.ws.send(JSON.stringify({ id, method, params, sessionId }));
    return new Promise((resolve, reject) => this.pending.set(id, { resolve, reject }));
  }
}

async function launch() {
  const profile = mkdtempSync(join(tmpdir(), "bowerbird-flows-"));
  const chrome = spawn(
    opts.chrome,
    [
      "--headless=new",
      `--remote-debugging-port=${opts["debug-port"]}`,
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-networking",
      "about:blank",
    ],
    { stdio: "ignore" },
  );
  for (let i = 0; i < 50; i++) {
    try {
      const response = await fetch(`http://127.0.0.1:${opts["debug-port"]}/json/version`);
      const { webSocketDebuggerUrl } = await response.json();
      return { chrome, profile, cdp: await Cdp.connect(webSocketDebuggerUrl) };
    } catch {
      await sleep(200);
    }
  }
  chrome.kill();
  throw new Error("Chrome did not open its DevTools port");
}

/** A tab in its own browser context: its own cookies, its own Live stream. */
class Tab {
  static async open(cdp, name) {
    const { browserContextId } = await cdp.send("Target.createBrowserContext");
    const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank", browserContextId });
    const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
    const tab = new Tab(cdp, sessionId, name);
    await tab.send("Page.enable");
    await tab.send("Runtime.enable");
    await tab.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 860, deviceScaleFactor: 1, mobile: false });
    await tab.send("Page.navigate", { url: `${BASE}/` });
    await tab.until("the page to load", "document.readyState === 'complete'");
    const status = await tab.evaluate(`fetch("/auth/sign-in", {
      method: "POST", headers: {"content-type": "application/json"},
      body: JSON.stringify({ email: ${JSON.stringify(opts.email)}, password: ${JSON.stringify(opts.password)} }),
    }).then((r) => r.status)`);
    if (status >= 400) throw new Error(`sign-in answered ${status}`);
    await tab.load("/");
    return tab;
  }
  constructor(cdp, sessionId, name) {
    this.cdp = cdp;
    this.sessionId = sessionId;
    this.name = name;
  }
  send(method, params) {
    return this.cdp.send(method, params, this.sessionId);
  }
  async evaluate(expression) {
    const result = await this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(`${expression}: ${result.exceptionDetails.exception?.description ?? result.exceptionDetails.text}`);
    return result.result.value;
  }
  /** Until `expression` is truthy in the page; its value. */
  async until(what, expression) {
    const start = Date.now();
    let last;
    while (Date.now() - start < WITHIN_MS) {
      last = await this.evaluate(expression).catch(() => undefined);
      if (last) return last;
      await sleep(50);
    }
    throw new Error(`${this.name}: no ${what} within ${WITHIN_MS} ms (last: ${JSON.stringify(last)})`);
  }
  /** A full page load of `path`, signed in, header drawn. */
  async load(path) {
    await this.send("Page.navigate", { url: `${BASE}${path}` });
    await this.until("header", "document.readyState === 'complete' && !!document.querySelector('.site-header nav')");
  }
  call(name, args = {}) {
    return this.evaluate(`fetch("/api/v1/operations/${name}", {
      method: "POST", headers: {"content-type": "application/json"}, body: ${JSON.stringify(JSON.stringify(args))},
    }).then(async (r) => { const body = await r.json(); if (!r.ok) throw new Error(JSON.stringify(body)); return body; })`);
  }
  async shot(name) {
    if (!opts.shots) return;
    mkdirSync(opts.shots, { recursive: true });
    const { data } = await this.send("Page.captureScreenshot", { format: "png" });
    const path = join(opts.shots, name);
    writeFileSync(path, Buffer.from(data, "base64"));
    console.log(`screenshot: ${path}`);
  }
  async key(key, code, text) {
    await this.send("Input.dispatchKeyEvent", { type: "keyDown", key, code, text });
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", key, code });
  }
}

const lineTexts = `[...document.querySelectorAll('.warning-line > a')].map((a) => a.textContent).join('\\n')`;

function check(ok, what) {
  if (!ok) throw new Error(what);
  console.log(`ok: ${what}`);
}

async function main() {
  const { chrome, profile, cdp } = await launch();
  try {
    const one = await Tab.open(cdp, "first browser");
    const two = await Tab.open(cdp, "second browser");

    const nav = await one.evaluate(`[...document.querySelectorAll('.site-header nav a')].map((a) => a.textContent.replace(/\\d+$/, ''))`);
    check(JSON.stringify(nav) === JSON.stringify(["Library", "Wants", "Activity", "Settings"]), `four top-level pages: ${nav}`);

    for (const [from, to] of MOVED) {
      await one.load(from);
      const at = await one.until(`${from} to move`, `location.pathname !== ${JSON.stringify(from)} && location.pathname`);
      check(at === to, `${from} lands on ${to}`);
    }
    check(await one.evaluate("document.activeElement?.getAttribute('role') === 'combobox'"), "/add puts the cursor in the search bar");

    await one.load("/");
    await two.load("/");
    await one.until("the Library", "!document.querySelector('.loading')");
    await one.shot("library-no-warnings.png");

    // Two films on disk, scanned, then deleted by hand: a file_gone Warning each.
    const stamp = Date.now().toString(36);
    const films = [`Flows ${stamp} Heat (1995)`, `Flows ${stamp} Up (2009)`];
    for (const film of films) {
      mkdirSync(join(opts.library, film), { recursive: true });
      writeFileSync(join(opts.library, film, `${film}.mkv`), "video");
    }
    await one.call("library_scan", {});
    for (const film of films) rmSync(join(opts.library, film), { recursive: true });
    // Neither tab reloads from here: a reload would drop these marks.
    for (const tab of [one, two]) await tab.evaluate("window.flowsMark = 1");
    await one.call("library_scan", { confirm_gone: true });
    for (const tab of [one, two]) {
      await tab.until(
        "both Warnings at the top of the Library",
        `${JSON.stringify(films)}.every((film) => (${lineTexts}).includes(film.split(' (')[0])) && ${lineTexts}`,
      );
      check(await tab.evaluate("window.flowsMark === 1"), `${tab.name}: both Warnings arrived without a reload`);
    }
    await one.shot("library-two-warnings.png");

    const heat = films[0].split(" (")[0];
    await one.evaluate(`[...document.querySelectorAll('.warning-line')].find((li) => li.textContent.includes(${JSON.stringify(heat)})).querySelector('.dismiss').click()`);
    await two.until("the dismissed Warning to leave", `!(${lineTexts}).includes(${JSON.stringify(heat)})`);
    check(await two.evaluate("window.flowsMark === 1"), "dismissed in one browser, gone from the second without a reload");
    const listed = await one.call("warning_list", { dismissed: true });
    check(listed.items.some((w) => w.message.includes(heat) && w.dismissed?.by), "the dismissal is recorded on the Warning, which stays open");

    await one.evaluate(`document.querySelector('a[href="/settings"]').click()`);
    await one.until("the Settings list", "!!document.querySelector('.settings-entries')");
    await one.shot("settings.png");

    // A held Dune, then typing its name from a page that is not the Library.
    await one.call("want_add", { kind: "film", name: "Dune", year: 2021, profile_id: "1080p" });
    await one.evaluate(`document.querySelector('a[href="/activity"]').click()`);
    await one.until("Activity", "location.pathname === '/activity'");
    await one.key("/", "Slash", "/");
    check(await one.evaluate("document.activeElement?.getAttribute('role') === 'combobox'"), "/ puts the cursor in the search bar");
    await one.send("Input.insertText", { text: "dune" });
    const found = await one.until(
      "a held Dune and the metadata source's Dunes",
      `(() => {
        const groups = [...document.querySelectorAll('.search-panel ul')];
        const held = groups[0]?.textContent.includes('Dune');
        const rows = [...(groups[1]?.querySelectorAll('.search-row') ?? [])].filter((r) => r.textContent.includes('Dune'));
        return held && rows.length >= 2 && rows.map((r) => r.textContent);
      })()`,
    );
    check(true, `held and found: ${found.length} Dunes from the metadata source`);
    await one.shot("search.png");

    const wanted = async () =>
      (await one.call("want_list", { limit: 500 })).items.filter((w) => w.title.name === "Dune" && w.title.year === 1984).length;
    const before = await wanted();
    const row = `[...document.querySelectorAll('.search-panel ul')[1].querySelectorAll('.search-row')].find((r) => r.textContent.includes('(1984)'))`;
    const offered = await one.evaluate(`${row}?.textContent.includes('+ Want')`);
    check(offered, "Dune (1984) is offered to want");
    await one.evaluate(`${row}.querySelector('.search-main').click()`);
    await one.until("the panel to say it is wanted", `${row}?.querySelector('.notice')?.textContent.includes('Wanted')`);
    check((await wanted()) === before + 1, "one click made a Want");
    await one.evaluate(`${row}.querySelector('.search-main').click()`);
    await one.until("the second click to open the Want", "location.pathname.startsWith('/wants/want_')");
    check((await wanted()) === before + 1, "a second click opened the Want and made no other");

    // Keys, on a phone-wide window.
    await one.send("Emulation.setDeviceMetricsOverride", { width: 400, height: 800, deviceScaleFactor: 1, mobile: true });
    await one.key("/", "Slash", "/");
    await one.send("Input.insertText", { text: "dune" });
    await one.until("the panel", "document.querySelectorAll('.search-panel .search-row').length >= 2");
    const first = await one.evaluate("document.activeElement.getAttribute('aria-activedescendant')");
    await one.key("ArrowDown", "ArrowDown");
    const second = await one.until("the next row chosen", `document.activeElement.getAttribute('aria-activedescendant') !== ${JSON.stringify(first)} && document.activeElement.getAttribute('aria-activedescendant')`);
    check(second && first !== second, "an arrow key moves through the results");
    const fits = await one.evaluate("(() => { const r = document.querySelector('.search-panel').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; })()");
    check(fits, "the panel fits a narrow window");
    await one.shot("search-narrow.png");
    await one.key("Escape", "Escape");
    await one.until("the panel to close", "!document.querySelector('.search-panel') && document.activeElement?.getAttribute('role') !== 'combobox'");
    check(true, "Escape closes the panel and leaves the field");
    console.log("all flows passed");
  } finally {
    chrome.kill();
    await sleep(300);
    rmSync(profile, { recursive: true, force: true });
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
