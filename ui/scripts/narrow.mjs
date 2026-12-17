#!/usr/bin/env node
// Loads every page in headless Chrome at a phone's width (390 px) and fails when one is wider
// than the window, naming the elements that stick out (#409), when a panel head's title and
// side overlap (#715), when a head label wraps at any width (#2005), or on a console error or
// uncaught exception. Pages: the Library and its filters, Wants, every Want and every Title page,
// Activity with every Job's story open, Compare with every row open, every Warning, every Settings
// page and Tracker page, the search panel and the add dialog. It also fails when a Title card's
// poster does not load or the first one starts below the first screen (#2011), at each wider
// `--widths` width when two `ColumnTable`s of one kind do not line up (#2006), and at every width
// when a row of Title cards puts their state lines at different heights (#2010). `--shots <dir>`
// saves each page at every `--widths` width; `--only <prefix>` checks only the pages whose name
// starts with it, such as `settings` (the search pages call the metadata services). Needs a running
// Bowerbird with something in it, such as a Local run (local/README.md).
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { CHROME, OVERFLOW } from "./overflow.mjs";

const { values: opts } = parseArgs({
  options: {
    url: { type: "string", default: "http://127.0.0.1:7979" },
    email: { type: "string", default: "root@root.local" },
    password: { type: "string" },
    chrome: { type: "string", default: CHROME },
    "debug-port": { type: "string", default: "9336" },
    shots: { type: "string" },
    widths: { type: "string", default: "390" },
    only: { type: "string", default: "" },
  },
});
if (!opts.password) throw new Error("--password: the account's password");
const BASE = opts.url.replace(/\/$/, "");
const NARROW = 390;
// The UI's `SESSION_KEY` (ui/src/api.ts): pages read the Session from local storage.
const SESSION_KEY = "bowerbird.session";
const WITHIN_MS = 20_000;
const SETTINGS = Object.keys(JSON.parse(readFileSync(new URL("../src/settings-homes.json", import.meta.url))));
const widths = [...new Set([NARROW, ...opts.widths.split(",").map(Number)])];

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

class Cdp {
  constructor(ws) {
    this.ws = ws;
    this.next = 1;
    this.pending = new Map();
    this.onEvent = () => {};
    ws.addEventListener("message", (message) => {
      const data = JSON.parse(message.data);
      if (data.method) return this.onEvent(data);
      if (!data.id || !this.pending.has(data.id)) return;
      const { resolve, reject } = this.pending.get(data.id);
      this.pending.delete(data.id);
      if (data.error) reject(new Error(`${data.error.message} (${data.error.code})`));
      else resolve(data.result);
    });
  }
  send(method, params = {}, sessionId) {
    const id = this.next++;
    this.ws.send(JSON.stringify({ id, method, params, sessionId }));
    return new Promise((resolve, reject) => this.pending.set(id, { resolve, reject }));
  }
}

async function launch() {
  const profile = mkdtempSync(join(tmpdir(), "bowerbird-narrow-"));
  const args = ["--headless=new", `--remote-debugging-port=${opts["debug-port"]}`, `--user-data-dir=${profile}`];
  const chrome = spawn(opts.chrome, [...args, "--no-first-run", "--hide-scrollbars", "about:blank"], { stdio: "ignore" });
  for (let i = 0; i < 50; i++) {
    try {
      const { webSocketDebuggerUrl } = await (await fetch(`http://127.0.0.1:${opts["debug-port"]}/json/version`)).json();
      const ws = new WebSocket(webSocketDebuggerUrl);
      await new Promise((resolve, reject) => {
        ws.addEventListener("open", resolve, { once: true });
        ws.addEventListener("error", reject, { once: true });
      });
      return { chrome, profile, cdp: new Cdp(ws) };
    } catch {
      await sleep(200);
    }
  }
  chrome.kill();
  throw new Error("Chrome did not open its DevTools port");
}

