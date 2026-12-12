#!/usr/bin/env node
// Times every page in headless Chrome over the DevTools protocol: how long until it shows
// content (no "Loading…", no call outstanding), how many calls it made and how many bytes
// they brought. `--watch-seconds N` then stays on the Library for N seconds and counts the
// calls its live updates make. Usage: docs/rehearsal.md.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values: opts } = parseArgs({
  options: {
    url: { type: "string", default: "http://127.0.0.1:7979" },
    email: { type: "string", default: "root@root.local" },
    // No default: the playground README gives its test password.
    password: { type: "string" },
    chrome: { type: "string", default: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" },
    "debug-port": { type: "string", default: "9334" },
    // Extra paths, e.g. a Title page: /titles/title_…
    page: { type: "string", multiple: true, default: [] },
    "watch-seconds": { type: "string", default: "0" },
    "limit-ms": { type: "string", default: "500" },
  },
});
if (!opts.password) throw new Error("--password: the playground README gives it");
const BASE = opts.url.replace(/\/$/, "");
const PAGES = [
  "/",
  "/wants",
  "/activity",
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
  ...opts.page,
];
const LIMIT = Number(opts["limit-ms"]);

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
  const profile = mkdtempSync(join(tmpdir(), "bowerbird-pages-"));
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

class Tab {
  constructor(cdp, sessionId) {
    this.cdp = cdp;
    this.sessionId = sessionId;
    this.requests = new Map();
    cdp.handlers.add((event) => {
      if (event.sessionId === sessionId) this.onEvent(event);
    });
  }
  send(method, params) {
    return this.cdp.send(method, params, this.sessionId);
  }
  onEvent({ method, params }) {
    if (method === "Network.requestWillBeSent") {
      this.requests.set(params.requestId, { url: params.request.url.replace(BASE, ""), body: params.request.postData });
    } else if (method === "Network.loadingFinished") {
      const request = this.requests.get(params.requestId);
      if (request) Object.assign(request, { done: true, bytes: params.encodedDataLength });
    } else if (method === "Network.loadingFailed") {
      const request = this.requests.get(params.requestId);
      if (request) request.done = true;
    }
  }
  async evaluate(expression) {
    const result = await this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.text);
    return result.result.value;
  }
  calls() {
    return [...this.requests.values()].filter((r) => r.url.startsWith("/api/v1/operations/"));
  }
}

/** Until the page shows no "Loading…" and no call is outstanding. */
async function settle(tab) {
  const start = Date.now();
  while (Date.now() - start < 30_000) {
    const loading = await tab.evaluate("document.readyState !== 'complete' || !!document.querySelector('.loading')").catch(() => true);
    if (!loading && tab.calls().every((r) => r.done)) return Date.now() - start;
    await sleep(10);
  }
  return Date.now() - start;
}

async function go(tab, path) {
  tab.requests.clear();
  const start = Date.now();
  await tab.evaluate(`history.pushState(null, "", ${JSON.stringify(path)}); dispatchEvent(new PopStateEvent("popstate"))`);
  await settle(tab);
  const calls = tab.calls();
  return {
    ms: Date.now() - start,
    calls: calls.length,
    kb: Math.round(calls.reduce((n, r) => n + (r.bytes ?? 0), 0) / 1024),
    names: [...new Set(calls.map((r) => r.url.split("/").pop()))].join(" "),
  };
}

async function main() {
  const { chrome, profile, cdp } = await launch();
  try {
    await cdp.send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: false, flatten: true });
    const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
    const tab = new Tab(cdp, sessionId);
    await tab.send("Network.enable");
    await tab.send("Page.enable");
    await tab.send("Runtime.enable");
    await tab.send("Page.navigate", { url: `${BASE}/` });
    await settle(tab);
    const status = await tab.evaluate(`fetch("/auth/session").then((r) => r.json()).then((state) => fetch(state.setup ? "/auth/setup" : "/auth/sign-in", {
      method: "POST", headers: {"content-type": "application/json"},
      body: JSON.stringify({ email: ${JSON.stringify(opts.email)}, password: ${JSON.stringify(opts.password)} }),
    })).then(async (r) => { if (r.ok) localStorage.setItem("bowerbird.session", (await r.json()).session); return r.status; })`);
    if (status >= 400) throw new Error(`setup or sign-in answered ${status}`);
    tab.requests.clear();
    const loadStart = Date.now();
    await tab.send("Page.reload");
    await sleep(50);
    await settle(tab);
    console.log(`first load of /: ${Date.now() - loadStart} ms, ${tab.calls().length} calls`);
    let over = 0;
    for (const path of PAGES) {
      // Twice: the first visit is cold, the second reads what the page cached.
      const cold = await go(tab, path);
      await go(tab, "/settings/account");
      const warm = await go(tab, path);
      if (cold.ms > LIMIT) over++;
      console.log(
        `${path.padEnd(32)} ${String(cold.ms).padStart(5)} ms cold, ${String(warm.ms).padStart(5)} ms warm, ` +
          `${cold.calls} calls, ${cold.kb} KiB: ${cold.names}`,
      );
    }
    const watch = Number(opts["watch-seconds"]);
    if (watch > 0) {
      await go(tab, "/");
      tab.requests.clear();
      await sleep(watch * 1000);
      const calls = tab.calls();
      const byName = {};
      for (const call of calls) byName[call.url.split("/").pop()] = (byName[call.url.split("/").pop()] ?? 0) + 1;
      const kb = Math.round(calls.reduce((n, r) => n + (r.bytes ?? 0), 0) / 1024);
      console.log(`Library watched ${watch} s: ${calls.length} calls, ${kb} KiB: ${JSON.stringify(byName)}`);
    }
    process.exitCode = over > 0 ? 1 : 0;
  } finally {
    chrome.kill();
    await sleep(300);
    rmSync(profile, { recursive: true, force: true });
  }
}

main().then(
  () => process.exit(),
  (error) => {
    console.error(error);
    process.exit(2);
  },
);
