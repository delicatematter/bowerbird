// Drives an installed Chrome without a window over its own protocol, so the pictures need no package.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const PLACES = [process.env.CHROME, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome", "/usr/bin/chromium"];

export async function openChrome() {
  const found = PLACES.find((path) => path && existsSync(path));
  if (!found) throw new Error("Chrome was not found: set CHROME to its path");
  const profile = mkdtempSync(join(tmpdir(), "bowerbird-previews-"));
  const child = spawn(found, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", "--disable-background-networking", "--force-color-profile=srgb", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const gone = new Promise((done) => child.once("exit", done));
  process.once("exit", () => {
    child.kill("SIGKILL");
    rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  });
  // A signal ends Node without its "exit" event, which would leave Chrome running.
  for (const signal of ["SIGINT", "SIGTERM"]) process.once(signal, () => process.exit(1));
  const address = await new Promise((done, failed) => {
    let said = "";
    child.once("exit", () => failed(new Error(`Chrome ended: ${said}`)));
    child.stderr.on("data", (part) => {
      said += part;
      const match = /DevTools listening on (\S+)/.exec(said);
      if (match) done(match[1]);
    });
  });
  const socket = new WebSocket(address);
  await new Promise((done, failed) => {
    socket.onopen = done;
    socket.onerror = failed;
  });
  let last = 0;
  const waiting = new Map();
  const listeners = new Map();
  socket.onmessage = ({ data }) => {
    const { id, result, error, method, params, sessionId } = JSON.parse(data);
    if (id === undefined) return listeners.get(sessionId)?.(method, params);
    const { done, failed } = waiting.get(id);
    waiting.delete(id);
    if (error) failed(new Error(error.message));
    else done(result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((done, failed) => {
      waiting.set(++last, { done, failed });
      socket.send(JSON.stringify({ id: last, method, params, sessionId }));
    });

  /** A page of its own at `width` x `height` CSS pixels, `scale` device pixels each. `answer` may fulfill a request. */
  async function page({ width, height, scale, answer, dark = true }) {
    const { browserContextId } = await send("Target.createBrowserContext");
    const { targetId } = await send("Target.createTarget", { url: "about:blank", browserContextId });
    const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
    const on = (method, params) => send(method, params, sessionId);
    listeners.set(sessionId, async (method, params) => {
      if (method === "Runtime.exceptionThrown") console.error("page error:", params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
      if (method !== "Fetch.requestPaused") return;
      const { requestId } = params;
      try {
        const given = await answer?.(params, () => on("Fetch.getResponseBody", { requestId }));
        if (!given) return await on("Fetch.continueRequest", { requestId });
        if (given.postData) return await on("Fetch.continueRequest", { requestId, postData: Buffer.from(given.postData).toString("base64") });
        const { status = 200, type, body } = given;
        const responseHeaders = Object.entries({ "content-type": type, "access-control-allow-origin": "*" }).map(([name, value]) => ({ name, value }));
        await on("Fetch.fulfillRequest", { requestId, responseCode: status, responseHeaders, body: Buffer.from(body).toString("base64") });
      } catch {
        // The page went on without this request.
      }
    });
    await on("Page.enable");
    await on("Runtime.enable");
    await on("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
    await on("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: dark ? "dark" : "light" }, { name: "prefers-reduced-motion", value: "reduce" }] });
    if (answer) await on("Fetch.enable", { patterns: [{ urlPattern: "*", requestStage: "Request" }, { urlPattern: "*/api/v1/operations/*", requestStage: "Response" }] });
    const run = async (expression) => {
      const { result, exceptionDetails } = await on("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    };
    const until = async (expression, what = expression) => {
      for (let i = 0; i < 300; i++) {
        if (await run(expression).catch(() => false)) return;
        await new Promise((next) => setTimeout(next, 100));
      }
      throw new Error(`waited 30 seconds for ${what}`);
    };
    return {
      on,
      run,
      until,
      go: async (url) => {
        await on("Page.navigate", { url });
        await until("document.readyState === 'complete'", url);
      },
      clear: () => on("Emulation.setDefaultBackgroundColorOverride", { color: { r: 0, g: 0, b: 0, a: 0 } }),
      resize: (to) => on("Emulation.setDeviceMetricsOverride", { width, height: to, deviceScaleFactor: scale, mobile: false }),
      /** `clip` in CSS pixels. */
      shot: async (format, clip, quality) => Buffer.from((await on("Page.captureScreenshot", { format, quality, clip: clip && { ...clip, scale: 1 }, optimizeForSpeed: false })).data, "base64"),
      close: () => send("Target.disposeBrowserContext", { browserContextId }),
    };
  }
  return {
    page,
    close: async () => {
      await send("Browser.close").catch(() => {});
      await gone;
      rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    },
  };
}