class Tab {
  constructor(cdp, sessionId) {
    this.cdp = cdp;
    this.sessionId = sessionId;
  }
  send(method, params) {
    return this.cdp.send(method, params, this.sessionId);
  }
  async evaluate(expression) {
    const result = await this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(`${expression}: ${result.exceptionDetails.exception?.description ?? result.exceptionDetails.text}`);
    return result.result.value;
  }
  async until(what, expression) {
    const start = Date.now();
    let last;
    while (Date.now() - start < WITHIN_MS) {
      last = await this.evaluate(expression).catch(() => undefined);
      if (last) return last;
      await sleep(50);
    }
    throw new Error(`no ${what} within ${WITHIN_MS} ms (last: ${JSON.stringify(last)})`);
  }
  call(name, args = {}) {
    return this.evaluate(`fetch("/api/v1/operations/${name}", {
      method: "POST", body: ${JSON.stringify(JSON.stringify(args))},
      headers: {"content-type": "application/json", authorization: "Bearer " + localStorage.getItem(${JSON.stringify(SESSION_KEY)})},
    }).then(async (r) => { const body = await r.json(); if (!r.ok) throw new Error(JSON.stringify(body)); return body; })`);
  }
  width(width) {
    return this.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: width <= NARROW });
  }
  /** Loaded, drawn, nothing loading and every image in the window settled: posters load lazily. */
  async settled(path) {
    await this.until(
      `${path} drawn`,
      `document.readyState === 'complete' && !!document.querySelector('.site-header nav') && !document.querySelector('.loading') &&
       [...document.images].every((img) => img.complete || img.getBoundingClientRect().top > innerHeight)`,
    );
  }
  /** The whole page in one window, so nothing scrolls out of it and every poster loads. */
  async tall(path, width) {
    const height = await this.evaluate("document.documentElement.scrollHeight");
    await this.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width <= NARROW });
    await this.settled(path);
  }
}

/**
 * Selects narrower than their chosen option's text and padding: a name cut short. The arrow is
 * drawn inside the right padding (style.css `select`), so it needs no room of its own.
 */
const CUT_SELECTS = `(() => {
  const ruler = document.createElement('span');
  ruler.style.cssText = 'position:absolute;visibility:hidden;white-space:pre';
  document.body.append(ruler);
  const cut = [...document.querySelectorAll('select')].filter((select) => {
    const style = getComputedStyle(select);
    ruler.style.font = style.font;
    ruler.textContent = select.selectedOptions[0]?.textContent ?? '';
    const room = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
    // clientWidth rounds to whole pixels; the 0.5 absorbs sub-pixel rounding, not arrow room.
    const inner = select.getBoundingClientRect().width - parseFloat(style.borderLeftWidth) - parseFloat(style.borderRightWidth);
    return inner > 0 && ruler.getBoundingClientRect().width + room > inner + 0.5;
  }).map((select) => select.selectedOptions[0]?.textContent);
  ruler.remove();
  return cut;
})()`;

/** Panel heads whose title and side draw on each other: a long id beside a file name and pills. */
const OVERLAPS = `[...document.querySelectorAll('.panel-head')].filter((head) => {
  const [title, side] = head.children;
  if (!side) return false;
  const boxes = (el) => { const range = document.createRange(); range.selectNodeContents(el); return [...range.getClientRects()]; };
  const sides = boxes(side);
  return boxes(title).some((a) => sides.some((b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1));
}).map((head) => head.innerText.replace(/\\s+/g, ' ').trim().slice(0, 60))`;

/** `ColumnTable`s of one kind whose columns start at different x: each kind with its lefts per table. */
const MISALIGNED = `(() => {
  const kinds = new Map();
  for (const table of document.querySelectorAll('table.columns')) {
    const row = [...table.rows].find((row) => row.offsetParent);
    if (!row || getComputedStyle(table).display !== 'table') continue;
    const lefts = [...row.cells].map((cell) => Math.round(cell.getBoundingClientRect().left));
    kinds.set(table.dataset.columns, [...(kinds.get(table.dataset.columns) ?? []), lefts.join(',')]);
  }
  return [...kinds].filter(([, lefts]) => new Set(lefts).size > 1).map(([kind, lefts]) => kind + ': ' + [...new Set(lefts)].join(' | '));
})()`;

