// pnpm test
// #2750: a chosen Release shows its reason constant beside its name. #2749: a History row of a miss names the closest
// Release. #2751: a season switch that is off reads In Library when every episode out is held.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, words, type Answers } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { History } = await load<{ History: ComponentType<{ title: unknown }> }>("pages/TitleHistory.tsx");
const { RunningDownload } = await load<{ RunningDownload: ComponentType<{ titleId: string; jobs: unknown[]; download: unknown }> }>(
  "cancel-download.tsx",
);
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE = { id: "title_dunepart20000000", ids: {}, kind: "film", name: "Dune Part Two", needs_pick: false, locked: false, year: 2024 };
const FIRST = "Dune.Part.Two.2024.2160p.WEB-DL-GRP";
const SECOND = "Dune.Part.Two.2024.1080p.WEB-DL-OTHER";

const chosen = (name: string, decided_by: string, acceptable: number) => ({
  stage: "decide", step: "choose", outcome: "ok", reason: "best of 16 Releases: Level 1, 2160p", release_name: name, happened_at: AT,
  detail: {
    name: "chosen", acceptable, decided_by, distinct: 16, found: 16, largest: false, level: 1, level_name: "Level 1, 2160p", levels: 3,
    on_target: true,
  },
});
const judged = (name: string, compared: unknown[]) => ({
  stage: "decide", step: "rule chain", outcome: "ok", reason: "accepted", release_name: name, happened_at: AT,
  detail: { name: "judged", compared, indexer_id: "nightjar", level: 1, parts: 1, rules: [], ruled_out: null, ruled_out_words: null, seeders: 9, size: 1, per_hour: null, running_assumed: false, on_target: true },
});
const FACTS = { beside_another: false, bytes_per_hour: null, hdr: null, language: "en", level: 1, resolution: "2160p", score: { total: 0, parts: [] }, source: null, tracker: null };
const STEPS: Record<string, unknown[]> = {
  job_first: [chosen(FIRST, "level", 2)],
  job_second: [chosen(SECOND, "score", 5)],
  job_replaces: [
    chosen(FIRST, "level", 2),
    judged(FIRST, [{ better: true, reason: "score_up", decided: "score", parts: null, held: FACTS, release: { ...FACTS, score: { total: 250, parts: [] } } }]),
  ],
};
const answers: Answers = { job_get: (args) => ({ steps: STEPS[args.job_id as string] }) };

const running = (id: string, release_name: string) => ({ id, release_name, client_download_id: `dl_${id}` });
const download = (job: string) => ({
  bytes: 1, bytes_done: 0, bytes_downloaded: null, bytes_per_second: null, bytes_uploaded: null, client_download_id: `dl_${job}`, leechers: null,
  message: null, part_ids: [], progress: 0, ratio: null, reported_at: AT, reported_state: null, seconds_left: null, seeders: null,
  state: "downloading", stopping: true, stuck: null, upload_bytes_per_second: null,
});
const downloading = (id: string, jobs: unknown[]) =>
  mount(() => createElement(RunningDownload, { titleId: TITLE.id, jobs, download: download(id) }), `/wants/want_dune`, answers);

// Mutation: `JobChosenWhy` left out of RunningDownload: no constant beside the name.
test("a first grab's Download shows the decided_by constant and its count beside the Release", async () => {
  const page = await downloading("job_first", [running("job_first", FIRST)]);
  assert.equal(words(page.find(FIRST, "code")), FIRST);
  assert.equal(words(document.querySelector("code.chosen-why")!), "level · 1 of 2");
});

// Mutation: `only` given a count: the lone Release reads `only · 1 of 1`.
test("a lone acceptable Release reads only", async () => {
  STEPS.job_only = [chosen(FIRST, "only", 1)];
  await downloading("job_only", [running("job_only", FIRST)]);
  assert.equal(words(document.querySelector("code.chosen-why")!), "only");
});

