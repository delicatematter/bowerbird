// pnpm test
// #2005: a Title's page and its Want's page draw one head (`TitleHead`, ui/src/title-head.tsx): one row of
// actions, a panel's button kept and pressed while it is open, the name never a link, labels standing alone.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { calls, done, load, mount, settle, words, type Answers, type Page } from "./page.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { navigate } = await load<{ navigate: (to: string) => void }>("router.tsx");

const TITLE_ID = "title_wrenfield00000000";
const WANT_ID = "want_wrenfield000000000";
const MISSED = "16 outside the Profile";

const title = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Wrenfield", needs_pick: false,
  locked: false, profile_id: "hd", removed: false, tags: ["film"], year: 2021,
};
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2021-06-01", queued: false,
  release_dates: { cinema: null, digital: "2021-06-01", physical: null, air: null }, season: null, shadowed: false,
  state: "missing", title_id: TITLE_ID, running: "1h50m",
};
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const season = { ...counts, bytes: 0, first_out_date: "2021-06-01", last_out_date: "2021-06-01", parts: [part], parts_total: 1, season: null };
const progress = { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, unreleased: 0, wants_better: 0 };
const want = { added_at: "2026-12-14T09:00:00Z", id: WANT_ID, matched: true, progress, scope: { selection: "all", specials: false, future: false }, state: "missing", title };
const detail = {
  ...want, best_seen: [], choosing: [], last_attempt: null, picked: [], not_searched: null, refusals: 0,
  missed: [{ asked: 1, best: null, causes: [], job_id: "job_1", part_ids: ["part_film"], releases: 16, lead: MISSED, terms: [], unsearched: [], unsure: [], profile_id: "hd" }],
};
const empty = { items: [], total: 0, next_offset: null };

const answers: Answers = {
  "/auth/session": { oidc: null, setup: false, user: { added_at: "2026-01-01T00:00:00Z", display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true } },
  system_info: { hard_errors: [], mode: "live", started_at: "2026-01-01T00:00:00Z" },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  title_get: {
    ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
    seasons: [season], title, unchecked: null, upgrades: [], upgrading: false, want, want_state: "missing",
  },
  want_get: { needs_help: [], want: detail, seasons: [season] },
  want_search: { jobs: [], not_searched: null, part_ids: ["part_film"] },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
  release_list: { out: true, releases: [], running_release: null, terms: [], unsearched: [] },
  title_search: { titles: [] },
  tag_list: { tags: [{ tag: "film", origin: "classifier" }] },
  warning_list: empty,
  refusal_list: { refusals: [], seeding: [] },
  job_list: empty,
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  profile_list: { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} },
};

const onTitle = () => mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers);
const onWant = () => mount(() => createElement(WantPage, { wantId: WANT_ID }), `/wants/${WANT_ID}`, answers);

const head = (page: Page) => page.findAll((element) => element.classList.contains("head-actions"))[0];
/** Each element of the action row as drawn: tag, class and words. */
const row = (page: Page) => [...head(page).children].map((element) => `${element.tagName} ${element.className} ${words(element)}`.replace(/\s+/g, " "));
const button = (page: Page, name: string) =>
  [...head(page).querySelectorAll("button")].find((element) => words(element) === name) ?? assert.fail(`no ${name} in the action row`);
const panel = (page: Page, name: string) => page.findAll((element) => element.tagName === "H2" && words(element) === name).length > 0;

// Mutation: the Want page drawing its own row again, without Change match and Remove: the rows differ.
// Mutation: Remove… drawn `danger` again: the row reads its class.
test("a Title's page and its Want's page draw the same action row, every action a plain button", async () => {
  const title = row(await onTitle());
  const want = row(await onWant());
  assert.deepEqual(title, want);
  assert.deepEqual(title, ["BUTTON Search now", "BUTTON Pick Release", "BUTTON Change match…", "SPAN want-actions Cancel Want…", "BUTTON Remove…"]);
});

