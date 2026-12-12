#!/usr/bin/env node
// Walks the UI's shape in headless Chrome against a running playground (#337, #338, #340,
// #341): the four top-level pages, every old address landing on its new one, a Warning raised
// on disk showing at the top of the Library without a reload and dismissed in one browser
// hiding in a second, a wanted film with nothing on disk on Wants and not in the Library until
// a file of it is placed, every Settings subpage, the Library narrowed by Tag and back with
// a Title leaving it live, and the search bar (#346): what Bowerbird knows at once, the
// metadata source's answer held back until those rows show, then merged with each title once;
// the add dialog (#368) preselecting the Profile last used, adding, and a second dialog
// preselecting the one just used; Kestrel Point's Choosing table, best first; Settings
// fields (#389): a value of each shape changed, saved, read back, one reset to its default,
// and an Indexer's key applied; and signing out and in (#417).
// `--shots <dir>` saves screenshots. Needs the playground's Library folder (`--library`) to
// put files on disk. Usage: playground/README.md.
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
    email: { type: "string", default: "root@root.local" },
    // No default: the playground README gives its test password.
    password: { type: "string" },
    chrome: { type: "string", default: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" },
    "debug-port": { type: "string", default: "9335" },
  },
});
if (!opts.library) throw new Error("--library: the playground Root's folder, where Warnings are raised");
if (!opts.password) throw new Error("--password: the playground README gives it");
const BASE = opts.url.replace(/\/$/, "");
const WITHIN_MS = 20_000;

const MOVED = [
  ["/disk", "/settings/disk"],
  ["/warnings", "/settings/warnings"],
  ["/profiles", "/settings/profiles"],
  ["/config", "/settings/library"],
  ["/settings", "/settings/library"],
  ["/settings/config", "/settings/library"],
  ["/account", "/settings/account"],
  ["/add", "/"],
];

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The value under a dotted key. */
const at = (tree, key) => key.split(".").reduce((value, part) => value?.[part], tree);

/** Page code that opens a folded Settings panel. */
const unfold = (panel) => `document.querySelector(${JSON.stringify(`${panel} button.fold[aria-expanded=false]`)})?.click() ?? true`;

/** Page code that sets an input or select as typing would, so React sees it. */
const typeIn = (selector, value) => `((el) => {
  const proto = el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value").set.call(el, ${JSON.stringify(value)});
  el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  return true;
})(document.querySelector(${JSON.stringify(selector)}))`;

