// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { ASKED, STEPS, awaitSaved, canGoOn, closedBySetup, importDone, importGiven, imported, importShare, isConnected, isPast, isStepChange, markOf, modeAfterImport, nextStep, pathsNow, pressNext, reachable, readUntil, scanDone, skipped, stepAt, stepFailed, stepMark, trackersConnected, type Step } from "../src/onboarding.ts";

const unseen = [{ source: "radarr" as const, folder: "/data/movies", titles: 2, files: 2, suggested: null, typed: null, left_out: false }];

const PAGES = ["/", "/wants", "/downloads", "/activity", "/compare", "/settings", "/settings/storage", "/titles/title_1", "/started", "/start/x"];
const passed = (...steps: Step[]): ReadonlySet<Step> => new Set(steps);
const without = (step: Step) => passed(...ASKED.filter((one) => one !== step));

test("until setup is ended a person reaches no page but setup's own", () => {
  assert.deepEqual(PAGES.filter((path) => !closedBySetup({ unfinished: true }, path)), []);
  for (const own of ["/start", "/start?step=scan", "/start?step=complete", "/start#x"]) assert.equal(closedBySetup({ unfinished: true }, own), false, own);
});

test("an install whose setup is over, or whose state cannot be read, has every page open", () => {
  for (const state of [{ unfinished: false }, undefined]) assert.deepEqual(PAGES.filter((path) => closedBySetup(state, path)), []);
});

test("the last step opens once every other one is done or skipped", () => {
  const all = Object.fromEntries(ASKED.map((step) => [step, true]));
  assert.equal(nextStep(all, passed()), "complete", "all done");
  assert.equal(nextStep({ ...all, import: false }, passed("import")), "complete", "one skipped");
  assert.equal(nextStep({ ...all, trackers: false }, passed()), "trackers", "one untouched");
  assert.equal(nextStep({ ...all, scan: undefined }, passed()), "scan", "one not read yet");
  assert.equal(nextStep({}, passed(...ASKED)), "complete", "every one skipped, the Media paths too");
});

test("Import opened past is asked no more once a later step was gone on from", () => {
  assert.equal(nextStep({ paths: true }, without("import")), "complete", "all others passed");
  assert.equal(nextStep({ client: true, paths: true }, passed("trackers")), "scan", "Scan opened past stays to do");
  assert.equal(nextStep({ paths: true }, passed()), "import", "nothing gone on from");
});

test("?step= opens that step only once every one before it is done or gone on from", () => {
  const at = (search: string, of: ReadonlySet<Step>, ended = false) => stepAt(new URLSearchParams(search), { client: true, paths: true }, of, ended);
  assert.equal(at("step=trackers", passed("import")), "scan", "Scan is still to do");
  assert.equal(at("step=trackers", passed("import", "scan")), "trackers");
  assert.equal(at("step=import", passed("import", "scan")), "import", "one gone on from");
  assert.equal(at("", passed("import")), "scan", "the first still to do");
  assert.equal(at("step=gone", passed("import")), "scan");
  assert.equal(at("step=complete", without("trackers")), "trackers");
  assert.equal(at("step=complete", passed(...ASKED)), "complete");
  assert.equal(at("", passed(), true), "import", "setup is over");
  assert.equal(at("step=complete", passed(), true), "complete", "setup is over");
});

test("on a new install an address kept from the last one opens Import, and no other step can be opened", () => {
  for (const { step } of STEPS) assert.equal(stepAt(new URLSearchParams({ step }), {}, passed(), false), "import", step);
  assert.deepEqual(STEPS.filter(({ step }) => reachable(step, {}, passed(), false)).map(({ step }) => step), ["import"]);
});

test("the open step stays through Back, Forward and every read; only a move within setup changes it", () => {
  const all = Object.fromEntries(ASKED.map((step) => [step, true]));
  const at = (search: string, done: Parameters<typeof stepAt>[1], open: Step, popped: boolean) => stepAt(new URLSearchParams(search), done, passed(), false, open, popped);
  assert.equal(at("step=trackers", all, "paths", true), "paths", "Back or Forward");
  assert.equal(at("", all, "paths", true), "paths", "Back to a page setup closes");
  assert.equal(at("step=trackers", all, "paths", false), "trackers", "a click on the step");
  assert.equal(at("step=scan", {}, "scan", false), "scan", "a read that takes back what was done before it");
  assert.equal(at("step=scan", {}, "import", false), "import", "a link to one not reached");
});

