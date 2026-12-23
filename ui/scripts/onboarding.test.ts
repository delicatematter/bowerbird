// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { ASKED, STEPS, awaitSaved, closedBySetup, importDone, nextStep, stepAt, stepMark, type Step } from "../src/onboarding.ts";

const PAGES = ["/", "/wants", "/downloads", "/activity", "/compare", "/settings", "/settings/storage", "/titles/title_1", "/started", "/start/x"];
const passed = (...steps: Step[]): ReadonlySet<Step> => new Set(steps);
const without = (step: Step) => passed(...ASKED.filter((one) => one !== step));

test("until setup is ended a person reaches no page but setup's own", () => {
  assert.deepEqual(PAGES.filter((path) => !closedBySetup({ unfinished: true }, path)), []);
  for (const own of ["/start", "/start?step=tracker", "/start#x"]) assert.equal(closedBySetup({ unfinished: true }, own), false, own);
});

test("an install whose setup is over, or whose state cannot be read, has every page open", () => {
  for (const state of [{ unfinished: false }, undefined]) assert.deepEqual(PAGES.filter((path) => closedBySetup(state, path)), []);
});

test("the last step opens once every other one is done or skipped", () => {
  const all = Object.fromEntries(ASKED.map((step) => [step, true]));
  assert.equal(nextStep(all, passed()), "complete", "all done");
  assert.equal(nextStep({ ...all, tracker: false }, passed("tracker")), "complete", "one skipped");
  assert.equal(nextStep({ ...all, tracker: false }, passed()), "tracker", "one untouched");
  assert.equal(nextStep({ ...all, client: undefined }, passed()), "client", "one not read yet");
  assert.equal(nextStep({ paths: true }, passed(...ASKED)), "complete", "all skipped but the Media paths");
  assert.equal(nextStep({}, passed(...ASKED)), "paths", "no Media path, whatever was passed");
});

test("?step= opens that step; the last one only when it is its turn", () => {
  const at = (search: string, of: ReadonlySet<Step>, ended = false) => stepAt(new URLSearchParams(search), { paths: true }, of, ended);
  assert.equal(at("step=tracker", passed()), "tracker");
  assert.equal(at("", passed("arr")), "profiles", "the first still to do");
  assert.equal(at("step=gone", passed("arr", "profiles")), "import");
  assert.equal(at("step=complete", without("tracker")), "tracker");
  assert.equal(at("step=complete", passed(...ASKED)), "complete");
  assert.equal(at("", passed(), true), "arr", "setup is over");
  assert.equal(at("step=complete", passed(), true), "complete", "setup is over");
});

test("a step reads Done by its setting and Skipped once passed without it", () => {
  assert.deepEqual([stepMark(true, false), stepMark(true, true), stepMark(false, true), stepMark(false, false)], ["done", "done", "skipped", undefined]);
  assert.equal(stepMark(undefined, true), undefined, "not read yet");
  assert.equal(stepMark(awaitSaved(false, true), true), undefined, "saved, not read back");
  assert.equal(stepMark(awaitSaved(true, true), true), "done");
});

test("a Radarr or Sonarr kept with no import run yet leaves its step unmarked, not Skipped", () => {
  const at = "2026-12-23T10:00:00Z";
  const compared = (read: boolean) => ({ media_paths: [], not_matched: 0, read });
  const failed = { kind: "unavailable" as const, message: "no answer" };
  const cases: [string, Parameters<typeof importDone>, string | undefined][] = [
    ["nothing given", [{ finished_at: null, error: null, compared: compared(false) }, false], "skipped"],
    ["kept, not run", [{ finished_at: null, error: null, compared: compared(false) }, true], undefined],
    ["kept, stopped short", [{ finished_at: at, error: failed, compared: compared(false) }, true], undefined],
    ["stopped short", [{ finished_at: at, error: failed, compared: compared(false) }, false], "skipped"],
    ["finished", [{ finished_at: at, error: null, compared: compared(false) }, false], "done"],
    ["finished before a restart", [{ finished_at: null, error: null, compared: compared(true) }, true], "done"],
  ];
  for (const [name, given, mark] of cases) assert.equal(stepMark(importDone(...given), true), mark, name);
});

test("setup shows what is missing before a Tracker starts a search for it", () => {
  const at = (step: string) => STEPS.findIndex((one) => one.step === step);
  assert.ok(at("arr") < at("paths") && at("paths") < at("import") && at("import") < at("missing") && at("missing") < at("tracker"));
});