class Cdp {
  constructor(ws) {
    this.ws = ws;
    this.next = 1;
    this.pending = new Map();
    this.listeners = new Set();
    ws.addEventListener("message", (message) => {
      const data = JSON.parse(message.data);
      if (data.method) for (const listener of this.listeners) listener(data);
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

/** A tab in its own browser context: its own local storage and Session, its own Live stream. */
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
    const status = await tab.evaluate(`fetch("/auth/session").then((r) => r.json()).then((state) => fetch(state.setup ? "/auth/setup" : "/auth/sign-in", {
      method: "POST", headers: {"content-type": "application/json"},
      body: JSON.stringify({ email: ${JSON.stringify(opts.email)}, password: ${JSON.stringify(opts.password)} }),
    })).then(async (r) => { if (r.ok) localStorage.setItem("bowerbird.session", (await r.json()).session); return r.status; })`);
    if (status >= 400) throw new Error(`setup or sign-in answered ${status}`);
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
      method: "POST", headers: {"content-type": "application/json", authorization: "Bearer " + localStorage.getItem("bowerbird.session")},
      body: ${JSON.stringify(JSON.stringify(args))},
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
  /**
   * Holds every `title_search` that asks the metadata source until `release`; the local ones
   * pass. Proves the order without timing it.
   */
  async holdMetadataSearches() {
    const held = [];
    let open = false;
    const listener = (data) => {
      if (data.method !== "Fetch.requestPaused" || data.sessionId !== this.sessionId) return;
      const { requestId, request } = data.params;
      if (open || JSON.parse(request.postData ?? "{}").local) void this.send("Fetch.continueRequest", { requestId });
      else held.push(requestId);
    };
    this.cdp.listeners.add(listener);
    await this.send("Fetch.enable", { patterns: [{ urlPattern: "*/api/v1/operations/title_search", requestStage: "Request" }] });
    return {
      held,
      release: async () => {
        open = true;
        for (const requestId of held) await this.send("Fetch.continueRequest", { requestId }).catch(() => {});
        await this.send("Fetch.disable");
        this.cdp.listeners.delete(listener);
      },
    };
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

    // #340: wanted with nothing on disk, Arrival is a Want only; its Releases are all refused.
    const arrival = await one.call("want_add", { kind: "film", name: "Arrival", year: 2016, profile_id: "1080p" });
    await one.evaluate(`document.querySelector('a[href="/wants"]').click()`);
    const wantRow = `[...document.querySelectorAll('table.list tbody tr')].find((tr) => tr.textContent.includes('Arrival'))`;
    await one.until("Arrival on Wants", `!!${wantRow}`);
    check(!(await one.evaluate(`!!document.querySelector('main a[href^="/titles/"]')`)), "Wants links to no Library page");
    await one.shot("wants.png");
    await one.evaluate(`${wantRow}.querySelector('a[href^="/wants/"]').click()`);
    await one.until("Arrival's Want page", `location.pathname === '/wants/${arrival.id}' && document.querySelector('h1')?.textContent === 'Arrival'`);
    const alone = await one.until(
      "the Want page drawn",
      `!document.querySelector('.loading') && document.querySelector('.facts select') && [...document.querySelectorAll('.facts dt')].map((d) => d.textContent)`,
    );
    check(alone.includes("State") && alone.includes("Profile"), `a Want's page stands alone while nothing is held: ${alone.join(", ")}`);
    check(!(await one.evaluate(`!!document.querySelector('main a[href^="/titles/"]')`)), "nothing held, so no link to the Library");
    await one.shot("want-nothing-held.png");
    await one.evaluate(`document.querySelector('.site-header nav a[href="/"]').click()`);
    await one.until("the Library", "location.pathname === '/' && !document.querySelector('.loading')");
    const cards = `[...document.querySelectorAll('.grid .card-name')].map((n) => n.textContent)`;
    check(!(await one.evaluate(`${cards}.includes('Arrival')`)), "Arrival is not in the Library");
    const title = await one.call("title_get", { title_id: arrival.title.id });
    check(title.media_files.length === 0, "nothing of Arrival on disk yet");
    const folder = join(opts.library, "Arrival (2016)");
    mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, "Arrival (2016).mkv"), "video");
    await one.call("library_scan", {});
    await one.until("Arrival in the Library", `${cards}.includes('Arrival')`);
    check(await one.evaluate("window.flowsMark === 1"), "its file placed, Arrival joined the Library without a reload");
    await one.shot("library.png");

    // #341: Settings opens its first subpage; every subpage is reached from the side list.
    await one.evaluate(`document.querySelector('.site-header a[href="/settings"]').click()`);
    await one.until("Settings to open its first subpage", "location.pathname === '/settings/library' && !!document.querySelector('.settings-side')");
    const subpages = await one.evaluate(`[...document.querySelectorAll('.settings-side a')].map((a) => a.getAttribute('href'))`);
    for (const to of subpages) {
      await one.evaluate(`document.querySelector('.settings-side a[href="${to}"]').click()`);
      const heading = await one.until(
        `${to} drawn`,
        `location.pathname === '${to}' && !document.querySelector('.settings-page .loading') && document.querySelector('.settings-page h1')?.textContent`,
      );
      const screens = await one.evaluate("document.documentElement.scrollHeight / innerHeight");
      check(screens <= 3, `${to} (${heading}): ${screens.toFixed(1)} screens tall`);
      if (to === "/settings/library" || to === "/settings/metadata") await one.shot(`settings-${to.split("/")[2]}.png`);
      if (to === "/settings/metadata") {
        const notice = await one.evaluate(`document.querySelector('.settings-page .attribution')?.textContent ?? ''`);
        check(notice.includes("not endorsed or certified by TMDB"), "the Metadata subpage carries TMDB's notice");
      }
    }

    // #346: the Library narrowed to films tagged drama, live, and back. The Godfather and
    // Bo Burnham: Inside are dropped in and get their Tags from the metadata source.
    for (const film of ["The Godfather (1972)", "Bo Burnham - Inside (2021)"]) {
      mkdirSync(join(opts.library, film), { recursive: true });
      writeFileSync(join(opts.library, film, `${film}.mkv`), "video");
    }
    await one.call("library_scan", {});
    const tagged = (tag) => `fetch("/api/v1/operations/title_list", {method: "POST", headers: {"content-type": "application/json", authorization: "Bearer " + localStorage.getItem("bowerbird.session")},
      body: JSON.stringify({tags: [${JSON.stringify(tag)}]})}).then((r) => r.json()).then((l) => l.total)`;
    await one.until("The Godfather tagged drama and Inside standup", `Promise.all([${tagged("drama")}, ${tagged("standup")}]).then(([a, b]) => a > 0 && b > 0)`);
    await one.load("/");
    await one.until("the Library", "!document.querySelector('.loading') && document.querySelectorAll('.grid .card').length > 1");
    const everything = await one.evaluate(`${cards}.length`);
    await one.evaluate(`[...document.querySelectorAll('.library-filters .segmented button')].find((b) => b.textContent === 'Films').click()`);
    await one.evaluate("document.querySelector('.tag-filter input').focus()");
    await one.send("Input.insertText", { text: "drama" });
    await one.key("Enter", "Enter");
    const narrowed = await one.until(
      "the Library narrowed to films tagged drama",
      `location.search.includes('tag=drama') && location.search.includes('kind=film') && ${cards}.length === 1 && ${cards}`,
    );
    check(narrowed[0] === "The Godfather", `films tagged drama: ${narrowed}`);
    const count = await one.evaluate("document.querySelector('.page-head .count').textContent");
    check(count === "1 title", `the count says what it counts: ${count}`);
    await one.shot("library-filtered.png");
    await one.evaluate(`document.querySelector('.grid a[href^="/titles/"]').click()`);
    await one.until("The Godfather's page", "location.pathname.startsWith('/titles/')");
    await one.evaluate("history.back()");
    await one.until("Back to the filtered Library", `location.search.includes('tag=drama') && ${cards}.length === 1`);
    check(true, "Back returns to the filtered Library");
    await one.load(`/?kind=film&tag=drama`);
    await one.until("a reload keeps the filters", `${cards}.length === 1 && !!document.querySelector('.tag-filter .tag')`);
    check(true, "a reload keeps the filters");
    await one.evaluate("window.flowsMark = 2");
    const godfather = (await one.call("title_list", { tags: ["drama"] })).items[0].title;
    await one.call("tag_remove", { title_id: godfather.id, tag: "drama" });
    await one.until("The Godfather to leave the filtered list", `${cards}.length === 0`);
    check(await one.evaluate("window.flowsMark === 2"), "a Title that stops matching leaves without a reload");
    await one.call("tag_add", { title_id: godfather.id, tag: "drama" });
    await one.until("The Godfather back", `${cards}.length === 1`);
    await one.evaluate("document.querySelector('.clear-filters').click()");
    await one.until("every Title again", `location.search === '' && ${cards}.length === ${everything}`);
    check(true, `Clear shows all ${everything} again`);

    // Dune (2021) wanted, then typed from a page that is not the Library. The metadata
    // source's answer is held until the local rows show.
    await one.call("want_add", { kind: "film", name: "Dune", year: 2021, profile_id: "1080p" });
    await one.until("Dune matched", `fetch("/api/v1/operations/want_list", {method: "POST", headers: {"content-type": "application/json", authorization: "Bearer " + localStorage.getItem("bowerbird.session")}, body: "{}"})
      .then((r) => r.json()).then((l) => l.items.some((w) => w.title.name === "Dune" && w.title.ids.tmdb_id))`);
    await one.evaluate(`document.querySelector('a[href="/activity"]').click()`);
    await one.until("Activity", "location.pathname === '/activity'");
    await one.key("/", "Slash", "/");
    check(await one.evaluate("document.activeElement?.getAttribute('role') === 'combobox'"), "/ puts the cursor in the search bar");
    const metadata = await one.holdMetadataSearches();
    const rowsOf = `[...document.querySelectorAll('.search-panel .search-row')].map((r) => ({
      from: r.dataset.from, name: r.querySelector('.card-name')?.textContent, year: r.querySelector('.card-meta')?.textContent,
      add: !!r.querySelector('.search-add'), text: r.textContent }))`;
    // Key to rows, timed in the page: from the input event to the first Dune row drawn.
    await one.evaluate(`window.searchTiming = new Promise((resolve) => {
      const input = document.querySelector('[role=combobox]');
      let typed;
      input.addEventListener('input', () => { typed ??= performance.now(); });
      const seen = new MutationObserver(() => {
        if (typed === undefined || !document.querySelector('.search-row[data-from]')?.textContent.includes('Dune')) return;
        seen.disconnect();
        resolve(performance.now() - typed);
      });
      seen.observe(document.body, { subtree: true, childList: true, characterData: true });
    }); 1`);
    await one.send("Input.insertText", { text: "dune" });
    const local = await one.until("Dune from what Bowerbird knows", `(() => {
      const rows = ${rowsOf};
      return rows.some((r) => r.name === 'Dune' && r.year === '(2021)' && r.from === 'local') && rows;
    })()`);
    const keyToRows = await one.evaluate("window.searchTiming");
    check(true, `local rows ${keyToRows.toFixed(1)} ms after the key`);
    await one.until("'Searching TMDB…' under the rows", "!!document.querySelector('.search-asking')");
    for (const start = Date.now(); metadata.held.length < 2 && Date.now() - start < WITHIN_MS; ) await sleep(50);
    check(metadata.held.length >= 2, `the metadata source's film and show searches are held (${metadata.held.length})`);
    const before = await one.evaluate(rowsOf);
    check(
      before.every((r) => r.from === "local") && before.some((r) => r.name === "Dune" && !r.add),
      `only local rows while the metadata source is held, Dune marked as Bowerbird's: ${before.map((r) => `${r.name} ${r.year} ${r.from}`)}`,
    );
    check(!!local, "local rows before the metadata answer");
    await one.shot("search-local.png");
    await metadata.release();
    const merged = await one.until("the metadata answer merged", `(() => {
      const rows = ${rowsOf};
      return rows.some((r) => r.year === '(1984)') && !document.querySelector('.search-asking') && rows;
    })()`);
    const dunes = merged.filter((r) => r.name === "Dune" && r.year === "(2021)");
    check(dunes.length === 1 && dunes[0].from === "both", `Dune (2021) is one row both answers know: ${dunes.map((r) => r.from)}`);
    check(merged[0].name === "Dune" && merged[0].year === "(2021)", "the local row kept its place at the top");
    const line = await one.evaluate(`document.querySelector('.search-panel .attribution-line')?.textContent ?? ''`);
    check(line.includes("not endorsed or certified by TMDB"), "the search panel's results carry TMDB's notice");
    await one.shot("search-merged.png");

    // #368: a result neither held nor wanted opens the add dialog, its Profile the one this
    // person used last: 1080p, for Arrival and Dune (2021) above. Another is picked and added.
    const wanted = async () =>
      (await one.call("want_list", { limit: 500 })).items.filter((w) => w.title.name === "Dune" && w.title.year === 1984);
    const wantedBefore = (await wanted()).length;
    const row = `[...document.querySelectorAll('.search-panel .search-row')].find((r) => r.textContent.includes('(1984)'))`;
    check(await one.evaluate(`!!${row}?.querySelector('.search-add')`), "Dune (1984) is offered to add");
    await one.evaluate(`${row}.querySelector('.search-main').click()`);
    const dialogProfile = "document.querySelector('.add-dialog #add-profile')?.value";
    const firstProfile = await one.until("the add dialog with a Profile", dialogProfile);
    check(firstProfile === "1080p", `the dialog preselects the Profile last used: ${firstProfile}`);
    check((await wanted()).length === wantedBefore, "opening the dialog adds nothing");
    await one.shot("add-dialog.png");
    await one.evaluate(`(() => {
      const select = document.querySelector('.add-dialog #add-profile');
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(select, '4k-in-minutes');
      select.dispatchEvent(new Event('change', { bubbles: true }));
      document.querySelector('.add-dialog').focus();
    })()`);
    await one.until("the pick shown", `${dialogProfile} === '4k-in-minutes'`);
    await one.key("Enter", "Enter", "\r");
    await one.until(
      "the dialog to close, the row to show its state and the cursor back in the field",
      `!document.querySelector('.add-dialog') && !!${row}?.querySelector('.pill') && document.activeElement?.getAttribute('role') === 'combobox'`,
    );
    const added = await wanted();
    check(added.length === wantedBefore + 1 && added.at(-1).profile_id === "4k-in-minutes", "Enter added it with the Profile picked");
    await one.shot("search-added.png");

    // A second add, by keys alone: arrows to Gladiator, Enter opens, Escape cancels.
    await one.evaluate("document.querySelector('[role=combobox]').select()");
    await one.send("Input.insertText", { text: "gladiator" });
    const gladiator = `[...document.querySelectorAll('.search-panel .search-row')].find((r) => r.querySelector('.card-name')?.textContent === 'Gladiator' && r.querySelector('.search-add'))`;
    const target = await one.until("Gladiator offered to add", `${gladiator}?.id`);
    for (let i = 0; i < 10 && (await one.evaluate("document.activeElement.getAttribute('aria-activedescendant')")) !== target; i++) {
      await one.key("ArrowDown", "ArrowDown");
    }
    await one.key("Enter", "Enter", "\r");
    const secondProfile = await one.until("the second dialog with a Profile", dialogProfile);
    check(secondProfile === "4k-in-minutes", `a second add preselects the Profile just used: ${secondProfile}`);
    await one.key("Escape", "Escape");
    await one.until("the dialog to close, the cursor in the field", "!document.querySelector('.add-dialog') && document.activeElement?.getAttribute('role') === 'combobox'");
    check(true, "Escape cancels the dialog and returns to the field");

    await one.evaluate("document.querySelector('[role=combobox]').select()");
    await one.send("Input.insertText", { text: "dune" });
    await one.until("Dune (1984) shown wanted", `!!${row}?.querySelector('.pill')`);
    await one.evaluate(`${row}.querySelector('.search-main').click()`);
    await one.until("a wanted result to open its Want", "location.pathname.startsWith('/wants/want_')");
    check((await wanted()).length === wantedBefore + 1, "a wanted result opened its Want and made no other");

    // Kestrel Point is out today, so it collects: its Releases ranked, the best marked, a Level as its range.
    const kestrel = await one.call("want_add", { kind: "film", name: "Kestrel Point", profile_id: "4k-in-minutes" });
    await one.load(`/wants/${kestrel.id}`);
    const releases = await one.until(
      "Kestrel Point's Choosing table",
      `((rows) => rows.length > 0 && rows)([...document.querySelectorAll('.releases tbody tr')].map((tr) => ({ best: !!tr.querySelector('.best'), level: tr.querySelector('[data-label=Level]').textContent })))`,
    );
    check(releases[0].best && releases.filter((r) => r.best).length === 1, "the first row is the one best");
    check(releases.every((r) => !r.level.startsWith("level")), `each Level reads as its range: ${releases.map((r) => r.level)}`);
    await one.shot("want-choosing.png");

    // #389: every setting a field. One value of each shape on three subpages, saved, read
    // back after a reload, one reset to its default, and an Indexer's key applied at once.
    await one.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 860, deviceScaleFactor: 1, mobile: false });
    const unsaved = (await one.call("settings_get")).values;
    const edits = [
      { page: "downloads", key: "downloads.give_up_after_minutes", input: "input", value: "3", expect: 3 },
      { page: "downloads", key: "downloads.after_placing", input: "select", value: "remove", expect: "remove" },
      { page: "metadata", key: "radarr_metadata.url", input: "input", value: "http://mirror.invalid/v1", expect: "http://mirror.invalid/v1" },
      { page: "library", key: "engine.delete_removed_files", input: "input[type=checkbox]", click: true, expect: !at(unsaved, "engine.delete_removed_files") },
    ];
    for (const page of [...new Set(edits.map((edit) => edit.page))]) {
      await one.load(`/settings/${page}`);
      for (const edit of edits.filter((e) => e.page === page)) {
        const field = `[data-key="${edit.key}"]`;
        await one.until(`${edit.key}'s section`, `!!document.querySelector('[data-section="${edit.key.split(".")[0]}"]')`);
        await one.evaluate(unfold(`[data-section="${edit.key.split(".")[0]}"]`));
        await one.until(`${edit.key}'s field`, `!!document.querySelector('${field} ${edit.input}')`);
        await one.evaluate(edit.click ? `document.querySelector('${field} ${edit.input}').click()` : typeIn(`${field} ${edit.input}`, edit.value));
        await one.until(`${edit.key} marked changed`, `document.querySelector('${field}').classList.contains('changed') && !!document.querySelector('${field} .changed-mark')`);
      }
      const colour = await one.evaluate(
        `getComputedStyle(document.querySelector('.field.changed')).borderLeftColor === getComputedStyle(document.querySelector('.changed-count')).color`,
      );
      check(colour, `${page}: a changed value shows in the changed colour, and is marked`);
      check(await one.evaluate("document.querySelectorAll('.save-bar.top button.primary, .save-bar.bottom button.primary').length === 2"), `${page}: Save at the top and at the bottom`);
      await one.evaluate("document.querySelector('.save-bar.top button.primary').click()");
      await one.until(`${page} saved`, "!document.querySelector('.save-bar') && !document.querySelector('.field.changed')");
    }
    await one.load("/settings/downloads");
    await one.until("the saved value after a reload", `document.querySelector('[data-key="downloads.give_up_after_minutes"] input')?.value === '3'`);
    const saved = (await one.call("settings_get")).values;
    for (const edit of edits) check(at(saved, edit.key) === edit.expect, `${edit.key} reads back ${JSON.stringify(edit.expect)}`);
    check((await one.call("settings_get")).restart.includes("downloads.give_up_after_minutes"), "a saved setting waits for a restart");