test("only a move from one step to another replaces the history entry", () => {
  assert.equal(isStepChange("/start", "/start?step=scan"), true);
  assert.deepEqual([["/", "/start"], ["/start", "/"], ["/wants", "/wants?state=stuck"]].filter(([from, to]) => isStepChange(from!, to!)), []);
});

test("a step reads Done by its setting and Skipped once passed without it", () => {
  assert.deepEqual([stepMark(true, false), stepMark(true, true), stepMark(false, true), stepMark(false, false)], ["done", "done", "skipped", undefined]);
  assert.equal(stepMark(undefined, true), undefined, "not read yet");
  assert.equal(stepMark(awaitSaved(false, true), true), undefined, "saved, not read back");
  assert.equal(stepMark(awaitSaved(true, true), true), "done");
});

test("each step before the open one reads Skipped unless its setting holds, and stays to do", () => {
  const done = { import: false, client: false, paths: true, scan: false, trackers: false };
  const marks = (open: Step, of: ReadonlySet<Step>) => ASKED.map((step) => stepMark(done[step], isPast(step, open, of)));
  assert.deepEqual(marks("trackers", passed("import")), ["skipped", "skipped", "done", "skipped", undefined]);
  assert.deepEqual(marks("import", passed("trackers")), [undefined, undefined, "done", undefined, "skipped"], "gone on from, then back");
  assert.equal(nextStep(done, passed("import", "client")), "scan");
});

test("a download client that does not answer says so, and one skipped reads Skipped", () => {
  const word = (client: Parameters<typeof stepFailed>[1]) => markOf(client && client === "ready", true, stepFailed("client", client, false)).word;
  assert.deepEqual([word("ready"), word("off"), word("down"), word(undefined)], [undefined, "Skipped", "Not answering", undefined]);
});

test("a Radarr or Sonarr given leaves Import done, and Scan unmarked until its import is in", () => {
  const at = "2026-12-23T10:00:00Z";
  const compared = (read: boolean) => ({ media_paths: [], not_matched: 0, read });
  const failed = { kind: "unavailable" as const, message: "no answer" };
  const idle = { running: false, unseen: [], finished_at: null, error: null, compared: compared(false), waits_for_path: false };
  const cases: [string, Parameters<typeof importDone>[0], boolean, string, string | undefined][] = [
    ["nothing given", idle, false, "skipped", "done"],
    ["given, not run", idle, true, "done", undefined],
    ["given, stopped short", { ...idle, finished_at: at, error: failed }, true, "done", undefined],
    ["stopped short", { ...idle, finished_at: at, error: failed }, false, "skipped", "done"],
    ["finished", { ...idle, finished_at: at }, false, "done", "done"],
    ["finished before a restart", { ...idle, compared: compared(true) }, true, "done", "done"],
    ["running, nothing kept", { ...idle, running: true, compared: null }, false, "done", undefined],
    ["read, waits for a folder", { ...idle, unseen }, false, "done", undefined],
    ["read, waits for a Media path", { ...idle, waits_for_path: true }, false, "done", undefined],
  ];
  for (const [name, run, given, first, scan] of cases) assert.deepEqual([stepMark(importDone(run, given), true), stepMark(scanDone(run, given, true, true, false), true)], [first, scan], name);
  assert.equal(stepMark(scanDone(idle, true, true, true, true), true), "skipped", "gone on with the import still to come");
});

test("Scan is done once gone on from with issues left, and skipped while a scan has not succeeded", () => {
  const idle = { running: false, unseen: [], finished_at: null, error: null, compared: null, waits_for_path: false };
  const mark = (scanned: boolean, nothingLeft: boolean, passed: boolean) => stepMark(scanDone(idle, false, scanned, nothingLeft, passed), passed);
  assert.equal(mark(true, false, true), "done");
  assert.notEqual(mark(true, false, false), "done", "issues still to look at");
  assert.equal(mark(true, true, false), "done", "nothing to look at");
  assert.equal(mark(false, true, true), "skipped");
});

