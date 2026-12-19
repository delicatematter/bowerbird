// One DevTools task on a worker thread, for `cdp` in `chrome.ts`. Node's WebSocket reads the
// global `Event`, which a page test replaces with happy-dom's; a worker's globals are its own.
import { parentPort, workerData } from "node:worker_threads";
import type { Task } from "./chrome.ts";

type Listener = (method: string, params: Record<string, unknown>, sessionId?: string) => void;

const task = workerData as Task;
const socket = new WebSocket(task.ws);
const pending = new Map<number, { resolve: (result: never) => void; reject: (error: Error) => void }>();
const listeners: Listener[] = [];
let next = 1;

socket.addEventListener("message", (event) => {
  const data = JSON.parse(String(event.data));
  if (data.id === undefined) return listeners.forEach((listen) => listen(data.method, data.params, data.sessionId));
  const waiting = pending.get(data.id);
  pending.delete(data.id);
  if (data.error) waiting?.reject(new Error(`${data.error.message} (${data.error.code})`));
  else waiting?.resolve(data.result as never);
});
socket.addEventListener("close", () => {
  for (const { reject } of pending.values()) reject(new Error("Chrome closed the connection"));
  pending.clear();
});

function send<T = unknown>(method: string, params: Record<string, unknown> = {}, sessionId?: string): Promise<T> {
  const id = next++;
  socket.send(JSON.stringify({ id, method, params, sessionId }));
  return new Promise<T>((resolve, reject) => pending.set(id, { resolve: resolve as (result: never) => void, reject }));
}

/**
 * Loads `url` in a tab of a browser context of its own and resolves with the page's `measured`.
 * The context goes with this connection, so a test that dies leaves no tab behind.
 */
async function measure(url: string, colorOff: boolean): Promise<string> {
  const { browserContextId } = await send<{ browserContextId: string }>("Target.createBrowserContext", { disposeOnDetach: true });
  const { targetId } = await send<{ targetId: string }>("Target.createTarget", { url: "about:blank", browserContextId });
  const { sessionId } = await send<{ sessionId: string }>("Target.attachToTarget", { targetId, flatten: true });
  if (colorOff) await send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }] }, sessionId);
  await send("Page.enable", {}, sessionId);
  const loaded = new Promise<void>((done) => listeners.push((method, _, from) => method === "Page.loadEventFired" && from === sessionId && done()));
  await send("Page.navigate", { url }, sessionId);
  await loaded;
  const { result, exceptionDetails } = await send<{ result: { value?: unknown }; exceptionDetails?: { text: string } }>(
    "Runtime.evaluate",
    { expression: "window.measured", awaitPromise: true, returnByValue: true },
    sessionId,
  );
  if (exceptionDetails || typeof result.value !== "string") throw new Error(`Chrome measured nothing: ${exceptionDetails?.text ?? result.value}`);
  return result.value;
}

await new Promise((open, failed) => {
  socket.addEventListener("open", open, { once: true });
  socket.addEventListener("error", () => failed(new Error(`no Chrome at ${task.ws}`)), { once: true });
});
try {
  if ("close" in task) {
    // Chrome may close the connection before it answers.
    await send("Browser.close").catch(() => {});
    parentPort?.postMessage("");
  } else {
    parentPort?.postMessage(await measure(task.url, task.colorOff));
  }
} finally {
  socket.close();
}
