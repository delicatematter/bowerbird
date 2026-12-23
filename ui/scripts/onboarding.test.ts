// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { STEPS, awaitSaved, countedWarnings, opensOnboarding, stepAt, furthestStep, importDone, missingHere, stepMark } from "../src/onboarding.ts";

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

test("a passed step's mark is the same whichever other step is open", () => {
  const marks = (done: boolean[], index: number) => new Set(done.map((_, at) => at).filter((at) => at !== index).map((at) => stepMark(index, at, 2, done)));
  assert.deepEqual(marks([true, false, true], 1), new Set(["skipped"]), "a later step was opened");
  assert.deepEqual(marks([true, false, true], 0), new Set(["done"]));
  assert.equal(stepMark(1, 0, 0, [true, false, true]), undefined, "a later step done by itself passes nothing");
  assert.equal(stepMark(1, 0, 0, [true, false, false], true), "skipped", "onboarding was skipped");
});

test("a step finished or not read yet is never marked skipped", () => {
  const read = { paths: false, profiles: false, tracker: true, import: undefined, client: false, scan: false, agent: false };
  const done = awaitSaved(read, new Set(["paths", "tracker"]));
  assert.deepEqual([0, 1, 5, 2].map((index) => stepMark(index, 4, 4, done)), [undefined, "skipped", "done", undefined]);
  assert.equal(stepMark(2, 0, 0, done, true), undefined, "onboarding was skipped");
});

test("a Radarr or Sonarr kept with no import run yet leaves Import unmarked, not Skipped", () => {
  const at = "2026-12-23T10:00:00Z";
  const failed = { kind: "unavailable" as const, message: "no answer" };
  const cases: [string, Parameters<typeof importDone>, string | undefined][] = [
    ["nothing given", [{ finished_at: null, error: null, compared: null }, false], "skipped"],
    ["kept, not run", [{ finished_at: null, error: null, compared: null }, true], undefined],
    ["kept, stopped short", [{ finished_at: at, error: failed, compared: null }, true], undefined],
    ["stopped short", [{ finished_at: at, error: failed, compared: null }, false], "skipped"],
    ["finished", [{ finished_at: at, error: null, compared: null }, false], "done"],
    ["finished before a restart", [{ finished_at: null, error: null, compared: { media_paths: [], not_matched: 0 } }, true], "done"],
  ];
  for (const [name, given, mark] of cases) assert.equal(stepMark(3, 4, 4, [false, false, false, importDone(...given)]), mark, name);
});

test("setup shows what is missing before a Tracker starts a search for it", () => {
  const at = (step: string) => STEPS.findIndex((one) => one.step === step);
  assert.ok(at("tracker") > at("import") && at("tracker") > at("scan"));
  const row = (theirs: number, found: number, missing: number) => ({ media_path_id: null, theirs, found, missing });
  assert.deepEqual(missingHere({ media_paths: [row(6, 0, 0), row(5, 4, 3)], not_matched: 2 }), { missing: 3, notFound: 7 });
});

test("the furthest step opened is kept while a person goes back", () => {
  const held = new Map<string, string>();
  const kept = { getItem: (key: string) => held.get(key) ?? null, setItem: (key: string, value: string) => void held.set(key, value) };
  assert.deepEqual([0, 3, 1].map((at) => furthestStep(at, kept)), [0, 3, 3]);
});