test("Scan skipped with folders to confirm stays skipped, and its mark still says so", () => {
  const all = { import: true, client: true, paths: true, scan: undefined, trackers: true };
  assert.equal(nextStep(all, passed(...ASKED)), "complete");
  assert.deepEqual(markOf(undefined, true, stepFailed("scan", "ready", true)), { mark: "failed", word: "Folders to confirm" });
});

test("an import reads as in once it finished, also when a restart forgot the run", () => {
  const run = { running: false, unseen: [], finished_at: null, error: null, compared: null, waits_for_path: false };
  const read = { read: true, not_matched: 0, media_paths: [] };
  assert.equal(imported(run), false);
  assert.equal(imported({ ...run, compared: read }), true, "restarted");
  assert.equal(imported({ ...run, compared: read, running: true }), false, "runs again");
  assert.equal(imported({ ...run, compared: read, unseen }), false, "waits");
});

test("Shadow follows Import: on with a Radarr or Sonarr, off without", () => {
  const of = { given: false, kept: false, shadow: true, pinned: false, ended: false };
  assert.equal(modeAfterImport(of), "active", "skipped");
  assert.equal(modeAfterImport({ ...of, kept: true }), undefined, "skipped with one kept");
  assert.equal(modeAfterImport({ ...of, given: true }), undefined, "a new install is in Shadow already");
  assert.equal(modeAfterImport({ ...of, given: true, shadow: false }), "shadow", "given after a Skip");
  assert.equal(modeAfterImport({ ...of, given: true, shadow: false, kept: true }), undefined, "turned off on Complete, then back");
  for (const given of [true, false]) for (const shadow of [true, false]) for (const stays of [{ pinned: true }, { ended: true }]) assert.equal(modeAfterImport({ ...of, given, shadow, ...stays }), undefined);
});

test("setup shows what is missing before a Tracker starts a search for it", () => {
  assert.deepEqual(STEPS.map(({ step }) => step), ["import", "client", "paths", "scan", "trackers", "complete"]);
});

test("Next goes on only once the step is confirmed, and shows how far it is", async () => {
  const press = async (apply: () => Promise<boolean>, stands = () => true) => {
    const seen: (string | undefined)[] = [];
    await pressNext({ apply, mark: (now) => seen.push(now), failed: (why) => why !== undefined && seen.push(String(why)), seen: async () => seen.push("seen"), stands, go: () => seen.push("go") });
    return seen;
  };
  assert.deepEqual(await press(async () => true), ["working", "confirmed", "seen", "go"]);
  assert.deepEqual(await press(async () => false), ["working", undefined], "refused: it stays");
  assert.deepEqual(await press(() => Promise.reject(new Error("no answer"))), ["working", "Error: no answer", undefined], "failed: it stays and says why");
  let here = true;
  const skippedMeanwhile = await press(async () => !(here = false), () => here);
  assert.deepEqual(skippedMeanwhile, ["working"], "Skip went on already: it opens nothing");
});

test("a wait ends with the work, or once the step is left", async () => {
  const states = [1, 2, 3];
  assert.equal(await readUntil(async () => states.shift(), (one) => one === 3, () => true, async () => undefined), 3);
  let reads = 0;
  assert.equal(await readUntil(async () => ++reads, () => false, () => reads < 2, async () => undefined), undefined);
});

test("Skip goes to the following step, and past Scan with no Media path to scan", () => {
  for (const step of ASKED) assert.deepEqual(skipped(step, 1), [step]);
  assert.deepEqual(skipped("paths", 0), ["paths", "scan"]);
  assert.deepEqual(skipped("paths", undefined), ["paths"], "not read");
  assert.deepEqual(skipped("import", 0), ["import"]);
});

