// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { loadsNewUi, noteServed } from "../src/newer-ui.ts";

const answer = (ui?: string) => ({ headers: new Headers(ui ? { "x-bowerbird-ui": ui } : {}) });
const OLD = "/assets/index-A.js";
const NEW = "/assets/index-B.js";

test("a tab loads the next page from the server once an answer named another UI, and never over unsaved values", () => {
  assert.equal(loadsNewUi(OLD, false), false, "no answer yet");
  noteServed(answer(OLD));
  assert.equal(loadsNewUi(OLD, false), false, "a restart into the same UI");
  noteServed(answer(NEW));
  assert.equal(loadsNewUi(OLD, true), false, "unsaved values");
  assert.equal(loadsNewUi(OLD, false), true, "saved or left");
  noteServed(answer());
  assert.equal(loadsNewUi(OLD, false), true, "a proxy's answer in between forgets nothing");
  assert.equal(loadsNewUi(NEW, false), false, "loaded");
  assert.equal(loadsNewUi(undefined, false), false, "Vite's dev server");
});
