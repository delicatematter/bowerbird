// `pnpm test [files]`: the one way UI tests run, under `limits.ts`. Runs the tests in this process
// so that when it ends, by any means, every test process loses its parent and ends too.
import { globSync } from "node:fs";
import { run } from "node:test";
import { spec } from "node:test/reporters";
import { HEAP_FLAG, LIMITS } from "./limits.ts";

const given = process.argv.slice(2);
const files = given.length > 0 ? given : globSync("scripts/*.test.ts");

// `timeout` or a closed terminal can end the parent without a signal reaching this process. The
// watchdog makes the same check for each test process; this runner is not under one.
const parent = process.ppid;
setInterval(() => process.ppid !== parent && process.exit(1), 500).unref();

const tests = run({
  files,
  concurrency: LIMITS.files,
  timeout: LIMITS.testMs,
  forceExit: true,
  execArgv: [HEAP_FLAG, "--import", new URL("./watchdog.ts", import.meta.url).href],
});
tests.on("test:fail", () => (process.exitCode = 1));
tests.compose(spec).pipe(process.stdout);
