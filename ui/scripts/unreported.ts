// A test process that ends mid-run, for `run.test.ts`; `ENDS` picks how.
import { test } from "node:test";

test("reports", () => {});

test("ends its own process", () => {
  if (process.env.ENDS === "exit") process.exit(0);
  else process.kill(process.pid, "SIGKILL");
});

test("never runs", () => {});
