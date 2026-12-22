// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { STEPS, opensOnboarding, stepAt } from "../src/onboarding.ts";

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
