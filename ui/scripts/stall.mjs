#!/usr/bin/env node
// Fails when a call waits longer than --limit-ms, or the browser holds other than one Live
// stream, while headless Chrome moves through every page: calls queued behind streams (#262).
// No dependencies: the DevTools protocol over Node's WebSocket. Usage: playground/README.md.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values: opts } = parseArgs({
  options: {
    url: { type: "string", default: "http://127.0.0.1:7979" },
    tabs: { type: "string", default: "1" },
    rounds: { type: "string", default: "20" },
    "limit-ms": { type: "string", default: "1000" },
    email: { type: "string", default: "root@root.local" },
    // No default: the playground README gives its test password.
    password: { type: "string" },
    chrome: { type: "string", default: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" },
    "debug-port": { type: "string", default: "9333" },
    "hide-others": { type: "boolean", default: false },
    "pause-ms": { type: "string", default: "0" },
    verbose: { type: "boolean", default: false },
  },
});
if (!opts.password) throw new Error("--password: the playground README gives it");
const BASE = opts.url.replace(/\/$/, "");
const TABS = Number(opts.tabs);
const ROUNDS = Number(opts.rounds);
const LIMIT = Number(opts["limit-ms"]);
// Each page links to the next: the header to Settings, whose side list links every subpage.
const PAGES = [
  "/",
  "/wants",
  "/activity",
  "/settings",
  "/settings/library",
  "/settings/disk",
  "/settings/profiles",
  "/settings/indexers",
  "/settings/downloads",
  "/settings/metadata",
  "/settings/account",
  "/settings/connections",
  "/settings/warnings",
  "/settings/advanced",
];
const LIVE = "/api/v1/live";

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