test("each app shows its own share of the import, films first", () => {
  const at = (done: number) => [importShare("radarr", { films: 10, shows: 4, done }), importShare("sonarr", { films: 10, shows: 4, done })];
  assert.deepEqual(at(3), [{ done: 3, of: 10 }, { done: 0, of: 4 }]);
  assert.deepEqual(at(12), [{ done: 10, of: 10 }, { done: 2, of: 4 }]);
  assert.equal(importShare("sonarr", { films: 10, shows: 0, done: 3 }), undefined, "not in it");
});

test("Next can go on with a step only once it holds something, all of it is read, and nothing in it is refused", () => {
  const rows: [string, Parameters<typeof canGoOn>[0], boolean][] = [
    ["ready", { given: true, refused: false }, true],
    ["nothing in it", { given: false, refused: false }, false],
    ["an answer is out", { given: true, asking: true, refused: false }, false],
    ["a field is empty or refused", { given: true, refused: true }, false],
  ];
  for (const [name, now, on] of rows) assert.equal(canGoOn(now), on, name);
});

const [ok, failed] = [{ answer: { ok: true } }, { answer: { ok: false } }];

test("a connection stands only while its last Connect succeeded with the values in its fields", () => {
  const rows: [string, Parameters<typeof isConnected>[0], boolean][] = [
    ["untouched", {}, false],
    ["typed, never connected", { edited: true }, false],
    ["asking", { answer: "asking" }, false],
    ["failed", failed, false],
    ["succeeded", ok, true],
    ["edited after a success", { ...ok, edited: true }, false],
  ];
  for (const [name, now, on] of rows) assert.equal(isConnected(now), on, name);
});

test("Import can go on once an app is connected, or one is kept, did not fail since and is not typed over", () => {
  const none = { connected: false, kept: [], typed: false, imported: false };
  const rows: [string, Parameters<typeof importGiven>[0], boolean][] = [
    ["an empty install", none, false],
    ["typed, not connected", { ...none, typed: true }, false],
    ["one connected, the other typed or refused", { ...none, connected: true, typed: true }, true],
    ["back after the import", { ...none, kept: [{}] }, true],
    ["back after an import whose app is not kept", { ...none, imported: true }, true],
    ["a kept one typed over", { ...none, kept: [{}], typed: true }, false],
    ["a kept one connected again", { ...none, kept: [ok] }, true],
    ["a kept one that failed", { ...none, kept: [failed], imported: true }, false],
    ["one of two kept ones failed", { ...none, kept: [failed, ok] }, true],
  ];
  for (const [name, now, given] of rows) assert.equal(importGiven(now), given, name);
});

test("Media paths can go on once there is one and every folder can be one", () => {
  const good = { folder: true };
  const rows: [string, Parameters<typeof pathsNow>[0], boolean][] = [
    ["none, or the last one removed", [], false],
    ["all found", [good, good], true],
    ["one still looked at", [good, undefined], false],
    ["one not there", [good, { folder: false }], false],
    ["one inside another", [good, { folder: true, overlaps: "Inside movies" }], false],
    ["one whose check got no answer, which Next asks again", [good, { folder: false, failed: true }], true],
  ];
  for (const [name, checks, on] of rows) assert.equal(canGoOn(pathsNow(checks)), on, name);
});

test("Trackers can go on once each of a person's own is connected, and one of a Prowlarr's", () => {
  const rows: [string, Parameters<typeof trackersConnected>[0], boolean][] = [
    ["none, or the last one removed or off", { own: [], theirs: [] }, false],
    ["each connected", { own: [ok, ok], theirs: [] }, true],
    ["one never connected", { own: [ok, {}], theirs: [] }, false],
    ["one failed", { own: [ok, failed], theirs: [] }, false],
    ["one of a Prowlarr's connected", { own: [], theirs: [failed, {}, ok] }, true],
    ["none of a Prowlarr's connected", { own: [ok], theirs: [failed, {}] }, false],
    ["a Prowlarr's connected, one's own not", { own: [{}], theirs: [ok] }, false],
  ];
  for (const [name, now, on] of rows) assert.equal(trackersConnected(now), on, name);
});