// Mutation: the component reading the newest Job of the Title instead of the Download's own: the second's score shows.
test("after the first Download is canceled, its own reason shows and not the new Best Release's", async () => {
  const jobs = [running("job_second", SECOND), running("job_first", FIRST)];
  const page = await downloading("job_first", jobs);
  assert.equal(words(document.querySelector("code.chosen-why")!), "level · 1 of 2");
  assert.doesNotMatch(page.text(), /score · 1 of 5/);
});

// Mutation: the comparisons dropped from JobChosenWhy: the held-against line is gone.
test("a grab that replaces a held file keeps its held-against line", async () => {
  const page = await downloading("job_replaces", [running("job_replaces", FIRST)]);
  assert.match(page.text(), /level · 1 of 2/);
  assert.match(page.text(), /score_up · Score up by at least the minimum increase/);
});

const chose = (job_id: string, release_name: string, why?: unknown) => ({
  id: `e_${job_id}`, happened_at: AT, name: "release_chosen", by: null, job_id, parts: [], release_id: "rel_1", release_name, title: TITLE, want_id: null,
  ...(why ? { why } : {}),
});
const activity = (event: unknown) =>
  mount(Activity, "/activity", {
    ...answers,
    feed_list: { feeds: [] },
    adapter_list: { adapters: [] },
    tracker_list: { trackers: [] },
    job_list: { items: [], next_offset: null, total: 0 },
    event_list: { callers: {}, items: [event], next_offset: null, oldest_at: null, total: 1 },
  });

// Mutation: the chose row ignoring `event.why`: no constant on the row.
test("Activity's chose row reads the constant and count from the event, with no job_get", async () => {
  const page = await activity(chose("job_first", FIRST, { decided_by: "level", acceptable: 2 }));
  assert.match(page.text(), /Dune Part Two \(2024\)\s*level · 1 of 2/);
  assert.equal(calls.filter((call) => call.name === "job_get").length, 0);
});

// Mutation: the row making up a constant for an event without `why`.
test("an event stored before the reason was kept shows the name alone", async () => {
  const page = await activity(chose("job_first", FIRST));
  assert.doesNotMatch(page.text(), /1 of/);
  assert.equal(document.querySelector("code.chosen-why"), null);
});

const TRACKER_STEP = (best: unknown, release_name: string | null = null) => ({
  canceled: null, choose_at: null, client_download_id: null, download: null, id: "job_miss", indexer_id: null, needs_help: false, outcome: "none_fit",
  part_ids: ["part_film"], part_numbers: [], picked: false, placed: null, refusals: [], release_id: null, release_name, release_quality: null,
  release_size: null, replaced: [], stage: "decide", state: "failed", title: TITLE, title_id: TITLE.id, updated_at: AT, want_id: null,
  last_step: {
    stage: "decide", step: "choose", outcome: "failed", reason: "1 outside the Profile", happened_at: AT,
    detail: {
      name: "missed",
      missed: { job_id: "job_miss", part_ids: ["part_film"], profile_id: "hd", releases: 1, asked: 1, causes: [], best, unsearched: [], unsure: [], lead: "1 outside the Profile", terms: [], outcome: "none_fit" },
    },
  },
});
const BEST = {
  release_name: "Dune Part Two 720p", quality: { source: null, resolution: "720p", modifier: null, size: 2_000_000_000 }, ruled_out: "rules", rule: null, reason: "", lacked: null,
};
const history = (job: unknown) =>
  mount(() => createElement(History, { title: TITLE }), `/titles/${TITLE.id}`, {
    job_list: { items: [job], next_offset: null, total: 1 },
    tracker_list: { trackers: [] },
  });
const cell = (name: string) => words(document.querySelector(`td[data-label="${name}"]`)!);

// Mutation: closestRelease returns null: the columns are empty.
test("a None fits row names the closest Release, its Quality and size, the lead kept in State", async () => {
  await history(TRACKER_STEP(BEST));
  assert.equal(cell("Release"), "Dune Part Two 720p");
  assert.match(cell("Quality"), /720p/);
  assert.equal(cell("Size"), "2GB");
  assert.match(cell("State"), /1 outside the Profile/);
});

