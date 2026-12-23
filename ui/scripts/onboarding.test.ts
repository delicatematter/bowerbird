// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { STEPS, awaitSaved, countedWarnings, opensOnboarding, stepAt, furthestStep, importDone, stepMark } from "../src/onboarding.ts";

const state = (unfinished: boolean) => ({ media_paths: 0, trackers: 0, skipped: false, unfinished, metadata: null, profiles: [], profiles_answered: false });

test("only the home page opens onboarding, while it is unfinished", () => {
  assert.equal(opensOnboarding(state(true), "/"), true);
  assert.equal(opensOnboarding(state(false), "/"), false);
  assert.equal(opensOnboarding(state(true), "/settings/storage"), false);
});

test("?step= opens that step, an unknown or missing one opens the first", () => {
  const at = (search: string) => STEPS[stepAt(new URLSearchParams(search))]?.step;
  assert.equal(at(""), "arr");
  assert.equal(at("step=missing"), "missing");
  assert.equal(at("step=import"), "import");
  assert.equal(at("step=tracker"), "tracker");
  assert.equal(at("step=gone"), "arr");
});

test("setup counts no Warning for a download client not set yet; every other page does", () => {
  const listed = { total: 3, items: [{ client: "off" as const }, { client: "down" as const }, {}] };
  assert.equal(countedWarnings(listed, "/start"), 2);
  assert.equal(countedWarnings(listed, "/"), 3);
  assert.equal(countedWarnings({ total: 1, items: [{ client: "refused" }] }, "/start"), 1, "a client set wrong counts");
});

test("a passed step's mark is the same whichever other step is open", () => {
  const marks = (done: boolean[], index: number) => new Set(done.map((_, at) => at).filter((at) => at !== index).map((at) => stepMark(index, at, 2, done)));
  assert.deepEqual(marks([true, false, true], 1), new Set(["skipped"]), "a later step was opened");
  assert.deepEqual(marks([true, false, true], 0), new Set(["done"]));
  assert.equal(stepMark(1, 0, 0, [true, false, true]), undefined, "a later step done by itself passes nothing");
  assert.equal(stepMark(1, 0, 0, [true, false, false], true), "skipped", "onboarding was skipped");
});

test("a step finished or not read yet is never marked skipped", () => {
  const read = { arr: undefined, profiles: false, paths: false, import: false, missing: false, client: false, tracker: true, agent: false };
  const done = awaitSaved(read, new Set(["paths", "tracker"]));
  assert.deepEqual([2, 1, 6, 0].map((index) => stepMark(index, 4, 4, done)), [undefined, "skipped", "done", undefined]);
  assert.equal(stepMark(0, 1, 1, done, true), undefined, "onboarding was skipped");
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
  for (const [name, given, mark] of cases) assert.equal(stepMark(3, 4, 4, [false, false, false, importDone(...given)]), mark, name);
});

test("setup shows what is missing before a Tracker starts a search for it", () => {
  const at = (step: string) => STEPS.findIndex((one) => one.step === step);
  assert.ok(at("arr") < at("paths") && at("paths") < at("import") && at("import") < at("missing") && at("missing") < at("tracker"));
});

test("the furthest step opened is kept while a person goes back", () => {
  const held = new Map<string, string>();
  const kept = { getItem: (key: string) => held.get(key) ?? null, setItem: (key: string, value: string) => void held.set(key, value) };
  assert.deepEqual([0, 3, 1].map((at) => furthestStep(at, kept)), [0, 3, 3]);
});
