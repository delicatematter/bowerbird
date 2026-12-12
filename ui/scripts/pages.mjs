#!/usr/bin/env node
// Every page of a running Bowerbird in headless Chrome, at 390 px wide: fails on a console
// error, an uncaught exception or a page wider than the viewport. Holds on any live
// instance, so it changes nothing there.
//
//   BOWERBIRD_URL=http://127.0.0.1:7979 BOWERBIRD_EMAIL=… BOWERBIRD_PASSWORD=… node ui/scripts/pages.mjs
//
// Signs in with a user's email and password. `--page /titles/title_…` adds a page.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values: opts } = parseArgs({
  options: {
    chrome: { type: "string", default: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" },
    "debug-port": { type: "string", default: "9334" },
    page: { type: "string", multiple: true, default: [] },
  },
});
const BASE = (process.env.BOWERBIRD_URL ?? "").replace(/\/$/, "");
const EMAIL = process.env.BOWERBIRD_EMAIL ?? "";
const PASSWORD = process.env.BOWERBIRD_PASSWORD ?? "";
if (!BASE || !EMAIL || !PASSWORD) throw new Error("set BOWERBIRD_URL, BOWERBIRD_EMAIL and BOWERBIRD_PASSWORD");
const WIDTH = 390;
const SETTINGS = Object.keys(JSON.parse(readFileSync(new URL("../src/settings-homes.json", import.meta.url))));
const PAGES = ["/", "/wants", "/activity", ...SETTINGS.map((page) => `/settings/${page}`), ...opts.page];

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

async function main() {
  const { chrome, profile, cdp } = await launch();
  const errors = [];
  let current = "/";
  try {
    const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
    const send = (method, params) => cdp.send(method, params, sessionId);
    cdp.handlers.add(({ sessionId: from, method, params }) => {
      if (from !== sessionId) return;
      if (method === "Runtime.exceptionThrown") {
        errors.push(`${current}: ${params.exceptionDetails.exception?.description ?? params.exceptionDetails.text}`);
      } else if (method === "Runtime.consoleAPICalled" && params.type === "error") {
        errors.push(`${current}: ${params.args.map((arg) => arg.value ?? arg.description).join(" ")}`);
      } else if (method === "Log.entryAdded" && params.entry.level === "error") {
        errors.push(`${current}: ${params.entry.text} ${params.entry.url ?? ""}`);
      }
    });
    await send("Runtime.enable");
    await send("Log.enable");
    await send("Network.enable");
    await send("Emulation.setDeviceMetricsOverride", { width: WIDTH, height: 844, deviceScaleFactor: 2, mobile: true });
    const evaluate = async (expression) => {
      const result = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      if (result.exceptionDetails) throw new Error(result.exceptionDetails.text);
      return result.result.value;
    };
    const settle = async () => {
      const start = Date.now();
      while (Date.now() - start < 30_000) {
        const busy = await evaluate("document.readyState !== 'complete' || !!document.querySelector('.loading')").catch(() => true);
        if (!busy) return;
        await sleep(50);
      }
      errors.push(`${current}: still loading after 30 s`);
    };
    await send("Page.navigate", { url: `${BASE}/sign-in` });
    await settle();
    const status = await evaluate(`fetch("/auth/sign-in", {
      method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ email: ${JSON.stringify(EMAIL)}, password: ${JSON.stringify(PASSWORD)} }),
    }).then(async (r) => { if (r.ok) localStorage.setItem("bowerbird.session", (await r.json()).session); return r.status; })`);
    if (status >= 400) throw new Error(`sign-in answered ${status}`);
    for (const path of PAGES) {
      current = path;
      await send("Page.navigate", { url: `${BASE}${path}` });
      await sleep(200);
      await settle();
      const width = await evaluate("document.documentElement.scrollWidth");
      if (width > WIDTH) errors.push(`${path}: ${width} px wide at ${WIDTH}`);
      console.log(`${path.padEnd(28)} ${width} px`);
    }
  } finally {
    chrome.kill();
    await sleep(300);
    rmSync(profile, { recursive: true, force: true });
  }
  for (const error of errors) console.error(error);
  return errors.length === 0 ? 0 : 1;
}

main().then(
  (code) => process.exit(code),
  (error) => {
    console.error(error);
    process.exit(2);
  },
);
