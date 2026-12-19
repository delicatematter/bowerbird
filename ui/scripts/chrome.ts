// The one headless Chrome a UI test run shares (#2805). `run.ts` starts it and hands its address
// to each test process in `BROWSER_ENV`; a test file run alone starts its own.
import { spawn } from "node:child_process";
import { appendFileSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Worker } from "node:worker_threads";
import { LIMITS } from "./limits.ts";
import { CHROME_ARGS, CHROME as MAC_CHROME } from "./overflow.mjs";

export const CHROME = process.env.CHROME ?? MAC_CHROME;

/** The DevTools address of the run's Chrome, for each test process. */
export const BROWSER_ENV = "BOWERBIRD_CHROME_WS";
/** A file that gets one line per Chrome start, for the test that counts them. */
export const STARTS_ENV = "BOWERBIRD_CHROME_STARTS";

/**
 * Stdin is a pipe from this process, so it closes however this process ends, SIGKILL included,
 * and the sh then kills its whole group (#2341). Chrome inherits the pipe but never reads it.
 * Not detached, `kill 0` would hit the runner.
 */
const GROUP = 'exec 3<&0; { read -r _ <&3; kill -s KILL 0; } & "$0" "$@"; kill -s KILL 0';

export type Browser = { ws: string; stop: () => Promise<void> };

/**
 * Starts Chrome and resolves once its DevTools port is open. `stop` closes it over the protocol:
 * Chrome removes its own leftovers only on a clean exit. A kill is the last resort.
 */
export async function startChrome(): Promise<Browser> {
  const starts = process.env[STARTS_ENV];
  if (starts) appendFileSync(starts, `${process.pid}\n`);
  const dir = mkdtempSync(join(tmpdir(), "bowerbird-chrome-"));
  const chrome = spawn(
    "/bin/sh",
    ["-c", GROUP, CHROME, ...CHROME_ARGS, "--allow-file-access-from-files", "--remote-debugging-port=0", `--user-data-dir=${join(dir, "profile")}`, "about:blank"],
    { detached: true, stdio: ["pipe", "ignore", "pipe"] },
  );
  const ended = new Promise<void>((done) => chrome.on("close", () => done()));
  let said = "";
  const ws = await new Promise<string>((up, failed) => {
    chrome.stderr.setEncoding("utf8").on("data", (chunk: string) => {
      said += chunk;
      const address = /DevTools listening on (ws:\S+)/.exec(said)?.[1];
      if (address) up(address);
    });
    chrome.on("error", failed);
    chrome.on("close", () => failed(new Error(`Chrome ended before it was up: ${said}`)));
  });
  // Let this process end while Chrome runs; `stop` holds it again.
  for (const handle of [chrome, chrome.stdin, chrome.stderr]) handle.unref();
  let stopping: Promise<void> | undefined;
  const stop = () =>
    (stopping ??= (async () => {
      for (const handle of [chrome, chrome.stdin, chrome.stderr]) handle.ref();
      const late = setTimeout(() => chrome.stdin.end(), 5_000);
      await cdp({ ws, close: true }, 5_000).catch(() => chrome.stdin.end());
      await ended;
      clearTimeout(late);
      rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
    })());
  return { ws, stop };
}

/** A DevTools task for `chrome-cdp.ts`, run on a worker thread: a page test's globals are happy-dom's. */
export type Task = { ws: string } & ({ close: true } | { url: string; colorOff: boolean });

/** Runs `task`, ended after `ms` if not done. */
export function cdp(task: Task, ms = LIMITS.testMs): Promise<string> {
  const worker = new Worker(new URL("./chrome-cdp.ts", import.meta.url), { workerData: task, execArgv: [] });
  const late = setTimeout(() => worker.terminate(), ms);
  return new Promise<string>((done, failed) => {
    worker.once("message", done);
    worker.once("error", failed);
    worker.once("exit", () => failed(new Error("Chrome did not answer in time")));
  }).finally(() => {
    clearTimeout(late);
    void worker.terminate();
  });
}