    await one.load("/settings/metadata");
    const reset = `[data-key="radarr_metadata.url"] button.reset`;
    await one.until("the reset button", `!!document.querySelector('${reset}') && !document.querySelector('${reset}').disabled`);
    await one.evaluate(`document.querySelector('${reset}').click()`);
    await one.evaluate("document.querySelector('.save-bar.bottom button.primary').click()");
    await one.until("the reset saved", "!document.querySelector('.save-bar')");
    const urlField = (await one.call("settings_get")).fields.find((f) => f.key === "radarr_metadata").fields.find((f) => f.key === "radarr_metadata.url");
    check(at((await one.call("settings_get")).values, "radarr_metadata.url") === urlField.default, `reset returns ${urlField.default}`);
    const origins = (await one.call("settings_get")).origins;
    check(!("radarr_metadata.url" in origins), `reset leaves no saved value: ${origins["radarr_metadata.url"]}`);
    await one.call("settings_save", { values: Object.fromEntries(edits.map((edit) => [edit.key, at(unsaved, edit.key)])) });

    await one.load("/settings/indexers");
    const maxPages = `[data-item="indexer/stubs"] [data-key="max_pages"] input`;
    await one.until("the stubs Indexer", `!!document.querySelector('[data-item="indexer/stubs"]')`);
    await one.evaluate(unfold('[data-item="indexer/stubs"]'));
    await one.until("the stubs Indexer's max_pages", `!!document.querySelector('${maxPages}')`);
    const indexerBefore = (await one.call("config_get", { kind: "indexer", id: "stubs" })).item;
    await one.evaluate(typeIn(maxPages, "4"));
    await one.until("the Indexer marked changed", `document.querySelector('[data-item="indexer/stubs"]').classList.contains('changed')`);
    await one.evaluate("document.querySelector('.save-bar.top button.primary').click()");
    await one.until("the Indexer saved", "!document.querySelector('.save-bar')");
    const indexers = await one.call("config_list", { kind: "indexer" });
    const stubs = indexers.kinds[0].items.find((item) => item.id === "stubs");
    check(stubs.item.max_pages === 4 && stubs.errors.length === 0, "an Indexer's key edited as a field is applied");
    const maxPagesReset = `[data-item="indexer/stubs"] [data-key="max_pages"] button.reset`;
    await one.until("max_pages' reset button", `!!document.querySelector('${maxPagesReset}') && !document.querySelector('${maxPagesReset}').disabled`);
    await one.evaluate(`document.querySelector('${maxPagesReset}').click()`);
    await one.evaluate("document.querySelector('.save-bar.top button.primary').click()");
    await one.until("the Indexer's reset saved", "!document.querySelector('.save-bar')");
    const resetItem = (await one.call("config_get", { kind: "indexer", id: "stubs" })).item;
    check(!("max_pages" in resetItem), `an Indexer's reset key leaves its file: max_pages ${resetItem.max_pages}`);
    await one.call("settings_save", { config: [{ kind: "indexer", id: "stubs", item: indexerBefore }] });
    // #417: the Session outlives a reload, sign-out ends it, and any 401 returns to sign-in.
    const signedIn = await one.evaluate(`localStorage.getItem("bowerbird.session")`);
    await one.load("/settings/account");
    check(true, "a reload stays signed in");
    await one.evaluate(`[...document.querySelectorAll('.account button')].find((b) => b.textContent === 'Sign out').click()`);
    await one.until("the sign-in page", "!!document.querySelector('.sign-in-form') && !localStorage.getItem('bowerbird.session')");
    await one.send("Page.reload");
    await one.until("the sign-in page after a reload", "document.readyState === 'complete' && !!document.querySelector('.sign-in-form')");
    check(true, "signed out, a reload stays signed out");
    const refused = await one.evaluate(`fetch("/api/v1/operations/system_info", {
      method: "POST", headers: {"content-type": "application/json", authorization: "Bearer " + ${JSON.stringify(signedIn)}}, body: "{}",
    }).then((r) => r.status)`);
    check(refused === 401, "the signed-out Session is refused");
    await one.evaluate("document.querySelector('.sign-in-form input[type=email]').focus()");
    await one.send("Input.insertText", { text: opts.email });
    await one.evaluate("document.querySelector('.sign-in-form input[type=password]').focus()");
    await one.send("Input.insertText", { text: opts.password });
    await one.evaluate("document.querySelector('.sign-in-form button[type=submit]').click()");
    await one.until("the header after signing in", "!!document.querySelector('.site-header nav')");
    check(true, "the sign-in form signs in");
    await two.evaluate(`localStorage.setItem("bowerbird.session", "x.y.z")`);
    await two.evaluate(`document.querySelector('a[href="/wants"]').click()`);
    await two.until("the sign-in page after a 401", "!!document.querySelector('.sign-in-form')");
    check(true, "a 401 returns to sign-in");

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
