// The dialog's trigger. Run by `pnpm check` with Node's test runner.
import assert from "node:assert/strict";
import { test } from "node:test";
import { refused, SCOPE_REFUSED } from "../src/api.ts";

const answer = (error: object) => new Response(JSON.stringify({ error }), { status: 403 });

test("a call refused for a missing scope is announced, and a refusal of another service is not", async () => {
  const heard: string[] = [];
  const window = new EventTarget();
  window.addEventListener(SCOPE_REFUSED, (event) => heard.push((event as CustomEvent).detail.message));
  Object.assign(globalThis, { window });
  await assert.rejects(refused(answer({ kind: "forbidden", message: "Unauthorized" })));
  assert.deepEqual(heard, []);
  await assert.rejects(refused(answer({ kind: "forbidden", message: "no scope", lacks: ["delete"] })), { message: "no scope" });
  assert.deepEqual(heard, ["no scope"]);
});