// #2904: A film with no id, whose held file is listed by a plan.
// Mutation: `SearchNow` without its `want.matched` test: Search now is drawn.
// Mutation: `wantable` always true: Pick Release is drawn.
test("a Want not matched draws neither Search now nor Pick Release", async () => {
  const unmatched = { ...title, ids: { imdb_id: null, tmdb_id: null, tvdb_id: null }, name: "Nora Quill Evergreen", year: 2017 };
  const held = { ...part, state: "available" };
  const notMatched = { ...want, matched: false, state: "not_matched", title: unmatched };
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    ...answers,
    title_get: { ...(answers.title_get as object), held: true, seasons: [{ ...season, parts: [held] }], title: unmatched, want: notMatched, want_state: "not_matched" },
    want_get: { needs_help: [], want: { ...detail, ...notMatched, not_searched: null }, seasons: [{ ...season, parts: [held] }] },
  });
  const drawn = row(page).join(" | ");
  assert.doesNotMatch(drawn, /Search now/);
  assert.doesNotMatch(drawn, /Pick Release/);
});

// Mutation: the Want page's name back in a link: the count is 1.
test("neither page draws the name as a link", async () => {
  for (const open of [onTitle, onWant]) {
    const page = await open();
    assert.equal(page.findAll((element) => element.tagName === "A" && element.parentElement?.tagName === "H1").length, 0);
  }
});

// Mutation: Pick Release hidden while picking (`!picking &&`): the button is gone.
test("Pick Release stays, pressed, while its panel is open, and a second click closes it", async () => {
  for (const open of [onTitle, onWant]) {
    const page = await open();
    await page.click(button(page, "Pick Release"));
    assert.equal(button(page, "Pick Release").getAttribute("aria-pressed"), "true");
    assert.ok(panel(page, "Pick Release"));
    await page.click(button(page, "Pick Release"));
    assert.equal(button(page, "Pick Release").getAttribute("aria-pressed"), "false");
    assert.ok(!panel(page, "Pick Release"));
  }
});

// Mutation: TitleSearch's close word back to Back: no Close in the Change match panel.
test("Change match stays pressed while its panel is open, and the panel closes with Close, as Pick Release's does", async () => {
  for (const open of [onTitle, onWant]) {
    const page = await open();
    await page.click(button(page, "Change match…"));
    assert.equal(button(page, "Change match…").getAttribute("aria-pressed"), "true");
    await page.click(page.find("Close", "button"));
    assert.ok(!panel(page, "Change match"));
    await page.click(button(page, "Pick Release"));
    await page.click(page.find("Close", "button"));
    assert.ok(!panel(page, "Pick Release"));
  }
});

// Mutation: the Title page's facts without `SearchFacts`: its Last search row is gone.
test("both pages say why nothing was taken under Last search", async () => {
  for (const open of [onTitle, onWant]) {
    const page = await open();
    const last = page.find("Last search", "dt").nextElementSibling;
    assert.deepEqual(last && [...last.children].map(words), ["Never", MISSED]);
  }
});

// Mutation: "Get new episodes" drawn beside its switch again: that dd has words.
test("a switch in the facts stands alone; its label is the one before it", async () => {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    ...answers,
    title_get: { ...(answers.title_get as object), title: { ...title, kind: "show", tags: ["show"] } },
  });
  const switches = page.findAll((element) => element.getAttribute("role") === "switch" && element.closest(".facts") !== null);
  assert.equal(switches.length, 2, "Locked and New episodes");
  for (const one of switches) assert.equal(words(one.closest("dd") ?? assert.fail("no dd")), "");
});

// Mutation: `tabOf` lighting Library for any Title: reached from Wants, the wanted film lights Library.
test("a Title's page lights one header entry whichever page it was reached from", async () => {
  const lit = async (from: string) => {
    const page = await mount(App, from, answers);
    await act(async () => navigate(`/titles/${TITLE_ID}`));
    await page.click(document.body);
    return page.findAll((element) => element.tagName === "A" && element.getAttribute("aria-current") === "page").map(words);
  };
  const fromLibrary = await lit("/");
  assert.deepEqual(fromLibrary, ["Wants"]);
  assert.deepEqual(await lit("/wants"), fromLibrary);
});

