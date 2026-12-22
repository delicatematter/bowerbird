// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { STEPS, countedWarnings, opensOnboarding, stepAt } from "../src/onboarding.ts";

const state = (unfinished: boolean) => ({ media_paths: 0, trackers: 0, skipped: false, unfinished, metadata: null, profiles: [], profiles_answered: false });

test("only the home page opens onboarding, while it is unfinished", () => {
  assert.equal(opensOnboarding(state(true), "/"), true);
  assert.equal(opensOnboarding(state(false), "/"), false);
  assert.equal(opensOnboarding(state(true), "/settings/storage"), false);
});

test("?step= opens that step, an unknown or missing one opens the first", () => {
  const at = (search: string) => STEPS[stepAt(new URLSearchParams(search))]?.step;
  assert.equal(at(""), "paths");
  assert.equal(at("step=scan"), "scan");
  assert.equal(at("step=import"), "import");
  assert.equal(at("step=tracker"), "tracker");
  assert.equal(at("step=gone"), "paths");
});

test("setup counts no Warning for a download client not set yet; every other page does", () => {
  const listed = { total: 3, items: [{ client: "off" as const }, { client: "down" as const }, {}] };
  assert.equal(countedWarnings(listed, "/start"), 2);
  assert.equal(countedWarnings(listed, "/"), 3);
  assert.equal(countedWarnings({ total: 1, items: [{ client: "refused" }] }, "/start"), 1, "a client set wrong counts");
});