/** A Title or Want head's labels that break onto a second line (#2005): the label column fits the longest whole. */
const WRAPPED_LABELS = `[...document.querySelectorAll('.title-head .facts dt')].filter((label) => {
  const range = document.createRange();
  range.selectNodeContents(label);
  return new Set([...range.getClientRects()].map((rect) => Math.round(rect.top))).size > 1;
}).map((label) => label.innerText.trim())`;

/** Each row of Title cards whose state lines do not sit level, with each card's offset from its top (#2010). */
const UNEVEN = `(() => {
  const rows = new Map();
  for (const card of document.querySelectorAll('.grid .card')) {
    const top = Math.round(card.getBoundingClientRect().top);
    const state = card.querySelector('.card-state');
    if (!state) continue;
    const at = Math.round(state.getBoundingClientRect().top - card.getBoundingClientRect().top);
    rows.set(top, [...(rows.get(top) ?? []), [card.querySelector('.card-name')?.textContent, at]]);
  }
  return [...rows.values()].filter((cards) => new Set(cards.map(([, at]) => at)).size > 1).map((cards) => cards.map(([name, at]) => name + ' ' + at).join(', '));
})()`;

/** What is wrong with the add dialog at `width`, or "": past the window, something inside past its edge, or Add out of view. */
const DIALOG = (width) => `(() => {
  const dialog = document.querySelector('.add-dialog');
  const box = dialog.getBoundingClientRect();
  if (box.left < -1 || box.right > ${width} + 1) return \`the dialog is \${Math.round(box.width)} px wide, from \${Math.round(box.left)} to \${Math.round(box.right)}\`;
  const out = [...dialog.querySelectorAll('*')].filter((el) => el.getBoundingClientRect().right > box.right + 1);
  if (out.length > 0) return \`past the dialog's edge: \${out.slice(0, 3).map((el) => el.tagName.toLowerCase() + ' "' + (el.textContent ?? '').trim().slice(0, 30) + '"').join('; ')}\`;
  const add = dialog.querySelector('button[type=submit]')?.getBoundingClientRect();
  if (!add) return 'no Add button in the dialog';
  return add.bottom > innerHeight ? \`Add is below the window (\${Math.round(add.bottom)} of \${innerHeight})\` : '';
})()`;