// #2226: Change match lists each film entry's running time beside the held file's, so a wrong one shows.
const heldFile = {
  added_at: "2026-12-01T10:00:00Z", bytes: 4_000_000_000, id: "file_1", level: null, media_path_id: "movies",
  part_id: "part_film", path: "Wrenfield (2021)/Wrenfield (2021).mkv", piece: null, running_seconds: 97 * 60,
  quality: { resolution: "1080p", source: "web_dl", codec: null, size: null },
  revision: { version: 1, repack: false }, unchecked: null, unmet: null, wants_better: false,
};
const entry = (tmdb_id: number, running_minutes: number) => ({
  title: {
    kind: "film", name: `Wrenfield ${tmdb_id}`, year: 2021, ids: { tmdb_id, tvdb_id: null, imdb_id: null },
    parts: [{ season: null, number: null, name: null, release_dates: {}, running_minutes }],
    facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] }, status: null,
  },
  known: null,
});
const changing = async () => {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    ...answers,
    title_get: { ...(answers.title_get as object), held: true, media_files: [heldFile] },
    title_search: { titles: [entry(24, 24), entry(95, 95)] },
    title_refresh: { title },
  });
  await page.click(button(page, "Change match…"));
  await settle();
  return page;
};
const result = (page: Page, name: string) =>
  page.findAll((element) => element.classList.contains("candidate") && words(element).includes(name))[0] ?? assert.fail(`no ${name}`);

// Mutation: `lengthAgainst` always undefined: Shorter is gone.
test("a result far shorter than the held film shows both times and Shorter", async () => {
  const page = await changing();
  assert.match(words(result(page, "Wrenfield 24")), /24 min · File 1 h 37 min Shorter/);
});

// Mutation: the tenth in `lengthAgainst` back to 0: the 95 min entry reads Shorter.
test("a result within a few minutes of the held film shows both times and no mark", async () => {
  const page = await changing();
  const near = words(result(page, "Wrenfield 95"));
  assert.match(near, /1 h 35 min · File 1 h 37 min/);
  assert.doesNotMatch(near, /Shorter|Longer/);
});

// Mutation: the result's button not calling `onPick`: no call is sent.
test("choosing a result still sends one call", async () => {
  const page = await changing();
  calls.length = 0;
  await page.click(result(page, "Wrenfield 24").querySelector("button") ?? assert.fail("no button"));
  await settle();
  assert.deepEqual(
    calls.filter((call) => call.name === "title_refresh").map((call) => call.args),
    [{ title_id: TITLE_ID, tmdb_id: 24, tvdb_id: null, imdb_id: null }],
  );
});

// #2339. Mutation: `TitleSearch` sending no `running`: the search asks for no running time.
test("Change match asks the search for each film's running time", async () => {
  calls.length = 0;
  await changing();
  assert.deepEqual(
    calls.filter((call) => call.name === "title_search").map((call) => call.args.running),
    [true],
  );
});

// #2618, mutation: the show's link back to TMDB: it reads TMDB, though Skyhook and the relay serve shows from TheTVDB.
test("a film links TMDB and a show links TheTVDB, the service its data came from", async () => {
  const links = (page: Page) => page.findAll((element) => element.tagName === "A" && element.getAttribute("target") === "_blank").map((element) => `${words(element)} ${element.getAttribute("href")}`);
  const film = await onTitle();
  assert.deepEqual(links(film), ["TMDB https://www.themoviedb.org/movie/7"]);
  const show = { ...title, kind: "show", ids: { imdb_id: null, tmdb_id: 7, tvdb_id: 81189 } };
  const shown = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    ...answers,
    title_get: { ...(answers.title_get as object), title: show },
  });
  assert.deepEqual(links(shown), ["TheTVDB https://thetvdb.com/dereferrer/series/81189"]);
});