class Cdp {
  constructor(ws) {
    this.ws = ws;
    this.next = 1;
    this.pending = new Map();
    this.handlers = new Set();
    ws.addEventListener("message", (message) => {
      const data = JSON.parse(message.data);
      if (data.id && this.pending.has(data.id)) {
        const { resolve, reject } = this.pending.get(data.id);
        this.pending.delete(data.id);
        if (data.error) reject(new Error(`${data.error.message} (${data.error.code})`));
        else resolve(data.result);
      } else if (data.method) {
        for (const handler of this.handlers) handler(data);
      }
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
  const profile = mkdtempSync(join(tmpdir(), "bowerbird-stall-"));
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

/** One tab: its requests as Chrome saw them. */
class Tab {
  constructor(cdp, sessionId, index) {
    this.cdp = cdp;
    this.sessionId = sessionId;
    this.index = index;
    this.requests = new Map();
    cdp.handlers.add((event) => {
      if (event.sessionId === sessionId) this.onEvent(event);
    });
  }
  send(method, params) {
    return this.cdp.send(method, params, this.sessionId);
  }
  onEvent({ method, params }) {
    if (params?.timestamp) clockSkew = params.timestamp * 1000 - Date.now();
    if (method === "Network.requestWillBeSent") {
      this.requests.set(params.requestId, {
        url: params.request.url.replace(BASE, ""),
        method: params.request.method,
        body: params.request.postData,
        queued: params.timestamp * 1000,
        stream: params.request.url.includes(LIVE),
      });
    } else if (method === "Network.responseReceived") {
      const request = this.requests.get(params.requestId);
      if (!request) return;
      const timing = params.response.timing;
      request.answered = params.timestamp * 1000;
      request.connection = params.response.connectionId;
      request.status = params.response.status;
      if (timing) {
        request.sent = timing.requestTime * 1000 + timing.sendStart;
        request.headers = timing.requestTime * 1000 + timing.receiveHeadersEnd;
      }
    } else if (method === "Network.loadingFinished" || method === "Network.loadingFailed") {
      const request = this.requests.get(params.requestId);
      if (request) request.closed = params.timestamp * 1000;
    }
  }
  async evaluate(expression) {
    const result = await this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.text);
    return result.result.value;
  }
  /** Calls and pages still waiting, streams aside. */
  // Calls only: the page also sees the worker's script requested, and the worker answers it.
  waiting() {
    return [...this.requests.values()].filter((r) => !r.stream && r.answered === undefined && /^\/(api|auth)\//.test(r.url));
  }
  openStreams() {
    return [...this.requests.values()].filter((r) => r.stream && r.closed === undefined && r.status === 200);
  }
}

/** The shared Live worker holds the stream, out of every tab's sight: watch it too. */
async function watchWorkers(cdp, workers) {
  cdp.handlers.add(async ({ method, params, sessionId }) => {
    if (method !== "Target.attachedToTarget" || sessionId) return;
    const session = params.sessionId;
    if (params.targetInfo.type === "shared_worker") {
      const worker = new Tab(cdp, session, "worker");
      workers.push(worker);
      await worker.send("Network.enable");
    }
    await cdp.send("Runtime.runIfWaitingForDebugger", {}, session).catch(() => {});
  });
  await cdp.send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: true, flatten: true });
}

async function openTab(cdp, index) {
  const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
  const tab = new Tab(cdp, sessionId, index);
  await tab.send("Network.enable");
  await tab.send("Page.enable");
  await tab.send("Runtime.enable");
  // Not awaited: Chrome answers once the document arrives, which a starved pool never lets.
  tab.send("Page.navigate", { url: `${BASE}/` });
  await settle(tab);
  return tab;
}

/** Until the page shows no "Loading…" and no call is outstanding, or 15 s. */
async function settle(tab) {
  const start = Date.now();
  while (Date.now() - start < 15_000) {
    await sleep(50);
    const loading = await Promise.race([
      tab.evaluate("document.readyState !== 'complete' || !!document.querySelector('.loading')"),
      sleep(1000).then(() => true),
    ]).catch(() => true);
    if (!loading && tab.waiting().length === 0) return Date.now() - start;
  }
  if (opts.verbose) console.log("still waiting:", tab.waiting().map((r) => r.url));
  return Date.now() - start;
}

async function signIn(tab) {
  const status = await tab.evaluate(`fetch("/auth/session").then((r) => r.json()).then((state) => fetch(state.setup ? "/auth/setup" : "/auth/sign-in", {
    method: "POST", headers: {"content-type": "application/json"},
    body: JSON.stringify({ email: ${JSON.stringify(opts.email)}, password: ${JSON.stringify(opts.password)} }),
  })).then(async (r) => { if (r.ok) localStorage.setItem("bowerbird.session", (await r.json()).session); return r.status; })`);
  if (status >= 400) throw new Error(`setup or sign-in answered ${status}`);
  await tab.send("Page.reload");
  await settle(tab);
}

async function visit(tab, path) {
  // A starved tab may not have drawn its header yet; its unanswered calls tell on it.
  await Promise.race([tab.evaluate(`document.querySelector('a[href="${path}"]')?.click()`), sleep(1000)]).catch(() => {});
  return settle(tab);
}

// Chrome's timestamps are its own monotonic clock; this maps now onto it.
let clockSkew = 0;

function report(tabs) {
  const slow = [];
  let calls = 0;
  let worst = 0;
  for (const tab of tabs) {
    for (const request of tab.requests.values()) {
      if (request.stream || !request.url.startsWith("/api/")) continue;
      calls++;
      const total = (request.answered ?? Date.now() + clockSkew) - request.queued;
      worst = Math.max(worst, total);
      if (total > LIMIT) slow.push({ tab: tab.index, ...request, total });
    }
  }
  for (const request of slow.slice(0, 20)) {
    const stalled = request.sent ? Math.round(request.sent - request.queued) : "?";
    const server = request.sent ? Math.round(request.headers - request.sent) : "?";
    console.log(
      `slow: tab ${request.tab} ${request.url.split("/").pop()} ${request.body ?? ""} ${Math.round(request.total)} ms ` +
        `(queued ${stalled} ms, server ${server} ms, connection ${request.connection})`,
    );
  }
  return { calls, worst: Math.round(worst), slow: slow.length };
}

async function main() {
  const { chrome, profile, cdp } = await launch();
  try {
    const workers = [];
    await watchWorkers(cdp, workers);
    const first = await openTab(cdp, 0);
    await signIn(first);
    const tabs = [first];
    for (let i = 1; i < TABS; i++) tabs.push(await openTab(cdp, i));
    // One person, one tab in front: the rest go to the background and only the first moves.
    const moving = opts["hide-others"] ? [first] : tabs;
    if (opts["hide-others"]) {
      for (const tab of tabs.slice(1)) {
        // Headless tabs are all visible; the app only reads visibilityState and its event.
        await tab.evaluate(`Object.defineProperty(document, "visibilityState", { get: () => "hidden" });
          document.dispatchEvent(new Event("visibilitychange"))`);
      }
      await sleep(Number(opts["pause-ms"]));
    }
    const started = Date.now();
    let slowestPage = 0;
    for (let round = 0; round < ROUNDS; round++) {
      // Otherwise every tab moves at once, as eight people (or one with eight tabs) would.
      await Promise.all(
        moving.map(async (tab) => {
          for (const path of PAGES) {
            const took = await visit(tab, path);
            slowestPage = Math.max(slowestPage, took);
            if (opts.verbose) console.log(`tab ${tab.index} round ${round} ${path}: ${took} ms`);
          }
        }),
      );
    }
    const streams = [...tabs, ...workers].reduce((n, tab) => n + tab.openStreams().length, 0);
    const { calls, worst, slow } = report(tabs);
    console.log(
      `${TABS} tab(s), ${ROUNDS} rounds of ${PAGES.length} pages in ${Date.now() - started} ms: ` +
        `${calls} calls, slowest ${worst} ms, ${slow} over ${LIMIT} ms; slowest page ${slowestPage} ms; ` +
        `${streams} Live stream(s) open in the browser`,
    );
    process.exitCode = slow > 0 || streams !== 1 ? 1 : 0;
  } finally {
    chrome.kill();
    await sleep(300);
    rmSync(profile, { recursive: true, force: true });
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(2);
});
