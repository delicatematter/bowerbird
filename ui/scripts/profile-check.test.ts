// pnpm test
// #1620: the Check takes a running time as a Span and shows the one it was measured against.
// #1911: each of its fields has a visible label, and a refusal of one shows at it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { ProfileCheckOutput } from "../src/types.ts";
import { calls, done, load, mount, refusal, type Answers, type Page } from "./page.ts";

after(done);

const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");

const CHECKED: ProfileCheckOutput = {
  quality: { audio: null, codec: null, hdr: null, modifier: null, resolution: "1080p", size: null, source: "webdl" },
  running: { length: "2h", assumed: true },
  per_hour: null,
  level: 1,
  on_target: false,
  lacked: null,
  rule_reason: null,
  language_judged: true,
  levels: [],
  warnings: [],
};

const FILM = { id: "title_made-up", kind: "film", name: "Paper Lanterns", year: 2017, tags: ["english"] };

const answers = (check: unknown): Answers => ({
  title_list: (args) => {
    const items = FILM.name.includes(String(args.name)) ? [{ title: FILM }] : [];
    return { all: items.length, items, media_paths: [], next_offset: null, total: items.length };
  },
  profile_list: { profiles: [{ id: "made-up", origin: "config", item: {}, levels: [] }], titles: {} },
  config_schema: { fields: { profile: [] } },
  config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: {} }] }] },
  profile_check: check,
});

const open = (check: unknown) => mount(() => createElement(ProfilePage, { id: "made-up" }), "/settings/profiles/made-up", answers(check));

/** The input its visible label names. */
const labeled = (page: Page, label: string) => document.getElementById(page.find<HTMLLabelElement>(label, "label").htmlFor) as HTMLInputElement;

/** The refusal shown in the field its visible label names. */
const shownAt = (page: Page, label: string) => page.find(label, "label").closest(".field")?.querySelector(".field-error")?.textContent;

const alerts = (page: Page) => page.findAll((element) => element.getAttribute("role") === "alert").length;

test("a typed running time goes as typed, and the answer's shows with the result", async () => {
  const page = await open(CHECKED);
  await page.type(labeled(page, "Release name"), "Film.2020.1080p.WEB-DL-A");
  await page.type(labeled(page, "Running time"), "2h10m");
  await page.click(page.find("Check", "button"));
  assert.equal(calls.find((call) => call.name === "profile_check")?.args.running, "2h10m");
  assert.match(page.text(), /2 h, running time assumed/);
});

// #2100: the running time read "2h10m" beside a Level's "2 h 10 min".
// Mutation: the line back on `result.running.length`.
test("the running time reads as the Levels' words read it", async () => {
  const level = { level: 1, resolution: "1080p", met: true, on_target: false, why: "meets it, off target (3GB/h, 6.5GB for 2 h 10 min)" };
  const page = await open({ ...CHECKED, running: { length: "2h10m", assumed: false }, per_hour: "4.38GB/h", levels: [level] });
  await page.type(labeled(page, "Release name"), "Film.2020.1080p.WEB-DL-A");
  await page.click(page.find("Check", "button"));
  assert.equal(page.text().match(/2 h 10 min/g)?.length, 2);
  assert.doesNotMatch(page.text(), /2h10m/);
});

// A pack runs past a day; the why is `Running::words` for 30 h (running.rs).
test("a running time past a day reads in days, as the Levels' words read it", async () => {
  const level = { level: 1, resolution: "1080p", met: true, on_target: false, why: "meets it, off target (3GB/h, 90GB for 1 d 6 h)" };
  const page = await open({ ...CHECKED, running: { length: "30h", assumed: false }, per_hour: "3GB/h", levels: [level] });
  await page.type(labeled(page, "Release name"), "Show.S01.1080p.WEB-DL-A");
  await page.click(page.find("Check", "button"));
  assert.equal(page.text().match(/1 d 6 h/g)?.length, 2);
});

// `profile_check`'s refusal of a bad Span, word for word as the server answers it.
const BAD_RUNNING = "running: a length of time, like 1w2d, 6h or 90s";

test("a running time the server refuses reads at the Running time field, in the words it takes", async () => {
  const page = await open(() => refusal("invalid_input", BAD_RUNNING));
  await page.type(labeled(page, "Release name"), "Film.2020.1080p.WEB-DL-A");
  await page.type(labeled(page, "Running time"), "two hours");
  await page.click(page.find("Check", "button"));
  assert.equal(shownAt(page, "Running time"), "A length of time, like 1w2d, 6h or 90s");
  assert.equal(shownAt(page, "Release name"), undefined);
  assert.equal(alerts(page), 0);
  assert.doesNotMatch(page.text(), /Running:/);
  await page.type(labeled(page, "Running time"), "2h");
  assert.equal(shownAt(page, "Running time"), undefined);
});