async function main() {
  const { chrome, profile, cdp } = await launch();
  const failures = [];
  try {
    const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
    const tab = new Tab(cdp, sessionId);
    let current = "/";
    cdp.onEvent = ({ sessionId: from, method, params }) => {
      if (from !== sessionId) return;
      if (method === "Runtime.exceptionThrown") {
        failures.push(`${current}: ${params.exceptionDetails.exception?.description ?? params.exceptionDetails.text}`);
      } else if (method === "Runtime.consoleAPICalled" && params.type === "error") {
        failures.push(`${current}: ${params.args.map((arg) => arg.value ?? arg.description).join(" ")}`);
      } else if (method === "Log.entryAdded" && params.entry.level === "error") {
        failures.push(`${current}: ${params.entry.text} ${params.entry.url ?? ""}`);
      }
    };
    await tab.send("Page.enable");
    await tab.send("Runtime.enable");
    await tab.send("Log.enable");
    await tab.send("Page.navigate", { url: `${BASE}/` });
    await tab.until("the page to load", "document.readyState === 'complete'");
    const status = await tab.evaluate(`fetch("/auth/session").then((r) => r.json()).then((state) => fetch(state.setup ? "/auth/setup" : "/auth/sign-in", {
      method: "POST", headers: {"content-type": "application/json"},
      body: JSON.stringify({ email: ${JSON.stringify(opts.email)}, password: ${JSON.stringify(opts.password)} }),
    })).then(async (r) => {
      if (r.ok) localStorage.setItem(${JSON.stringify(SESSION_KEY)}, (await r.json()).session);
      return r.status;
    })`);
    if (status >= 400) throw new Error(`setup or sign-in answered ${status}`);

    const [titles, wants, warnings, trackers] = await Promise.all([
      tab.call("title_list", { limit: 500 }),
      tab.call("want_list", { limit: 500 }),
      tab.call("warning_list", { limit: 50 }),
      tab.call("config_list", { kind: "tracker" }),
    ]);
    const pages = [
      { name: "library", path: "/" },
      // local/README.md's first Media path.
      { name: "library-standup", path: "/?media_path=standup" },
      { name: "library-no-match", path: "/?name=zzzz" },
      { name: "library-unmatched", path: "/?unmatched" },
      { name: "wants", path: "/wants" },
      { name: "downloads", path: "/downloads" },
      { name: "activity", path: "/activity", open: ".job-head" },
      { name: "compare", path: "/compare", open: ".compare-name .fold" },
      ...titles.items.map(({ title }) => ({ name: `title-${title.name}`, path: `/titles/${title.id}` })),
      ...wants.items.map((want) => ({ name: `want-${want.title.name}`, path: `/wants/${want.id}` })),
      ...warnings.items.map((warning) => ({ name: `warning-${warning.kind}`, path: `/settings/warnings/${warning.id}` })),
      ...SETTINGS.map((page) => ({ name: `settings-${page}`, path: `/settings/${page}` })),
      { name: "settings-tracker-new", path: "/settings/trackers/new" },
      ...["paths", "tracker", "import", "scan", "agent"].map((step) => ({ name: `onboarding-${step}`, path: `/start?step=${step}` })),
      ...(trackers.kinds[0]?.items ?? []).map(({ id }) => ({ name: `settings-tracker-${id}`, path: `/settings/trackers/${encodeURIComponent(id)}` })),
      { name: "search", path: "/", search: "severance" },
      // `add` is the result's KindTag (KIND_LABEL): a show's dialog holds the episode switch and seasons.
      { name: "add-dialog-film", path: "/", search: "breaking bad", add: "Film" },
      { name: "add-dialog-show", path: "/", search: "breaking bad", add: "Show" },
      // Every season listed: the list scrolls inside the dialog and Add stays in view.
      { name: "add-dialog-show-seasons", path: "/", search: "breaking bad", add: "Show", seasons: true },
    ];

    for (const page of pages.filter((page) => page.name.startsWith(opts.only))) {
      current = page.path;
      for (const width of widths) {
        await tab.width(width);
        await tab.send("Page.navigate", { url: `${BASE}${page.path}` });
        await tab.settled(page.path);
        if (page.open) {
          await tab.evaluate(`document.querySelectorAll('${page.open}').forEach((head) => head.getAttribute('aria-expanded') === 'false' && head.click())`);
          await tab.settled(page.path);
        }
        if (page.search) {
          await tab.evaluate("document.querySelector('[role=combobox]').focus()");
          await tab.send("Input.insertText", { text: page.search });
          await tab.until("search results", "document.querySelectorAll('.search-panel .search-row').length > 0 && !document.querySelector('.search-panel .loading')").catch(async (error) => {
            throw new Error(`${error.message}; the panel: ${await tab.evaluate("document.querySelector('.search-panel')?.innerText ?? 'no panel'")}`);
          });
          if (page.add) {
            const chose = await tab.evaluate(`(() => {
              const row = [...document.querySelectorAll('.search-panel .search-row')]
                .find((row) => !row.querySelector('.pill') && row.querySelector('.kind')?.textContent === ${JSON.stringify(page.add)});
              row?.querySelector('.search-main')?.click();
              return !!row;
            })()`);
            if (!chose) throw new Error(`${page.name}: no ${page.add} to add among the results for "${page.search}"`);
            await tab.until("the add dialog", "!!document.querySelector('.add-dialog') && !document.querySelector('.add-dialog .loading')");
            if (page.seasons) {
              await tab.evaluate("document.querySelector('.add-dialog .segmented button:last-child')?.click()");
              await tab.until("the season list", "!!document.querySelector('.add-dialog .scope-seasons')");
            }
          }
          await tab.settled(page.path);
        }
        if (width === NARROW) {
          const cut = await tab.evaluate(CUT_SELECTS);
          if (cut.length > 0) failures.push(`${page.name} (${page.path}) cuts a select to less than its choice: ${cut.join(", ")}`);
          const overlaps = await tab.evaluate(OVERLAPS);
          if (overlaps.length > 0) failures.push(`${page.name} (${page.path}) draws a panel head's title over its side: ${overlaps.join("; ")}`);
          const seen = await tab.evaluate(OVERFLOW(width));
          // The dialog is fixed, so the page's width never counts it.
          const dialog = page.add && (await tab.evaluate(DIALOG(width)));
          if (seen.width > width) {
            failures.push(`${page.name} (${page.path}) is ${seen.width} px wide at ${width}: ${seen.culprits.join("; ")}`);
          } else if (dialog) {
            failures.push(`${page.name} (${page.path}): ${dialog}`);
          } else console.log(`ok: ${page.name} fits ${width} px`);
        }
        const uneven = await tab.evaluate(UNEVEN);
        if (uneven.length > 0) failures.push(`${page.name} (${page.path}) at ${width} px: card lines not level: ${uneven.join("; ")}`);
        if (width > NARROW) {
          const misaligned = await tab.evaluate(MISALIGNED);
          if (misaligned.length > 0) failures.push(`${page.name} (${page.path}) at ${width} px: columns apart: ${misaligned.join("; ")}`);
        }
        const wrapped = await tab.evaluate(WRAPPED_LABELS);
        if (wrapped.length > 0) failures.push(`${page.name} (${page.path}) wraps a label at ${width} px: ${wrapped.join(", ")}`);
        const posters = page.name === "library" && width === NARROW;
        if (posters) {
          const first = await tab.evaluate("document.querySelector('.grid .card')?.getBoundingClientRect().top ?? null");
          if (first === null || first >= (await tab.evaluate("innerHeight"))) {
            failures.push(`the first Library card is not on the first screen at ${width} px (top: ${first})`);
          }
        }
        if (posters || opts.shots) await tab.tall(page.path, width);
        if (posters) {
          const held = titles.items.filter(({ title }) => title.poster).map(({ title }) => title.name);
          const broken = await tab.evaluate(`[...document.querySelectorAll('.grid .card')].filter((card) => {
            const img = card.querySelector('img.poster');
            return !img || !img.complete || img.naturalWidth === 0;
          }).map((card) => card.querySelector('.card-name')?.textContent)`);
          const missing = broken.filter((name) => held.includes(name));
          if (missing.length > 0) {
            failures.push(`posters not loaded: ${missing.join(", ")}`);
            console.error(`FAIL: ${failures.at(-1)}`);
          }
          else console.log(`ok: ${held.length} posters loaded`);
        }
        if (opts.shots) {
          mkdirSync(opts.shots, { recursive: true });
          const { data } = await tab.send("Page.captureScreenshot", { format: "png" });
          const file = join(opts.shots, `${page.name.replace(/[^\w-]+/g, "-").toLowerCase()}-${width}.png`);
          writeFileSync(file, Buffer.from(data, "base64"));
        }
      }
    }
  } finally {
    chrome.kill();
    await sleep(300);
    rmSync(profile, { recursive: true, force: true });
  }
  if (failures.length > 0) {
    for (const failure of failures) console.error(`FAIL: ${failure}`);
    process.exit(1);
  }
  console.log("every page fits");
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