// Mutation: the size left per Part: a three-Part miss reads 2GB.
test("a closest Release's size is its per-Part size times the Parts asked", async () => {
  await history({ ...TRACKER_STEP(BEST), part_ids: ["part_1", "part_2", "part_3"] });
  assert.equal(cell("Size"), "6GB");
});

test("a None fits row with no closest Release leaves the columns empty", async () => {
  await history(TRACKER_STEP(null));
  assert.equal(cell("Quality"), "");
  assert.equal(cell("Size"), "");
  assert.equal(cell("Release"), "1 outside the Profile");
});

// Mutation: the pill read from the name, not the flag: a renamed file's Release shows no pill.
test("a closest Release a held file came from reads In Library, from the flag", async () => {
  await history(TRACKER_STEP({ ...BEST, held: true }));
  assert.match(cell("Release"), /In Library/);
  await history(TRACKER_STEP(BEST));
  assert.doesNotMatch(cell("Release"), /In Library/);
});

// Mutation: closestRelease ignoring `release_name`: a taken Release's row shows the miss.
test("a Job that took a Release still shows its own", async () => {
  await history(TRACKER_STEP(BEST, FIRST));
  assert.equal(cell("Release"), FIRST);
});

const TITLE_ID = "title_saltmarsh00000000";
const part = (season: number, number: number, state: string) => ({
  absolute: null, choosing: false, id: `part_s${season}e${number}`, name: `Chapter ${number}`, number, out: true, out_date: "2021-03-02", queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: "2021-03-01" }, season, shadowed: false, state, title_id: TITLE_ID,
});
const season = (number: number, held: number, out: number) => ({
  bytes: 0, first_out_date: "2021-03-02", last_out_date: "2021-03-02", parts_missing: out - held, parts_needs_help: 0, parts_processing: 0, parts_unreleased: 0,
  parts_available: held, parts_out: out, parts_out_all: out, parts_total: out, season: number,
  parts: Array.from({ length: out }, (_, at) => part(number, at + 1, at < held ? "available" : "missing")),
});
const show = {
  bytes: 0, downloads: [], file_gone: [], held: true, jobs: [], media_files: [], not_found: 0, parts_available: 8, parts_missing: 2, parts_needs_help: 0,
  parts_out: 10, parts_out_all: 10, parts_processing: 0, parts_unreleased: 0, resolution: null, seasons: [season(1, 6, 6), season(2, 2, 4), season(3, 1, 4)],
  title: { id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "show", name: "Saltmarsh Lane", needs_pick: false, locked: false, profile_id: null, removed: false, tags: [], year: 2019 },
  unchecked: null, upgrades: [], upgrading: false,
  want: { id: "want_1", matched: true, state: "missing", scope: { selection: { seasons: [2], parts: [], seasonless: false }, future: false, specials: false } },
};
const showPage = () =>
  mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: show,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "any", new_want_users: {}, profiles: [], titles: {} },
    title_lookup: { known: null, media_path_choice: null, media_paths: [], out: [], out_dates: [], suggested_tags: [], tags: ["show"], title: { ...show.title, parts: [] } },
    release_list: { out: true, unsearched: [], releases: [] },
    want_add: { id: "want_1", matched: true, state: "wanted" },
  });
const switchOf = (page: Awaited<ReturnType<typeof showPage>>, label: string) => words(page.find(label, "button").closest("label")!);

// Mutation: `held` always false: Season 1 reads Not wanted. Always true: Season 2 reads In Library.
test("a fully held season outside the request reads In Library, a partly held one Not wanted, a wanted one Wanted", async () => {
  const page = await showPage();
  assert.equal(switchOf(page, "Season 1 wanted"), "In Library");
  assert.equal(switchOf(page, "Season 2 wanted"), "Wanted");
  assert.equal(switchOf(page, "Season 3 wanted"), "Not wanted");
});

// Mutation: the label showing In Library as the switch's state: the click does not ask.
test("turning a held season's switch on still asks for the season", async () => {
  const page = await showPage();
  await page.click(page.find("Season 1 wanted", "button"));
  assert.ok(calls.some((call) => call.name === "want_add"), "the season is asked for");
});