// #2015: a Rule that reads the name turns it down at any Level, as a search does.
// Mutation: the Check reads only `level`: it says Taken.
test("a name a Rule turns down is not taken at its level", async () => {
  const page = await open({ ...CHECKED, rule_reason: "3D" });
  await page.type(labeled(page, "Release name"), "Film.2020.3D.1080p.WEB-DL-A");
  await page.click(page.find("Check", "button"));
  assert.match(page.text(), /Not taken: 3D/);
  assert.doesNotMatch(page.text(), /Taken, level/);
});

// #2015: the page knows no film, so a name stating a language is not called Taken.
// Mutation: the line ignores `language_judged`: it says Taken.
test("a language the Check could not judge is never Taken", async () => {
  const page = await open({ ...CHECKED, language_judged: false });
  await page.type(labeled(page, "Release name"), "Film.2020.1080p.WEB-DL.ITA-A");
  await page.click(page.find("Check", "button"));
  assert.match(page.text(), /Level 1, language not checked/);
  assert.doesNotMatch(page.text(), /Taken/);
});

// #2439: Check said "Level 1, language not checked" while Pick Release ruled the Release out for its
// language. Given a Title, the Check judges as Pick Release does and says the refusal on its line.
// Mutation: the Check sends no `title_id`: the server answers unjudged and the line reads Level 1.
test("a Title picked for the Check judges its language and shows the refusal", async () => {
  const check = (args: Record<string, unknown>) =>
    args.title_id === FILM.id ? { ...CHECKED, rule_reason: "Hungarian audio, not in languages" } : { ...CHECKED, language_judged: false };
  const page = await open(check);
  await page.type(labeled(page, "Release name"), "Paper.Lanterns.2017.1080p.BluRay.x264.HuN-A");
  await page.type(labeled(page, "Title"), "Paper");
  await page.type(labeled(page, "Title"), "Paper Lanterns (2017)");
  await page.click(page.find("Check", "button"));
  assert.equal(calls.findLast((call) => call.name === "profile_check")?.args.title_id, FILM.id);
  assert.match(page.text(), /Not taken: Hungarian audio, not in languages/);
  assert.doesNotMatch(page.text(), /language not checked/);
});

// Mutation: `picked` back on an exact label only: "Paper Lanterns" reads "No such Title".
test("a Title's bare name, no suggestion picked, checks against it", async () => {
  const page = await open(CHECKED);
  await page.type(labeled(page, "Release name"), "Paper.Lanterns.2017.1080p.BluRay.x264.HuN-A");
  await page.type(labeled(page, "Title"), "Paper Lanterns");
  await page.click(page.find("Check", "button"));
  assert.equal(calls.findLast((call) => call.name === "profile_check")?.args.title_id, FILM.id);
});

// Mutation: the Check goes without the Title it cannot name: `profile_check` is called.
test("a Title no suggestion names is refused at its field, and nothing is checked", async () => {
  const page = await open(CHECKED);
  await page.type(labeled(page, "Release name"), "Paper.Lanterns.2017.1080p.BluRay.x264.HuN-A");
  await page.type(labeled(page, "Title"), "Lanterns of Paper");
  await page.click(page.find("Check", "button"));
  assert.equal(shownAt(page, "Title"), "No such Title");
  assert.equal(calls.some((call) => call.name === "profile_check"), false);
});

// #2458: Size -5 went unsent and the answer blamed the Release: "Not taken: of unknown size".
// Mutation: the Check goes with a size below zero: `profile_check` is called.
test("a size below zero is refused at its field, and nothing is checked", async () => {
  const page = await open(CHECKED);
  await page.type(labeled(page, "Release name"), "Film.2020.1080p.WEB-DL-A");
  await page.type(labeled(page, "Size"), "-5");
  await page.click(page.find("Check", "button"));
  assert.equal(shownAt(page, "Size"), "A size in GB, at least 0");
  assert.equal(calls.some((call) => call.name === "profile_check"), false);
  await page.type(labeled(page, "Size"), "5");
  assert.equal(shownAt(page, "Size"), undefined);
});

test("a refusal of no field stays in the box below", async () => {
  const page = await open(() => refusal("not_found", "no profile made-up", 404));
  await page.type(labeled(page, "Release name"), "Film.2020.1080p.WEB-DL-A");
  await page.click(page.find("Check", "button"));
  assert.equal(alerts(page), 1);
});
