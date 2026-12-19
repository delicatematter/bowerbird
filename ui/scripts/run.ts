// `pnpm test [files]`: the one way UI tests run, under `limits.ts`. Runs the tests in this process
// so that when it ends, by any means, every test process loses its parent and ends too.
import { existsSync, globSync } from "node:fs";
import { resolve } from "node:path";
import { run } from "node:test";
import { spec } from "node:test/reporters";
import { BROWSER_ENV, CHROME, startChrome } from "./chrome.ts";
import { HEAP_FLAG, LIMITS } from "./limits.ts";

const given = process.argv.slice(2);
const files = given.length > 0 ? given : globSync("scripts/*.test.ts");

// `timeout` or a closed terminal can end the parent without a signal reaching this process. The
// watchdog makes the same check for each test process; this runner is not under one.
const parent = process.ppid;

// One Chrome for the whole run (#2805); each test process reaches it at the address in its
// environment. A run started by a test uses the outer run's.
const chrome = !process.env[BROWSER_ENV] && existsSync(CHROME) ? await startChrome() : undefined;
if (chrome) process.env[BROWSER_ENV] = chrome.ws;
const end = async (code: number) => {
  await chrome?.stop();
  process.exit(code);
};
setInterval(() => process.ppid !== parent && end(1), 500).unref();
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) process.once(signal, () => end(1));

// No `forceExit` (#2357): it ends a test process with `process.exit`, which on macOS drops what the
// process has not yet written to its pipe, so a file's last results never arrive and it reads green.
const tests = run({
  files,
  concurrency: LIMITS.files,
  timeout: LIMITS.testMs,
  execArgv: [HEAP_FLAG, "--import", new URL("./watchdog.ts", import.meta.url).href],
});
tests.on("test:fail", () => (process.exitCode = 1));

// A file is whole when its process sent its own summary and a result for each test it registered:
// the runner's own result for a file passes even when the file's results never arrived.
type Tally = { file: string; registered: number; reported: number; summed: boolean };
const tallies = new Map(files.map((file): [string, Tally] => [resolve(file), { file, registered: 0, reported: 0, summed: false }]));
// `entryFile` is set only on what a test process sent.
const count = (key: "registered" | "reported" | "summed") => (data: { entryFile?: string }) => {
  const tally = data.entryFile === undefined ? undefined : tallies.get(data.entryFile);
  if (!tally) return;
  if (key === "summed") tally.summed = true;
  else tally[key]++;
};
tests.on("test:enqueue", count("registered"));
tests.on("test:pass", count("reported"));
tests.on("test:fail", count("reported"));
tests.on("test:summary", count("summed"));

const report = tests.compose(spec);
report.pipe(process.stdout);
report.on("end", async () => {
  for (const t of tallies.values()) {
    if (t.summed && t.reported > 0 && t.reported >= t.registered) continue;
    process.stdout.write(`✖ ${t.file}: ${t.reported} of ${t.registered} tests reported${t.summed ? "" : ", no summary"}\n`);
    process.exitCode = 1;
  }
  await chrome?.stop();
});
