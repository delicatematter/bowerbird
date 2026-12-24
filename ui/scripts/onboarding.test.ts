// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { ASKED, STEPS, awaitSaved, closedBySetup, heldByImport, importDone, imported, isPast, nextStep, opensOnScans, stepAt, stepMark, type Step } from "../src/onboarding.ts";

const unseen = [{ source: "radarr" as const, folder: "/data/movies", titles: 2, files: 2, suggested: null, typed: null, left_out: false }];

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

test("each step before the open one reads Skipped unless its setting holds, and stays to do", () => {
  const done = { profiles: true, arr: false, paths: false, import: false, missing: false, client: undefined, tracker: false };
  const marks = (open: Step, of: ReadonlySet<Step>) => ASKED.map((step) => stepMark(done[step], isPast(step, open, of)));
  assert.deepEqual(marks("missing", passed("arr")), ["skipped", "done", "skipped", "skipped", undefined, undefined, undefined]);
  assert.deepEqual(marks("tracker", passed()), ["skipped", "done", "skipped", "skipped", "skipped", undefined, undefined], "not read yet");
  assert.deepEqual(marks("arr", passed("tracker")), [undefined, "done", undefined, undefined, undefined, undefined, "skipped"], "gone on from, then back");
  assert.equal(nextStep(done, passed("arr")), "paths");
});

test("a Radarr or Sonarr kept with no import run yet leaves its step unmarked, not Skipped", () => {
  const at = "2026-12-23T10:00:00Z";
  const compared = (read: boolean) => ({ media_paths: [], not_matched: 0, read });
  const failed = { kind: "unavailable" as const, message: "no answer" };
  const idle = { running: false, unseen: [] };
  const cases: [string, Parameters<typeof importDone>, string | undefined][] = [
    ["nothing given", [{ ...idle, finished_at: null, error: null, compared: compared(false) }, false], "skipped"],
    ["kept, not run", [{ ...idle, finished_at: null, error: null, compared: compared(false) }, true], undefined],
    ["kept, stopped short", [{ ...idle, finished_at: at, error: failed, compared: compared(false) }, true], undefined],
    ["stopped short", [{ ...idle, finished_at: at, error: failed, compared: compared(false) }, false], "skipped"],
    ["finished", [{ ...idle, finished_at: at, error: null, compared: compared(false) }, false], "done"],
    ["finished before a restart", [{ ...idle, finished_at: null, error: null, compared: compared(true) }, true], "done"],
    ["running, nothing kept", [{ ...idle, running: true, finished_at: null, error: null, compared: null }, false], undefined],
    ["read, waits for a folder", [{ ...idle, unseen, finished_at: null, error: null, compared: compared(false) }, false], "done"],
  ];
  for (const [name, given, mark] of cases) assert.equal(stepMark(importDone(...given), true), mark, name);
});

test("while the import waits for a folder, setup is held at the Media paths and Import is not done", () => {
  const run = (running: boolean, waits: boolean) => ({ running, unseen: waits ? unseen : [], finished_at: null, error: null, compared: null });
  const others = { arr: true, profiles: true, missing: true, client: true, tracker: true };
  const next = (running: boolean, waits: boolean) => nextStep({ ...others, ...heldByImport(run(running, waits), true, true) }, passed("paths"));
  assert.equal(next(false, true), "paths", "waits, though passed and on disk");
  assert.equal(next(true, false), "import", "runs");
  assert.equal(next(false, false), "complete", "ended");
  assert.equal(stepMark(heldByImport(run(false, true), true, true).import, true), undefined, "neither Done nor Skipped");
  assert.equal(heldByImport(run(false, false), false, undefined).paths, false, "no Media path");
});

test("Media paths opens on its scans once there are any, unless Check just read folders to confirm", () => {
  const run = { running: false, unseen: [], finished_at: null, error: null, compared: null };
  const finished = { ...run, finished_at: "2026-12-24T00:00:00Z" };
  assert.equal(opensOnScans(run, 3, false), true, "reloaded");
  assert.equal(opensOnScans(run, 0, false), false, "none saved");
  assert.equal(opensOnScans(run, 3, true), false, "just checked");
  assert.equal(opensOnScans({ ...run, running: true }, 3, true), true, "runs");
  assert.equal(opensOnScans({ ...run, unseen }, 3, true), true, "waits");
  assert.equal(opensOnScans(finished, 3, true), true, "imported");
});

test("an import reads as in once it finished, also when a restart forgot the run", () => {
  const run = { running: false, unseen: [], finished_at: null, error: null, compared: null };
  const read = { read: true, not_matched: 0, media_paths: [] };
  assert.equal(imported(run), false);
  assert.equal(imported({ ...run, compared: read }), true, "restarted");
  assert.equal(imported({ ...run, compared: read, running: true }), false, "runs again");
  assert.equal(imported({ ...run, compared: read, unseen }), false, "waits");
});

test("setup shows what is missing before a Tracker starts a search for it", () => {
  const at = (step: string) => STEPS.findIndex((one) => one.step === step);
  assert.ok(at("arr") < at("paths") && at("paths") < at("import") && at("import") < at("missing") && at("missing") < at("tracker"));
});
